//! Рантаймы Java от Mojang — те самые, которые скачивает официальный лаунчер.
//!
//! Манифест версии говорит, какой рантайм нужен (`javaVersion.component`, например
//! `java-runtime-delta`; у старых версий без этого поля это `jre-legacy`, то есть Java 8).
//! Дальше два запроса:
//!
//! 1. `all.json` — индекс `платформа → компонент → [{ manifest, version }]`;
//! 2. манифест компонента — список файлов, папок и ссылок рантайма.
//!
//! Файлы кладутся в `runtimes/<component>/`. Когда установка завершена, пишется маркер
//! `.asymptote-installed`: пока он есть, запуск игры не требует сети.
//!
//! Качаем несжатые (`raw`) файлы. У Mojang есть и `lzma`-версии (в 2–3 раза меньше), но для них
//! нужен декодер; это отдельная оптимизация.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use reqwest::Client;
use serde::Deserialize;
use sha1::{Digest, Sha1};
use tokio_util::sync::CancellationToken;

use crate::download::{fetch_bytes_with_retry, or_cancelled, DownloadTask, Downloader, SERVICE_RETRIES};
use crate::error::{CoreError, IoContext, Result};
use crate::mojang::resolve::{checked_file_name, checked_relative_path};
use crate::paths::LauncherPaths;
use crate::platform::Platform;
use crate::progress::{InstallStage, ProgressCallback, ProgressEvent};

pub const RUNTIME_INDEX_URL: &str =
    "https://piston-meta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

const MARKER_FILE: &str = ".asymptote-installed";

// ---- модели ответов Mojang ----

/// `{ "windows-x64": { "java-runtime-delta": [ { manifest, version } ] } }`
#[derive(Debug, Deserialize)]
struct RuntimeIndex(HashMap<String, HashMap<String, Vec<RuntimeEntry>>>);

#[derive(Debug, Deserialize)]
struct RuntimeEntry {
    manifest: RuntimeFile,
    version: Option<RuntimeVersion>,
}

