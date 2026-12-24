//! Forge и NeoForge: разбор их установщика.
//!
//! Установщик — это zip с манифестом версии и частью библиотек. Начиная с 1.13 нужные игре файлы ещё и собираются
//! на компьютере игрока: в `install_profile.json` перечислены шаги, каждый — запуск небольшой программы на Java
//! (распаковать таблицы имён, наложить изменения Forge на файл игры). Окно самого установщика не открывается.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use super::{Description, LoaderEndpoints, LoaderKind};
use crate::download::{fetch_bytes_with_retry, or_cancelled, sha1_of_file, DownloadTask, Downloader};
use crate::error::{CoreError, IoContext, Result};
use crate::install::task_from;
use crate::mojang::raw::RawLibrary;
use crate::mojang::resolve::{maven_path, resolve_libraries};
use crate::paths::{join_relative, LauncherPaths};
use crate::platform::{hide_console_tokio, Platform};
use crate::progress::{noop_progress, InstallStage, ProgressCallback, ProgressEvent};

/// Старый адрес репозитория Forge больше не отвечает, а в установщиках тех лет записан он.
const DEAD_MAVENS: [&str; 2] = ["http://files.minecraftforge.net/maven", "https://files.minecraftforge.net/maven"];

#[derive(Debug, Deserialize)]
struct Profile {
    /// Имя манифеста версии внутри установщика.
    json: String,
    #[serde(default)]
    data: HashMap<String, Sided>,
    #[serde(default)]
    processors: Vec<Processor>,
    #[serde(default)]
    libraries: Vec<RawLibrary>,
}

#[derive(Debug, Deserialize)]
struct Sided {
    client: String,
}

#[derive(Debug, Deserialize)]
struct Processor {
    /// Пусто — шаг нужен и игре, и серверу.
    #[serde(default)]
    sides: Vec<String>,
    jar: String,
    #[serde(default)]
    classpath: Vec<String>,
    #[serde(default)]
    args: Vec<String>,
    /// Файл → его SHA1.
    #[serde(default)]
    outputs: HashMap<String, String>,
}

