//! Установка файлов версии: client.jar, библиотеки, индекс и объекты ассетов, конфиг логов, нативки.
//!
//! Принцип: сначала собираем СПИСОК задач (`DownloadTask`), потом отдаём его загрузчику.
//! Установщик не знает, как именно качается файл, а загрузчик — зачем нужен файл.

mod assets;
mod natives;

use tokio_util::sync::CancellationToken;

use crate::download::{DownloadTask, Downloader};
use crate::error::{CoreError, IoContext, Result};
use crate::mojang::resolve::{FileSpec, LibraryKind, ResolvedVersion};
use crate::paths::LauncherPaths;
use crate::progress::{InstallStage, ProgressCallback, ProgressEvent};

pub use assets::{asset_layout, materialize_game_resources, AssetLayout};
pub use natives::extract_natives;

/// Откуда качаются объекты ассетов (звуки, языки...).
pub const RESOURCES_URL: &str = "https://resources.download.minecraft.net";

pub async fn install_files(
    paths: &LauncherPaths,
    downloader: &Downloader,
    version: &ResolvedVersion,
    progress: &ProgressCallback,
    cancel: &CancellationToken,
) -> Result<()> {
    install_files_with(RESOURCES_URL, paths, downloader, version, progress, cancel).await
}

/// То же с произвольным адресом ассетов (зеркало или тестовый сервер).
pub async fn install_files_with(
    resources_url: &str,
    paths: &LauncherPaths,
    downloader: &Downloader,
    version: &ResolvedVersion,
    progress: &ProgressCallback,
    cancel: &CancellationToken,
) -> Result<()> {
    // 1. Основные файлы: client.jar, библиотеки, конфиг логов, индекс ассетов.
    progress(ProgressEvent::Stage { stage: InstallStage::CoreFiles });
    downloader.download_all(core_tasks(paths, version)?, progress, cancel).await?;

    // 2. Ассеты — после того, как скачан и прочитан индекс.
    if let Some(info) = &version.asset_index {
        progress(ProgressEvent::Stage { stage: InstallStage::Assets });
        let index = assets::read_index(&paths.asset_index(&info.id)).await?;
        downloader.download_all(assets::object_tasks(paths, &index, resources_url), progress, cancel).await?;
        if index.layout() == AssetLayout::Virtual {
            assets::materialize_virtual(paths, &info.id, index).await?;
        }
    }

    // 3. Нативки старого формата.
    progress(ProgressEvent::Stage { stage: InstallStage::Natives });
    extract_all_natives(paths, version).await?;
    Ok(())
}

/// На месте ли всё, что ставила `install_files`. Проверяем наличие, а не содержимое: это тысячи коротких обращений
/// к диску в отдельном потоке, десятки миллисекунд.
pub async fn files_present(paths: &LauncherPaths, version: &ResolvedVersion) -> bool {
    let Ok(mut files) = core_tasks(paths, version) else { return false };
    let mut folders = Vec::new();
    if let Some(info) = &version.asset_index {
        let Ok(index) = assets::read_index(&paths.asset_index(&info.id)).await else { return false };
        files.extend(assets::object_tasks(paths, &index, ""));
        if index.layout() == AssetLayout::Virtual {
            folders.push(paths.virtual_assets(&info.id));
        }
    }
    if version.libraries.iter().any(|lib| matches!(lib.kind, LibraryKind::Native { .. })) {
        folders.push(paths.natives_dir(&version.id));
    }
    tokio::task::spawn_blocking(move || files.iter().all(|file| file.dest.is_file()) && folders.iter().all(|dir| dir.is_dir()))
        .await
        .unwrap_or(false)
}

pub(crate) fn task_from(spec: &FileSpec, dest: std::path::PathBuf) -> DownloadTask {
    DownloadTask { url: spec.url.clone(), dest, sha1: spec.sha1.clone(), size: spec.size }
}

fn core_tasks(paths: &LauncherPaths, version: &ResolvedVersion) -> Result<Vec<DownloadTask>> {
    let mut tasks = Vec::new();

    let jar_path = paths.version_jar(version.jar_id());
    match &version.client {
        Some(spec) => tasks.push(task_from(spec, jar_path)),
        None if jar_path.exists() => {}
        None => {
            return Err(CoreError::InvalidManifest(format!(
                "version {} has no client download and {} is not installed",
                version.id,
                version.jar_id()
            )))
        }
    }

    for lib in &version.libraries {
        if let Some(spec) = &lib.file {
            tasks.push(task_from(spec, paths.library_path(&lib.path)));
        }
    }

    if let Some(logging) = &version.logging {
        tasks.push(task_from(&logging.file, paths.log_config(&logging.id)));
    }

    if let Some(index) = &version.asset_index {
        tasks.push(DownloadTask {
            url: index.url.clone(),
            dest: paths.asset_index(&index.id),
            sha1: Some(index.sha1.clone()),
            size: Some(index.size),
        });
    }
    Ok(tasks)
}

// ---- нативки ----

async fn extract_all_natives(paths: &LauncherPaths, version: &ResolvedVersion) -> Result<()> {
    let natives_dir = paths.natives_dir(&version.id);
    let jobs: Vec<(std::path::PathBuf, Vec<String>)> = version
        .libraries
        .iter()
        .filter_map(|lib| match &lib.kind {
            LibraryKind::Native { exclude } => Some((paths.library_path(&lib.path), exclude.clone())),
            LibraryKind::Classpath => None,
        })
        .collect();

    // Распаковка синхронная и нагружает диск/процессор, поэтому уводим её из async-потока.
    tokio::task::spawn_blocking(move || -> Result<()> {
        std::fs::create_dir_all(&natives_dir).at(&natives_dir)?;
        for (jar, exclude) in jobs {
            extract_natives(&jar, &natives_dir, &exclude)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| CoreError::Io(std::io::Error::other(e)))?
}
