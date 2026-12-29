//! Готовые сборки с Modrinth: поиск, список версий и установка файла `.mrpack`
//! (формат: https://support.modrinth.com/en/articles/8802351-modrinth-modpack-format-mrpack).
//!
//! Сборка создаётся сразу, а её содержимое скачивается потом (`Modpack::ready`): так загрузку можно отменить
//! и продолжить, как у обычной версии.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use super::modrinth::{checked_id, FoundProject, Modrinth, SearchPage, Version, VersionFile, PAGE};
use crate::download::{or_cancelled, DownloadTask, Downloader};
use crate::error::{CoreError, IoContext, Result};
use crate::instances::{self, Instance};
use crate::loaders::{catalog::Catalog, Loader, LoaderEndpoints, LoaderKind};
use crate::mojang::resolve::checked_file_name;
use crate::paths::{join_relative, LauncherPaths};
use crate::progress::{InstallStage, ProgressCallback, ProgressEvent};

const ARCHIVE: &str = "asymptote-pack.mrpack";
/// Откуда сборкам разрешено брать файлы: этот список задаёт сам формат.
const HOSTS: [&str; 4] = ["cdn.modrinth.com", "github.com", "raw.githubusercontent.com", "gitlab.com"];

/// Сколько версий спрашиваем за раз: список идёт в адресе запроса, а его длина ограничена.
const IDS_AT_ONCE: usize = 100;

/// Откуда взята сборка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Modpack {
    pub project: String,
    pub version: String,
    /// Содержимое скачано целиком. До этого загрузчик сборки ещё неизвестен.
    #[serde(default)]
    pub ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackVersion {
    pub id: String,
    pub name: String,
    pub game_version: String,
    pub loaders: Vec<LoaderKind>,
    pub stable: bool,
}

/// `modrinth.index.json` внутри архива.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    format_version: u32,
    files: Vec<PackFile>,
    dependencies: HashMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackFile {
    path: String,
    hashes: PackHashes,
    env: Option<Env>,
    downloads: Vec<String>,
    file_size: u64,
}

#[derive(Deserialize)]
struct PackHashes {
    sha1: String,
}

#[derive(Deserialize)]
struct Env {
    client: Option<String>,
}

fn broken(reason: impl std::fmt::Display) -> CoreError {
    CoreError::BrokenModpack(reason.to_string())
}

fn game_of(version: &Version) -> Option<String> {
    version.game_versions.last().cloned()
}

fn archive_of(version: &Version) -> Option<&VersionFile> {
    let packs = || version.files.iter().filter(|file| file.filename.ends_with(".mrpack"));
    packs().find(|file| file.primary).or(packs().next())
}

impl Modrinth {
    /// `game_version` — только сборки для этой версии игры.
    pub async fn search_packs(&self, client: &Client, query: &str, game_version: Option<&str>, offset: u32) -> Result<SearchPage> {
        let mut facets = vec![vec!["project_type:modpack".to_string()]];
        facets.extend(game_version.map(|version| vec![format!("versions:{version}")]));
        let mut page = self.hits(client, query, &facets, offset, PAGE).await?;
        page.exact_first(query, offset);
        Ok(SearchPage { total: page.total_hits, found: page.hits.into_iter().map(FoundProject::from).collect() })
    }

    /// Версии сборки от новых к старым.
    pub async fn pack_versions(&self, client: &Client, project: &str) -> Result<Vec<PackVersion>> {
        let url = self.url(&format!("/project/{}/version", checked_id(project)?), &[("include_changelog", "false".to_string())])?;
        let mut versions: Vec<Version> = self.get(client, url).await?;
        versions.sort_by(|a, b| b.date_published.cmp(&a.date_published));
        let usable = versions.into_iter().filter(|version| archive_of(version).is_some());
        Ok(usable
            .filter_map(|version| {
                Some(PackVersion {
                    game_version: game_of(&version)?,
                    loaders: LoaderKind::ALL.into_iter().filter(|kind| version.made_for(*kind)).collect(),
                    stable: version.version_type == "release",
                    name: version.version_number,
                    id: version.id,
                })
            })
            .collect())
    }

    /// Новая сборка пока без содержимого.
    pub async fn create_pack(&self, client: &Client, paths: &LauncherPaths, version: &str, name: &str) -> Result<Instance> {
        let version: Version = self.get(client, self.url(&format!("/version/{}", checked_id(version)?), &[])?).await?;
        let game = game_of(&version).ok_or_else(|| broken("no game version"))?;
        archive_of(&version).ok_or_else(|| broken("no .mrpack file"))?;
        let pack = Modpack { project: version.project_id, version: version.id, ready: false };
        instances::create(paths, name, &game, None, Some(pack))
    }