/// До 1.12.2: манифест версии прямо в профиле и один файл Forge рядом.
#[derive(Debug, Deserialize)]
struct OldProfile {
    install: OldInstall,
    #[serde(rename = "versionInfo")]
    version_info: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldInstall {
    path: String,
    file_path: String,
}

/// Распакованный установщик: что осталось сделать, когда игра и Java уже скачаны.
pub(crate) struct Installer {
    jar: PathBuf,
    work: PathBuf,
    game_version: String,
    data: HashMap<String, String>,
    processors: Vec<Processor>,
    libraries: Vec<RawLibrary>,
    /// Java 8 от Mojang (8u51) сжимает архивы не так, как новые: содержимое верное, а SHA1 у Forge 1.13–1.15 другой.
    /// Исходные файлы проверены при скачивании, поэтому для неё расхождение — не ошибка.
    old_java: bool,
}

/// Скачивает установщик и достаёт из него манифест версии и библиотеки.
pub(super) async fn unpack(
    endpoints: &LoaderEndpoints,
    paths: &LauncherPaths,
    downloader: &Downloader,
    id: &str,
    description: &Description,
    cancel: &CancellationToken,
) -> Result<Installer> {
    let url = installer_url(endpoints, description);
    let sha1 = or_cancelled(cancel, fetch_bytes_with_retry(downloader.client(), &format!("{url}.sha1"), 2)).await?;
    let sha1 = sha1.ok().map(|b| String::from_utf8_lossy(&b).trim().to_string()).filter(|s| s.len() == 40);
    let work = super::work_dir(paths, id);
    let jar = work.join("installer.jar");
    let task = DownloadTask { url, dest: jar.clone(), sha1, size: None };
    downloader.download_all(vec![task], &noop_progress(), cancel).await?;

    let (mut manifest, mut installer) = {
        let (paths, jar, work, game) = (paths.clone(), jar.clone(), work.clone(), description.game_version.clone());
        blocking(move || read_installer(&paths, jar, work, game)).await?
    };
    if let Some(libraries) = manifest.get_mut("libraries").and_then(Value::as_array_mut) {
        libraries.iter_mut().for_each(|lib| use_live_maven(lib, &endpoints.forge));
    }
    or_cancelled(cancel, super::fill_checksums(downloader.client(), &mut manifest)).await?;
    super::save_manifest(paths, id, &description.game_version, manifest)?;
    installer.processors.retain(|p| p.sides.is_empty() || p.sides.iter().any(|side| side == "client"));
    Ok(installer)
}

fn installer_url(endpoints: &LoaderEndpoints, description: &Description) -> String {
    let Description { game_version, loader } = description;
    let version = &loader.version;
    let (base, name, full) = match loader.kind {
        LoaderKind::Forge => (&endpoints.forge, "net/minecraftforge/forge", format!("{game_version}-{version}")),
        _ if game_version == "1.20.1" => (&endpoints.neoforge, "net/neoforged/forge", version.clone()),
        _ => (&endpoints.neoforge, "net/neoforged/neoforge", version.clone()),
    };
    let artifact = name.rsplit('/').next().unwrap_or(name);
    // `+` в номере версии (`26.1.0.0-alpha.1+snapshot-1`) — законный знак в пути адреса.
    format!("{base}/{name}/{full}/{artifact}-{full}-installer.jar")
}

fn read_installer(paths: &LauncherPaths, jar: PathBuf, work: PathBuf, game_version: String) -> Result<(Value, Installer)> {
    let mut archive = ZipArchive::new(File::open(&jar).at(&jar)?)?;
    let profile: Value = serde_json::from_slice(&read_entry(&mut archive, "install_profile.json")?)?;

    if profile.get("versionInfo").is_some() {
        let mut old: OldProfile = serde_json::from_value(profile)?;
        let relative = maven_path(&old.install.path, None)?;
        let body = read_entry(&mut archive, &old.install.file_path)?;
        write_file(&paths.library_path(&relative), &body)?;
        // Файл уже на месте, в репозитории под этим именем его нет.
        for lib in old.version_info["libraries"].as_array_mut().into_iter().flatten() {
            if lib["name"] == json!(old.install.path) {
                *lib = json!({ "name": old.install.path, "downloads": { "artifact": { "path": relative, "url": "" } } });
            }
        }
        let installer = Installer { jar, work, game_version, data: HashMap::new(), processors: Vec::new(), libraries: Vec::new(), old_java: false };
        return Ok((old.version_info, installer));
    }

    let profile: Profile = serde_json::from_value(profile)?;
    let manifest = serde_json::from_slice(&read_entry(&mut archive, profile.json.trim_start_matches('/'))?)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        // enclosed_name отсекает пути, которые вышли бы за пределы папки.
        let Some(name) = entry.enclosed_name() else { continue };
        let Ok(relative) = name.strip_prefix("maven") else { continue };
        if entry.is_dir() {
            continue;
        }
        let mut body = Vec::new();
        entry.read_to_end(&mut body)?;
        write_file(&paths.libraries().join(relative), &body)?;
    }

    // Значения бывают трёх видов: `[библиотека]`, `'просто текст'` и `/файл внутри установщика`.
    let mut data = HashMap::new();
    for (key, Sided { client: value }) in profile.data {
        let value = if let Some(name) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            library(paths, name)?
        } else if let Some(text) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
            text.to_string()
        } else {
            let name = crate::mojang::resolve::checked_relative_path(value.trim_start_matches('/').to_string())?;
            let dest = join_relative(&work, &name);
            write_file(&dest, &read_entry(&mut archive, &name)?)?;
            dest.to_string_lossy().into_owned()
        };
        data.insert(key, value);
    }
    let installer = Installer { jar, work, game_version, data, processors: profile.processors, libraries: profile.libraries, old_java: false };
    Ok((manifest, installer))
}

