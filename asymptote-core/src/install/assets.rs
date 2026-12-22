//! Ассеты: индекс, объекты и три способа их разложить.
//!
//! * `Objects` (всё, начиная с 1.7.3): игра сама находит файлы в `assets/objects/<2 символа>/<хеш>`.
//! * `Virtual` (1.6–1.7.2, `"virtual": true`): игре нужны файлы под «человеческими» именами —
//!   копируем их в `assets/virtual/<индекс>/<имя>` и передаём эту папку как `${game_assets}`.
//! * `MapToResources` (до 1.6, `"map_to_resources": true`): игра ищет звуки в папке `resources`
//!   внутри игровой директории — копируем туда (у каждого инстанса своя копия).

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use crate::download::DownloadTask;
use crate::error::{CoreError, IoContext, Result};
use crate::mojang::resolve::{checked_relative_path, ResolvedVersion};
use crate::paths::{join_relative, LauncherPaths};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetLayout {
    Objects,
    Virtual,
    MapToResources,
}

#[derive(Debug, Deserialize)]
pub(super) struct AssetIndexFile {
    pub objects: HashMap<String, AssetObject>,
    #[serde(rename = "virtual", default)]
    pub is_virtual: bool,
    #[serde(default)]
    pub map_to_resources: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct AssetObject {
    pub hash: String,
    pub size: u64,
}

impl AssetIndexFile {
    pub fn layout(&self) -> AssetLayout {
        // Порядок как в официальном лаунчере: map_to_resources главнее virtual.
        if self.map_to_resources {
            AssetLayout::MapToResources
        } else if self.is_virtual {
            AssetLayout::Virtual
        } else {
            AssetLayout::Objects
        }
    }