    /// Скачивает содержимое. Повторный вызов после обрыва продолжает: готовые файлы не качаются.
    #[allow(clippy::too_many_arguments)]
    pub async fn install_pack(
        &self,
        downloader: &Downloader,
        paths: &LauncherPaths,
        loaders: (&Catalog, &LoaderEndpoints),
        build: Instance,
        progress: &ProgressCallback,
        cancel: &CancellationToken,
    ) -> Result<Instance> {
        let Some(pack) = build.pack.clone().filter(|pack| !pack.ready) else { return Ok(build) };
        let client = downloader.client();
        progress(ProgressEvent::Stage { stage: InstallStage::ResolvingVersion });
        let url = self.url(&format!("/version/{}", checked_id(&pack.version)?), &[])?;
        let version: Version = or_cancelled(cancel, self.get(client, url)).await??;
        let file = archive_of(&version).ok_or_else(|| broken("no .mrpack file"))?;

        let dir = paths.instance_dir(&build.id);
        let archive = dir.join(ARCHIVE);
        let task = DownloadTask { url: file.url.clone(), dest: archive.clone(), sha1: Some(file.hashes.sha1.clone()), size: Some(file.size) };
        downloader.download_all(vec![task], progress, cancel).await?;

        let index = blocking({
            let archive = archive.clone();
            move || read_index(&archive)
        })
        .await?;
        let game = index.dependencies.get("minecraft").cloned().ok_or_else(|| broken("no game version"))?;
        let game = checked_file_name(game)?;
        let loader = match loader_of(&index)? {
            Some((kind, version)) => {
                let version = or_cancelled(cancel, loaders.0.full_version(client, loaders.1, kind, &game, &version)).await?;
                let loader = Loader { kind, version };
                loader.check()?;
                Some(loader)
            }
            None => None,
        };

        progress(ProgressEvent::Stage { stage: InstallStage::Modpack });
        let mut tasks = index.files.into_iter().filter(|file| !file.server_only()).map(|file| self.task(&dir, file)).collect::<Result<Vec<_>>>()?;
        or_cancelled(cancel, self.correct_hashes(client, &mut tasks)).await?;
        downloader.download_all(tasks, progress, cancel).await?;
        blocking({
            let (archive, dir, cancel) = (archive.clone(), dir.clone(), cancel.clone());
            move || unpack(&archive, &dir, &cancel)
        })
        .await?;

        // Пока шла загрузка, сборку могли переименовать, поэтому берём свежее описание.
        let build = Instance { version_id: game, loader, pack: Some(Modpack { ready: true, ..pack }), ..instances::get(paths, &build.id)? };
        instances::save(paths, &build)?;
        let _ = std::fs::remove_file(&archive);
        Ok(build)
    }

    fn task(&self, dir: &Path, file: PackFile) -> Result<DownloadTask> {
        let dest = inside(dir, &file.path)?;
        let url = file.downloads.iter().find(|url| self.is_allowed(url));
        let url = url.ok_or_else(|| broken(format!("{} comes from an unknown site", file.path)))?.clone();
        Ok(DownloadTask { url, dest, sha1: Some(file.hashes.sha1), size: Some(file.file_size) })
    }

    /// Авторы собирают сборки из файлов с CurseForge, а ссылки дают на Modrinth. Это те же моды, но собранные на несколько секунд
    /// раньше или позже, и контрольная сумма в сборке не подходит к файлу по ссылке. Поэтому для файлов с Modrinth верим
    /// сумме, которую называет он сам. Если он не ответил или файла не знает, остаётся сумма из сборки.
    async fn correct_hashes(&self, client: &Client, tasks: &mut [DownloadTask]) {
        let ids: Vec<String> = tasks.iter().filter_map(|task| version_in(&task.url)).collect();
        let mut official = HashMap::new();
        for ids in ids.chunks(IDS_AT_ONCE) {
            let query = [("ids", serde_json::json!(ids).to_string()), ("include_changelog", "false".to_string())];
            let versions = async { self.get::<Vec<Version>>(client, self.url("/versions", &query)?).await };
            match versions.await {
                Ok(versions) => official.extend(versions.into_iter().flat_map(|version| version.files).map(|file| (file.url.clone(), file))),
                Err(err) => tracing::warn!(%err, "cannot compare the modpack files with the site"),
            }
        }
        for task in tasks {
            let Some(file) = official.get(&task.url) else { continue };
            if task.sha1.as_ref().is_some_and(|sha1| !sha1.eq_ignore_ascii_case(&file.hashes.sha1)) {
                tracing::warn!(url = %task.url, "the modpack has a wrong hash, using the one from the site");
            }
            (task.sha1, task.size) = (Some(file.hashes.sha1.clone()), Some(file.size));
        }
    }