#[derive(Debug, Deserialize)]
struct RuntimeVersion {
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RuntimeFile {
    sha1: String,
    size: u64,
    url: String,
}

#[derive(Debug, Deserialize)]
struct ComponentManifest {
    files: HashMap<String, ComponentFile>,
}

#[derive(Debug, Deserialize)]
struct ComponentFile {
    /// `file`, `directory` или `link`.
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    executable: bool,
    downloads: Option<ComponentDownloads>,
    /// Для `link`: на что указывает ссылка (относительный путь).
    target: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ComponentDownloads {
    raw: Option<RuntimeFile>,
}

// ---- публичный API ----

/// Ключ платформы в `all.json`. `None` — для такой системы Mojang рантаймов не выпускает.
pub fn platform_key(platform: &Platform) -> Option<&'static str> {
    match (platform.os.as_str(), platform.arch.as_str()) {
        ("windows", "x86_64") => Some("windows-x64"),
        ("windows", "x86") => Some("windows-x86"),
        ("windows", "arm64") => Some("windows-arm64"),
        ("linux", "x86_64") => Some("linux"),
        ("linux", "x86") => Some("linux-i386"),
        ("osx", "x86_64") => Some("mac-os"),
        ("osx", "arm64") => Some("mac-os-arm64"),
        _ => None,
    }
}

/// Путь к `java` уже установленного рантайма (без сети), если установка была завершена.
pub fn installed_runtime(paths: &LauncherPaths, component: &str) -> Option<PathBuf> {
    let dir = paths.runtime_dir(component);
    if !dir.join(MARKER_FILE).is_file() {
        return None;
    }
    find_java_binary(&dir)
}

/// Снимает отметку «установлено»: следующий `ensure_runtime` заново проверит все файлы рантайма.
pub fn invalidate(paths: &LauncherPaths, component: &str) {
    let _ = std::fs::remove_file(paths.runtime_dir(component).join(MARKER_FILE));
}

/// Устанавливает рантайм, если его ещё нет, и возвращает путь к `java`.
pub async fn ensure_runtime(
    paths: &LauncherPaths,
    downloader: &Downloader,
    platform: &Platform,
    component: &str,
    progress: &ProgressCallback,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    ensure_runtime_from(RUNTIME_INDEX_URL, paths, downloader, platform, component, progress, cancel).await
}

/// То же, но с произвольным адресом индекса (для тестов и зеркал).
pub async fn ensure_runtime_from(
    index_url: &str,
    paths: &LauncherPaths,
    downloader: &Downloader,
    platform: &Platform,
    component: &str,
    progress: &ProgressCallback,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    checked_file_name(component.to_string())?;

    // Быстрый путь: уже установлен — сеть не нужна.
    if let Some(java) = installed_runtime(paths, component) {
        return Ok(java);
    }

    let unavailable = |platform_name: &str| CoreError::JavaRuntimeUnavailable {
        component: component.to_string(),
        platform: platform_name.to_string(),
    };
    let key = platform_key(platform).ok_or_else(|| unavailable(&platform.os))?;

    progress(ProgressEvent::Stage { stage: InstallStage::JavaRuntime });
    let client = downloader.client();

    let index: RuntimeIndex = serde_json::from_slice(&or_cancelled(cancel, fetch_bytes(client, index_url)).await??)?;
    let entry = index
        .0
        .get(key)
        .and_then(|components| components.get(component))
        .and_then(|entries| entries.first())
        .ok_or_else(|| unavailable(key))?;

    // Манифест компонента проверяем по sha1 из индекса.
    let manifest_bytes = or_cancelled(cancel, fetch_bytes(client, &entry.manifest.url)).await??;
    verify_bytes(&manifest_bytes, &entry.manifest, component)?;
    let manifest: ComponentManifest = serde_json::from_slice(&manifest_bytes)?;

    let root = paths.runtime_dir(component);
    let plan = plan_install(&root, &manifest)?;

    for dir in &plan.directories {
        tokio::fs::create_dir_all(dir).await.at(dir)?;
    }
    downloader.download_all(plan.downloads, progress, cancel).await?;

    for link in &plan.links {
        create_link(&link.dest, &link.target, &link.relative)?;
    }
    for file in &plan.executables {
        make_executable(file)?;
    }

    let java = find_java_binary(&root).ok_or_else(|| {
        CoreError::InvalidManifest(format!("runtime '{component}' does not contain a java executable"))
    })?;

    // Маркер ставим последним: он означает «установка завершена целиком».
    let version_name = entry.version.as_ref().map_or("unknown", |v| v.name.as_str());
    let marker = root.join(MARKER_FILE);
    tokio::fs::write(&marker, format!("{version_name}\n")).await.at(&marker)?;
    tracing::info!(%component, version = version_name, java = %java.display(), "java runtime installed");
    Ok(java)
}

// ---- план установки ----

struct LinkSpec {
    dest: PathBuf,
    target: String,
    /// Путь ссылки внутри рантайма — нужен для проверки, что цель не выходит за пределы папки.
    relative: String,
}

struct InstallPlan {
    directories: Vec<PathBuf>,
    downloads: Vec<DownloadTask>,
    links: Vec<LinkSpec>,
    executables: Vec<PathBuf>,
}

fn plan_install(root: &Path, manifest: &ComponentManifest) -> Result<InstallPlan> {
    let mut plan =
        InstallPlan { directories: vec![root.to_path_buf()], downloads: Vec::new(), links: Vec::new(), executables: Vec::new() };

    for (path, file) in &manifest.files {
        let relative = checked_relative_path(path.clone())?;
        let dest = crate::paths::join_relative(root, &relative);

        match file.kind.as_str() {
            "directory" => plan.directories.push(dest),
            "file" => {
                let raw = file
                    .downloads
                    .as_ref()
                    .and_then(|d| d.raw.as_ref())
                    .ok_or_else(|| CoreError::InvalidManifest(format!("runtime file '{path}' has no raw download")))?;
                if file.executable {
                    plan.executables.push(dest.clone());
                }
                plan.downloads.push(DownloadTask {
                    url: raw.url.clone(),
                    dest,
                    sha1: Some(raw.sha1.clone()),
                    size: Some(raw.size),
                });
            }
            "link" => {
                let target = file
                    .target
                    .clone()
                    .ok_or_else(|| CoreError::InvalidManifest(format!("runtime link '{path}' has no target")))?;
                plan.links.push(LinkSpec { dest, target, relative });
            }
            other => tracing::warn!(kind = other, %path, "unknown runtime entry type, skipped"),
        }
    }
    Ok(plan)
}

/// Не даём ссылке указывать за пределы папки рантайма (`../../..`) или на абсолютный путь.
#[cfg(any(unix, test))]
fn link_stays_inside(link_relative: &str, target: &str) -> bool {
    if target.is_empty() || target.starts_with(['/', '\\']) || target.contains(':') {
        return false;
    }
    // сколько папок над ссылкой: `a/b/link` → 2
    let mut depth = link_relative.split('/').filter(|p| !p.is_empty()).count().saturating_sub(1) as i64;
    for part in target.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => depth += 1,
        }
    }
    true
}

#[cfg(unix)]
fn create_link(dest: &Path, target: &str, relative: &str) -> Result<()> {
    if !link_stays_inside(relative, target) {
        return Err(CoreError::InvalidManifest(format!("unsafe runtime link '{relative}' -> '{target}'")));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).at(parent)?;
    }
    if let Ok(existing) = std::fs::read_link(dest) {
        if existing == Path::new(target) {
            return Ok(());
        }
    }
    if dest.symlink_metadata().is_ok() {
        std::fs::remove_file(dest).at(dest)?;
    }
    std::os::unix::fs::symlink(target, dest).at(dest)?;
    Ok(())
}