    /// Хеши приходят из сети и становятся частью путей на диске — проверяем их заранее.
    fn validate(&self) -> Result<()> {
        for object in self.objects.values() {
            let valid = object.hash.len() >= 2 && object.hash.chars().all(|c| c.is_ascii_hexdigit());
            if !valid {
                return Err(CoreError::InvalidManifest(format!("bad asset hash '{}'", object.hash)));
            }
        }
        Ok(())
    }
}

pub(super) async fn read_index(path: &Path) -> Result<AssetIndexFile> {
    let bytes = tokio::fs::read(path).await.at(path)?;
    let index: AssetIndexFile = serde_json::from_slice(&bytes)?;
    index.validate()?;
    Ok(index)
}

/// Как разложены ассеты у этой версии. Если индекс ещё не скачан, считаем обычную раскладку.
pub async fn asset_layout(paths: &LauncherPaths, version: &ResolvedVersion) -> Result<AssetLayout> {
    let Some(info) = &version.asset_index else {
        return Ok(AssetLayout::Objects);
    };
    let path = paths.asset_index(&info.id);
    match tokio::fs::read(&path).await {
        Ok(bytes) => Ok(serde_json::from_slice::<AssetIndexFile>(&bytes)?.layout()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(AssetLayout::Objects),
        Err(err) => Err(err).at(&path),
    }
}

/// Список загрузок объектов. Один хеш может встречаться под несколькими именами — качаем его один раз.
pub(super) fn object_tasks(paths: &LauncherPaths, index: &AssetIndexFile, resources_url: &str) -> Vec<DownloadTask> {
    let mut unique: HashMap<&str, u64> = HashMap::new();
    for object in index.objects.values() {
        unique.insert(object.hash.as_str(), object.size);
    }
    let base = resources_url.trim_end_matches('/');
    unique
        .into_iter()
        .map(|(hash, size)| DownloadTask {
            url: format!("{base}/{}/{hash}", &hash[..2]),
            dest: paths.asset_object(hash),
            sha1: Some(hash.to_string()),
            size: Some(size),
        })
        .collect()
}

/// `Virtual`: раскладывает скачанные объекты по именам в `assets/virtual/<индекс>`.
pub(super) async fn materialize_virtual(paths: &LauncherPaths, index_id: &str, index: AssetIndexFile) -> Result<()> {
    let paths = paths.clone();
    let target = paths.virtual_assets(index_id);
    run_blocking(move || copy_objects(&paths, &index, &target)).await
}

/// `MapToResources`: копирует ассеты в `<игровая папка>/resources`. Для остальных раскладок ничего не делает.
pub async fn materialize_game_resources(paths: &LauncherPaths, version: &ResolvedVersion, game_dir: &Path) -> Result<()> {
    let Some(info) = &version.asset_index else {
        return Ok(());
    };
    let index_path = paths.asset_index(&info.id);
    if !index_path.exists() {
        return Ok(());
    }
    let index = read_index(&index_path).await?;
    if index.layout() != AssetLayout::MapToResources {
        return Ok(());
    }
    let paths = paths.clone();
    let target = game_dir.join("resources");
    run_blocking(move || copy_objects(&paths, &index, &target)).await
}

fn copy_objects(paths: &LauncherPaths, index: &AssetIndexFile, target_root: &Path) -> Result<()> {
    for (name, object) in &index.objects {
        let relative = checked_relative_path(name.clone())?;
        let dest = join_relative(target_root, &relative);
        if std::fs::metadata(&dest).is_ok_and(|m| m.len() == object.size) {
            continue; // уже на месте
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).at(parent)?;
        }
        let source = paths.asset_object(&object.hash);
        std::fs::copy(&source, &dest).at(&source)?;
    }
    Ok(())
}

async fn run_blocking<T, F>(job: F) -> Result<T>
where
    F: FnOnce() -> Result<T> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|e| CoreError::Io(std::io::Error::other(e)))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(json: &str) -> AssetIndexFile {
        let index: AssetIndexFile = serde_json::from_str(json).unwrap();
        index.validate().unwrap();
        index
    }

    #[test]
    fn layout_detection() {
        assert_eq!(index(r#"{"objects":{}}"#).layout(), AssetLayout::Objects);
        assert_eq!(index(r#"{"objects":{},"virtual":true}"#).layout(), AssetLayout::Virtual);
        assert_eq!(index(r#"{"objects":{},"map_to_resources":true}"#).layout(), AssetLayout::MapToResources);
        assert_eq!(index(r#"{"objects":{},"virtual":true,"map_to_resources":true}"#).layout(), AssetLayout::MapToResources);
    }

    #[test]
    fn object_tasks_deduplicate_hashes_and_build_urls() {
        let idx = index(
            r#"{"objects": {
                "a/one.ogg": {"hash": "ab0000000000000000000000000000000000cd01", "size": 10},
                "b/same.ogg": {"hash": "ab0000000000000000000000000000000000cd01", "size": 10},
                "c/two.ogg":  {"hash": "ff0000000000000000000000000000000000cd02", "size": 20}
            }}"#,
        );
        let paths = LauncherPaths::new("/data");
        let tasks = object_tasks(&paths, &idx, "https://resources.example/");
        assert_eq!(tasks.len(), 2);
        let task = tasks.iter().find(|t| t.size == Some(10)).unwrap();
        assert_eq!(task.url, "https://resources.example/ab/ab0000000000000000000000000000000000cd01");
        assert!(task.dest.ends_with(Path::new("ab").join("ab0000000000000000000000000000000000cd01")));
    }

    #[test]
    fn bad_asset_hash_is_rejected() {
        let idx: AssetIndexFile = serde_json::from_str(r#"{"objects": {"x": {"hash": "../../etc", "size": 1}}}"#).unwrap();
        assert!(idx.validate().is_err());
    }

    #[test]
    fn copy_objects_places_files_under_their_names() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let hash = "ab0000000000000000000000000000000000cd01";
        let object = paths.asset_object(hash);
        std::fs::create_dir_all(object.parent().unwrap()).unwrap();
        std::fs::write(&object, b"SOUND").unwrap();

        let idx = index(&format!(r#"{{"objects": {{"sound/click.ogg": {{"hash": "{hash}", "size": 5}}}}}}"#));
        let target = dir.path().join("out");
        copy_objects(&paths, &idx, &target).unwrap();
        assert_eq!(std::fs::read(target.join("sound").join("click.ogg")).unwrap(), b"SOUND");
        copy_objects(&paths, &idx, &target).unwrap(); // повтор безопасен
    }

    #[test]
    fn unsafe_asset_names_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let hash = "ab0000000000000000000000000000000000cd01";
        let idx = index(&format!(r#"{{"objects": {{"../evil.ogg": {{"hash": "{hash}", "size": 5}}}}}}"#));
        assert!(copy_objects(&paths, &idx, &dir.path().join("out")).is_err());
    }
}