    fn is_allowed(&self, url: &str) -> bool {
        let Ok(url) = Url::parse(url) else { return false };
        let own = Url::parse(&self.api).is_ok_and(|api| api.origin() == url.origin()); // зеркало или тестовый сервер
        own || (url.scheme() == "https" && url.host_str().is_some_and(|host| HOSTS.contains(&host)))
    }
}

/// Id версии из ссылки вида `https://cdn.modrinth.com/data/<проект>/versions/<версия>/<файл>`.
/// В старых ссылках вместо id стоит номер версии: из-за одного такого сайт отклонил бы весь запрос.
fn version_in(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let parts: Vec<&str> = url.path_segments()?.collect();
    match parts[..] {
        ["data", _, "versions", id, _] if id.len() == 8 && id.chars().all(|c| c.is_ascii_alphanumeric()) => Some(id.to_string()),
        _ => None,
    }
}

/// Страница сборки для браузера.
pub fn pack_page(project: &str) -> Result<String> {
    Ok(format!("https://modrinth.com/modpack/{}", checked_id(project)?))
}

impl PackFile {
    fn server_only(&self) -> bool {
        self.env.as_ref().and_then(|env| env.client.as_deref()) == Some("unsupported")
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(|e| CoreError::Io(std::io::Error::other(e)))?
}

fn read_index(archive: &Path) -> Result<Index> {
    let mut zip = ZipArchive::new(File::open(archive).at(archive)?).map_err(broken)?;
    let entry = zip.by_name("modrinth.index.json").map_err(broken)?;
    let index: Index = serde_json::from_reader(std::io::BufReader::new(entry)).map_err(broken)?;
    if index.format_version != 1 {
        return Err(broken(format!("unknown format {}", index.format_version)));
    }
    Ok(index)
}

fn loader_of(index: &Index) -> Result<Option<(LoaderKind, String)>> {
    let mut found = None;
    for (name, version) in &index.dependencies {
        let kind = match name.as_str() {
            "minecraft" => continue,
            "fabric-loader" => LoaderKind::Fabric,
            "quilt-loader" => LoaderKind::Quilt,
            "forge" => LoaderKind::Forge,
            "neoforge" => LoaderKind::NeoForge,
            other => return Err(broken(format!("unknown dependency {other}"))),
        };
        found = Some((kind, version.clone()));
    }
    Ok(found)
}

/// Путь внутри папки сборки. Файл пришёл из чужого архива: за её пределы и на место описания сборки ему нельзя.
fn inside(dir: &Path, relative: &str) -> Result<PathBuf> {
    let parts: Vec<&str> = relative.split(['/', '\\']).collect();
    // Точку и пробел в конце имени Windows отбрасывает, и оно указало бы на другой файл.
    let safe = parts.iter().all(|part| checked_file_name(part.to_string()).is_ok() && !part.ends_with(['.', ' ']));
    let own = parts.len() == 1 && parts[0].to_lowercase().starts_with("asymptote-");
    if !safe || own {
        return Err(broken(format!("unsafe path '{relative}'")));
    }
    Ok(join_relative(dir, relative))
}

/// Настройки и прочие файлы сборки. `client-overrides` важнее, поэтому идут вторыми.
fn unpack(archive: &Path, dir: &Path, cancel: &CancellationToken) -> Result<()> {
    let mut zip = ZipArchive::new(File::open(archive).at(archive)?)?;
    for folder in ["overrides/", "client-overrides/"] {
        for at in 0..zip.len() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let mut entry = zip.by_index(at)?;
            let name = entry.name().replace('\\', "/");
            let Some(relative) = name.strip_prefix(folder).filter(|name| !name.is_empty() && !name.ends_with('/')) else { continue };
            let dest = inside(dir, relative)?;
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).at(parent)?;
            }
            let mut file = File::create(&dest).at(&dest)?;
            std::io::copy(&mut entry, &mut file).at(&dest)?;
        }
    }
    Ok(())
}