/// В Windows-рантаймах ссылок нет; если появятся, пропускаем (для них нужны особые права).
#[cfg(not(unix))]
fn create_link(dest: &Path, _target: &str, _relative: &str) -> Result<()> {
    tracing::debug!(link = %dest.display(), "symlinks are not created on this OS");
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).at(path)?;
    Ok(())
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<()> {
    Ok(())
}

fn java_binary_name() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

/// `bin/java`, а у некоторых macOS-рантаймов `jre.bundle/Contents/Home/bin/java`.
fn find_java_binary(dir: &Path) -> Option<PathBuf> {
    let bin = java_binary_name();
    [
        dir.join("bin").join(bin),
        dir.join("jre.bundle").join("Contents").join("Home").join("bin").join(bin),
        dir.join("Contents").join("Home").join("bin").join(bin),
    ]
    .into_iter()
    .find(|candidate| candidate.is_file())
}

async fn fetch_bytes(client: &Client, url: &str) -> Result<Vec<u8>> {
    fetch_bytes_with_retry(client, url, SERVICE_RETRIES).await
}

fn verify_bytes(bytes: &[u8], expected: &RuntimeFile, what: &str) -> Result<()> {
    if bytes.len() as u64 != expected.size {
        return Err(CoreError::Integrity(format!(
            "{what} manifest: expected {} bytes, got {}",
            expected.size,
            bytes.len()
        )));
    }
    let actual = hex::encode(Sha1::digest(bytes));
    if !actual.eq_ignore_ascii_case(&expected.sha1) {
        return Err(CoreError::Integrity(format!("{what} manifest: sha1 mismatch")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_keys() {
        let key = |os: &str, arch: &str| platform_key(&Platform::new(os, arch, None));
        assert_eq!(key("windows", "x86_64"), Some("windows-x64"));
        assert_eq!(key("windows", "arm64"), Some("windows-arm64"));
        assert_eq!(key("linux", "x86_64"), Some("linux"));
        assert_eq!(key("osx", "arm64"), Some("mac-os-arm64"));
        assert_eq!(key("osx", "x86_64"), Some("mac-os"));
        assert_eq!(key("linux", "arm64"), None); // для Linux ARM у Mojang рантаймов нет
        assert_eq!(key("freebsd", "x86_64"), None);
    }

    #[test]
    fn parses_index_and_component_manifest() {
        let index = r#"{
            "windows-x64": {
                "java-runtime-delta": [{
                    "availability": {"group": 1, "progress": 100},
                    "manifest": {"sha1": "ab", "size": 10, "url": "https://x/m.json"},
                    "version": {"name": "21.0.7", "released": "2025-04-15T10:00:00+00:00"}
                }],
                "jre-legacy": []
            }
        }"#;
        let index: RuntimeIndex = serde_json::from_str(index).unwrap();
        let components = &index.0["windows-x64"];
        assert_eq!(components["java-runtime-delta"][0].version.as_ref().unwrap().name, "21.0.7");
        assert!(components["jre-legacy"].is_empty());

        let manifest = r#"{"files": {
            "bin": {"type": "directory"},
            "bin/java.exe": {"type": "file", "executable": true,
                "downloads": {"lzma": {"sha1": "1", "size": 1, "url": "u"}, "raw": {"sha1": "2", "size": 3, "url": "https://x/java.exe"}}},
            "lib/link": {"type": "link", "target": "../x"}
        }}"#;
        let manifest: ComponentManifest = serde_json::from_str(manifest).unwrap();
        let plan = plan_install(Path::new("/rt"), &manifest).unwrap();
        assert_eq!(plan.downloads.len(), 1);
        assert_eq!(plan.downloads[0].size, Some(3));
        assert_eq!(plan.executables.len(), 1);
        assert_eq!(plan.links.len(), 1);
        assert!(plan.directories.len() >= 2);
    }

    #[test]
    fn unsafe_runtime_paths_are_rejected() {
        let manifest = r#"{"files": {"../evil": {"type": "directory"}}}"#;
        let manifest: ComponentManifest = serde_json::from_str(manifest).unwrap();
        assert!(plan_install(Path::new("/rt"), &manifest).is_err());
    }

    #[test]
    fn link_targets_must_stay_inside_runtime() {
        assert!(link_stays_inside("lib/link", "modules"));
        assert!(link_stays_inside("lib/server/link", "../client/x"));
        assert!(!link_stays_inside("lib/link", "../../outside"));
        assert!(!link_stays_inside("link", "../outside"));
        assert!(!link_stays_inside("lib/link", "/etc/passwd"));
        assert!(!link_stays_inside("lib/link", "C:\\Windows"));
        assert!(!link_stays_inside("lib/link", ""));
    }

    #[test]
    fn marker_is_required_for_installed_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let bin = paths.runtime_dir("c").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(java_binary_name()), b"").unwrap();
        assert!(installed_runtime(&paths, "c").is_none(), "no marker → install was not completed");
        std::fs::write(paths.runtime_dir("c").join(MARKER_FILE), "17\n").unwrap();
        assert!(installed_runtime(&paths, "c").is_some());
    }
}