impl Installer {
    /// Выполняет шаги установщика. Игра и Java к этому моменту уже скачаны.
    pub async fn run(
        mut self,
        paths: &LauncherPaths,
        platform: &Platform,
        downloader: &Downloader,
        (java, major): (&Path, u32),
        progress: &ProgressCallback,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if self.processors.is_empty() {
            return Ok(());
        }
        self.old_java = major <= 8;
        progress(ProgressEvent::Stage { stage: InstallStage::ModLoader });
        let tools = resolve_libraries(&self.libraries, platform)?;
        let tasks = tools.iter().filter_map(|lib| Some(task_from(lib.file.as_ref()?, paths.library_path(&lib.path)))).collect();
        downloader.download_all(tasks, progress, cancel).await?;

        let text = |path: &Path| path.to_string_lossy().into_owned();
        for (key, value) in [
            ("SIDE", "client".to_string()),
            ("MINECRAFT_VERSION", self.game_version.clone()),
            ("MINECRAFT_JAR", text(&paths.version_jar(&self.game_version))),
            ("LIBRARY_DIR", text(&paths.libraries())),
            ("ROOT", text(&self.work)),
            ("INSTALLER", text(&self.jar)),
        ] {
            self.data.insert(key.to_string(), value);
        }

        let total = self.processors.len();
        for (done, step) in self.processors.iter().enumerate() {
            progress(ProgressEvent::Download { done_files: done, total_files: total, done_bytes: 0, total_bytes: 0 });
            self.step(step, paths, downloader, java, cancel).await?;
        }
        progress(ProgressEvent::Download { done_files: total, total_files: total, done_bytes: 0, total_bytes: 0 });
        Ok(())
    }

    async fn step(
        &self,
        step: &Processor,
        paths: &LauncherPaths,
        downloader: &Downloader,
        java: &Path,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let mut outputs = Vec::new();
        for (file, sha1) in &step.outputs {
            outputs.push((PathBuf::from(self.fill(file, paths)?), self.fill(sha1, paths)?));
        }
        if !outputs.is_empty() && first_wrong(&outputs).await?.is_none() {
            return Ok(()); // собрано раньше
        }

        let args = step.args.iter().map(|arg| self.fill(arg, paths)).collect::<Result<Vec<_>>>()?;
        if self.download_mappings(&args, paths, downloader, cancel).await? {
            return Ok(());
        }

        let jar = paths.library_path(&maven_path(&step.jar, None)?);
        let mut classpath = vec![jar.clone()];
        for name in &step.classpath {
            classpath.push(paths.library_path(&maven_path(name, None)?));
        }
        let classpath = std::env::join_paths(classpath).map_err(|err| self.failed(step, err.to_string()))?;
        let main_class = blocking(move || main_class(&jar)).await?;

        let mut command = Command::new(java);
        command.arg("-cp").arg(classpath).arg(main_class).args(&args);
        command.current_dir(&self.work).stdin(Stdio::null()).kill_on_drop(true);
        hide_console_tokio(&mut command);
        tracing::info!(step = %step.jar, "running an installer step");
        let output = or_cancelled(cancel, command.output()).await?.at(java)?;
        if !output.status.success() {
            let text = [output.stdout, output.stderr].concat();
            let text = String::from_utf8_lossy(&text);
            let tail: Vec<&str> = text.lines().rev().take(12).collect();
            return Err(self.failed(step, tail.into_iter().rev().collect::<Vec<_>>().join("\n")));
        }
        if let Some(wrong) = first_wrong(&outputs).await? {
            if self.old_java && wrong.is_file() {
                tracing::warn!(file = %wrong.display(), "another checksum, most likely because of old Java");
                return Ok(());
            }
            let _ = fs::remove_file(&wrong);
            return Err(self.failed(step, format!("unexpected contents of {}", wrong.display())));
        }
        Ok(())
    }

