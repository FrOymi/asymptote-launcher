//! Загрузчики модов: Fabric, Quilt, Forge и NeoForge.
//!
//! Для остального ядра версия с загрузчиком — обычная версия, у которой есть `inheritsFrom`. Здесь мы только готовим
//! её манифест `versions/<id>/<id>.json`:
//! * Fabric и Quilt отдают готовый манифест, остаётся сохранить его под нашим именем;
//! * у Forge и NeoForge он лежит внутри установщика, и часть файлов нужно собрать на месте (`installer.rs`).
//!
//! Рядом лежит `loader.json`: по нему версия узнаёт, чем она сделана, и её можно восстановить с нуля.

pub mod catalog;
pub(crate) mod installer;

use futures::stream::{self, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::download::{fetch_bytes_with_retry, or_cancelled, Downloader, SERVICE_RETRIES};
use crate::error::{CoreError, IoContext, Result};
use crate::mojang::resolve::{checked_file_name, maven_path, DEFAULT_LIBRARIES_URL};
use crate::paths::LauncherPaths;
use crate::store;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

impl LoaderKind {
    pub const ALL: [LoaderKind; 4] = [Self::Fabric, Self::Quilt, Self::Forge, Self::NeoForge];

    fn key(self) -> &'static str {
        match self {
            Self::Fabric => "fabric",
            Self::Quilt => "quilt",
            Self::Forge => "forge",
            Self::NeoForge => "neoforge",
        }
    }
}

/// Загрузчик, выбранный для сборки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loader {
    pub kind: LoaderKind,
    pub version: String,
}

impl Loader {
    /// Имя папки в `versions/`: `1.21.1-fabric-0.19.2`.
    pub fn version_id(&self, game_version: &str) -> String {
        format!("{game_version}-{}-{}", self.kind.key(), self.version)
    }

    pub(crate) fn check(&self) -> Result<()> {
        checked_file_name(self.version.clone()).map(|_| ()).map_err(|_| CoreError::InvalidName(self.version.clone()))
    }
}

/// Содержимое `loader.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Description {
    pub game_version: String,
    pub loader: Loader,
}

fn description_path(paths: &LauncherPaths, id: &str) -> std::path::PathBuf {
    paths.version_dir(id).join("loader.json")
}

pub(crate) fn describe(paths: &LauncherPaths, id: &str) -> Option<Description> {
    store::read_json(&description_path(paths, id)).ok().flatten()
}

pub(crate) fn register(paths: &LauncherPaths, game_version: &str, loader: &Loader) -> Result<()> {
    loader.check()?;
    let id = checked_file_name(loader.version_id(game_version))?;
    let description = Description { game_version: game_version.to_string(), loader: loader.clone() };
    if describe(paths, &id).as_ref() == Some(&description) {
        return Ok(());
    }
    store::write_json(&description_path(paths, &id), &description)
}

/// Откуда берутся загрузчики (в тестах — локальный сервер).
#[derive(Debug, Clone)]
pub struct LoaderEndpoints {
    pub fabric: String,
    pub quilt: String,
    /// Maven-репозиторий Forge.
    pub forge: String,
    /// Какие версии Forge советуют его авторы.
    pub forge_promotions: String,
    /// Maven-репозиторий NeoForge.
    pub neoforge: String,
    /// Списки версий NeoForge.
    pub neoforge_versions: String,
}

impl Default for LoaderEndpoints {
    fn default() -> Self {
        Self {
            fabric: "https://meta.fabricmc.net/v2".into(),
            quilt: "https://meta.quiltmc.org/v3".into(),
            forge: "https://maven.minecraftforge.net".into(),
            forge_promotions: "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json".into(),
            neoforge: "https://maven.neoforged.net/releases".into(),
            neoforge_versions: "https://maven.neoforged.net/api/maven/versions/releases".into(),
        }
    }
}

/// Готовит манифест версии. Для Forge и NeoForge возвращает шаги, которые надо выполнить после скачивания игры и Java.
pub(crate) async fn prepare(
    endpoints: &LoaderEndpoints,
    paths: &LauncherPaths,
    downloader: &Downloader,
    id: &str,
    description: &Description,
    cancel: &CancellationToken,
) -> Result<Option<installer::Installer>> {
    let Description { game_version, loader } = description;
    let base = match loader.kind {
        LoaderKind::Fabric => &endpoints.fabric,
        LoaderKind::Quilt => &endpoints.quilt,
        LoaderKind::Forge | LoaderKind::NeoForge => {
            return installer::unpack(endpoints, paths, downloader, id, description, cancel).await.map(Some)
        }
    };
    if crate::version::read_raw(&paths.version_json(id)).is_ok() {
        return Ok(None); // манифест конкретной версии загрузчика не меняется
    }
    let url = catalog::url(base, &["versions", "loader", game_version, &loader.version, "profile", "json"])?;
    let bytes = or_cancelled(cancel, fetch_bytes_with_retry(downloader.client(), &url, SERVICE_RETRIES)).await??;
    let mut manifest: Value = serde_json::from_slice(&bytes)?;
    or_cancelled(cancel, fill_checksums(downloader.client(), &mut manifest)).await?;
    save_manifest(paths, id, game_version, manifest)?;
    Ok(None)
}

pub(crate) fn save_manifest(paths: &LauncherPaths, id: &str, game_version: &str, mut manifest: Value) -> Result<()> {
    let fields = manifest.as_object_mut().ok_or_else(|| CoreError::InvalidManifest(format!("{id} is not an object")))?;
    fields.insert("id".into(), json!(id));
    fields.insert("inheritsFrom".into(), json!(game_version));
    fields.remove("jar");
    store::write_json(&paths.version_json(id), &manifest)
}

/// У части библиотек загрузчиков в манифесте нет SHA1. Репозитории Maven хранят его рядом, в `<файл>.sha1`: без него
/// «Починить» не заметила бы испорченный файл. Не нашлось — не беда, библиотека скачается без проверки.
pub(crate) async fn fill_checksums(client: &Client, manifest: &mut Value) {
    let Some(libraries) = manifest.get_mut("libraries").and_then(Value::as_array_mut) else { return };
    let jobs: Vec<(usize, String)> = libraries
        .iter()
        .enumerate()
        .filter(|(_, lib)| ["downloads", "natives", "sha1"].iter().all(|key| lib.get(key).is_none()))
        .filter_map(|(i, lib)| {
            let base = lib["url"].as_str().unwrap_or(DEFAULT_LIBRARIES_URL).trim_end_matches('/');
            Some((i, format!("{base}/{}.sha1", maven_path(lib["name"].as_str()?, None).ok()?)))
        })
        .collect();
    let found: Vec<(usize, Option<String>)> = stream::iter(jobs)
        .map(|(i, url)| async move {
            let bytes = fetch_bytes_with_retry(client, &url, 2).await.unwrap_or_default();
            let sha1 = String::from_utf8_lossy(&bytes).trim().to_string();
            (i, (sha1.len() == 40 && sha1.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sha1))
        })
        .buffer_unordered(8)
        .collect()
        .await;
    for (i, sha1) in found {
        if let Some(sha1) = sha1 {
            libraries[i]["sha1"] = json!(sha1);
        }
    }
}

/// Временная папка установщика Forge. Убирается, как только версия собрана.
pub(crate) fn work_dir(paths: &LauncherPaths, id: &str) -> std::path::PathBuf {
    paths.version_dir(id).join("installer")
}

pub(crate) fn clean(paths: &LauncherPaths, id: &str) -> Result<()> {
    let dir = work_dir(paths, id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).at(&dir)?;
    }
    Ok(())
}