    /// Таблицы имён Mojang скачиваем сами: с проверкой SHA1, повторами и отменой. `false` — это другой шаг.
    async fn download_mappings(
        &self,
        args: &[String],
        paths: &LauncherPaths,
        downloader: &Downloader,
        cancel: &CancellationToken,
    ) -> Result<bool> {
        let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
        let (Some("DOWNLOAD_MOJMAPS"), Some(output)) = (after("--task").map(String::as_str), after("--output")) else {
            return Ok(false);
        };
        let game = crate::version::read_raw(&paths.version_json(&self.game_version))?;
        let Some(file) = game.downloads.and_then(|d| d.client_mappings) else { return Ok(false) };
        let task = DownloadTask { url: file.url, dest: PathBuf::from(output), sha1: file.sha1, size: file.size };
        downloader.download_all(vec![task], &noop_progress(), cancel).await?;
        Ok(true)
    }

    /// Подставляет `{ИМЯ}`; аргумент целиком в квадратных скобках — путь к библиотеке.
    fn fill(&self, text: &str, paths: &LauncherPaths) -> Result<String> {
        if let Some(name) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
            return library(paths, name);
        }
        let mut out = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once('{') {
            let (key, tail) = after.split_once('}').ok_or_else(|| CoreError::InvalidManifest(format!("bad argument '{text}'")))?;
            let value = self.data.get(key).ok_or_else(|| CoreError::InvalidManifest(format!("unknown value '{key}' in '{text}'")))?;
            out.push_str(before);
            out.push_str(value);
            rest = tail;
        }
        out.push_str(rest);
        Ok(out)
    }

    fn failed(&self, step: &Processor, reason: String) -> CoreError {
        CoreError::LoaderFailed { step: step.jar.clone(), reason }
    }
}

fn library(paths: &LauncherPaths, name: &str) -> Result<String> {
    let path = crate::mojang::resolve::checked_relative_path(maven_path(name, None)?)?;
    Ok(paths.library_path(&path).to_string_lossy().into_owned())
}

fn use_live_maven(lib: &mut Value, forge: &str) {
    let Some(url) = lib.get("url").and_then(Value::as_str) else { return };
    if DEAD_MAVENS.iter().any(|dead| url.starts_with(dead)) {
        lib["url"] = json!(forge);
    }
}

async fn first_wrong(outputs: &[(PathBuf, String)]) -> Result<Option<PathBuf>> {
    for (path, sha1) in outputs {
        if !path.is_file() || !sha1_of_file(path).await?.eq_ignore_ascii_case(sha1) {
            return Ok(Some(path.clone()));
        }
    }
    Ok(None)
}

fn read_entry(archive: &mut ZipArchive<File>, name: &str) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    archive.by_name(name)?.read_to_end(&mut body)?;
    Ok(body)
}

fn write_file(dest: &Path, body: &[u8]) -> Result<()> {
    // Такой же файл не переписываем: он может быть занят запущенной игрой.
    if fs::read(dest).is_ok_and(|current| current == body) {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).at(parent)?;
    }
    let mut part = dest.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    fs::write(&part, body).at(&part)?;
    fs::rename(&part, dest).at(dest)
}

/// Главный класс из `META-INF/MANIFEST.MF`. Длинные строки там переносятся с пробелом в начале.
fn main_class(jar: &Path) -> Result<String> {
    let mut archive = ZipArchive::new(File::open(jar).at(jar)?)?;
    let text = String::from_utf8_lossy(&read_entry(&mut archive, "META-INF/MANIFEST.MF")?).replace("\r\n", "\n").replace("\n ", "");
    text.lines()
        .find_map(|line| line.strip_prefix("Main-Class:"))
        .map(|class| class.trim().to_string())
        .ok_or_else(|| CoreError::InvalidManifest(format!("{} has no main class", jar.display())))
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(|e| CoreError::Io(std::io::Error::other(e)))?
}
