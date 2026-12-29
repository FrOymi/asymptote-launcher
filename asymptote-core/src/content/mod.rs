//! Содержимое игровой папки: моды, ресурспаки и шейдеры.
//!
//! Своего списка лаунчер не ведёт: что лежит в папке, то и установлено. Поэтому файлы можно спокойно добавлять
//! и удалять руками, а поиск сам узнаёт уже поставленное по SHA1 (`modrinth.rs`).

mod describe;
pub mod modpack;
pub mod modrinth;
mod needs;
mod ranges;

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, IoContext, Result};
use crate::loaders::LoaderKind;
use crate::mojang::resolve::checked_file_name;

/// Так выключают моды и другие лаунчеры: загрузчик берёт только файлы `.jar`.
const DISABLED: &str = ".disabled";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentKind {
    Mods,
    ResourcePacks,
    Shaders,
}

impl ContentKind {
    /// Папка внутри игровой. До 1.6 ресурспаки назывались наборами текстур.
    pub fn folder(self, game_version: &str) -> &'static str {
        match self {
            Self::Mods => "mods",
            Self::ResourcePacks if before_resource_packs(game_version) => "texturepacks",
            Self::ResourcePacks => "resourcepacks",
            Self::Shaders => "shaderpacks",
        }
    }
}

fn before_resource_packs(game_version: &str) -> bool {
    let mut parts = game_version.split('.');
    let old_release = parts.next() == Some("1") && parts.next().and_then(|minor| minor.parse::<u32>().ok()).is_some_and(|minor| minor < 6);
    old_release || game_version.starts_with(['a', 'b'])
}

/// Где искать и что подойдёт: игровая папка, версия игры и загрузчик модов.
#[derive(Debug, Clone)]
pub struct ContentPlace {
    pub game_dir: PathBuf,
    pub game_version: String,
    pub loader: Option<LoaderKind>,
}

impl ContentPlace {
    pub fn dir(&self, kind: ContentKind) -> PathBuf {
        self.game_dir.join(kind.folder(&self.game_version))
    }

    /// Моды каких загрузчиков здесь работают.
    fn loaders(&self) -> &'static [LoaderKind] {
        match self.loader {
            None => &[],
            Some(LoaderKind::Fabric) => &[LoaderKind::Fabric],
            Some(LoaderKind::Quilt) => &[LoaderKind::Quilt, LoaderKind::Fabric],
            Some(LoaderKind::Forge) => &[LoaderKind::Forge],
            // Для 1.20.1 NeoForge ещё не отличался от Forge.
            Some(LoaderKind::NeoForge) if self.game_version == "1.20.1" => &[LoaderKind::NeoForge, LoaderKind::Forge],
            Some(LoaderKind::NeoForge) => &[LoaderKind::NeoForge],
        }
    }

    fn need_loader(&self, kind: ContentKind) -> Result<()> {
        if kind == ContentKind::Mods && self.loader.is_none() {
            return Err(CoreError::ModsNeedLoader);
        }
        Ok(())
    }

    fn file(&self, kind: ContentKind, name: &str) -> Result<PathBuf> {
        let name = checked_file_name(name.to_string()).map_err(|_| CoreError::InvalidName(name.to_string()))?;
        Ok(self.dir(kind).join(name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentItem {
    /// Имя файла в папке, оно же ключ для действий.
    pub file: String,
    /// Название из самого мода, а если его нет — имя файла без расширения.
    pub name: String,
    pub version: Option<String>,
    pub size: u64,
    /// Выключенный мод остаётся в папке, но игра его не видит.
    pub enabled: bool,
    /// Мод сделан только для этого загрузчика и здесь не заработает.
    pub wrong_loader: Option<LoaderKind>,
    /// Id модов, которых не хватает: без них игра не запустится.
    pub missing: Vec<String>,
    /// Названия включённых модов, вместе с которыми игра не запустится.
    pub conflicts: Vec<String>,
}

/// Что лежит в папке, по алфавиту. Папки у ресурспаков и шейдеров тоже считаются.
pub fn list(place: &ContentPlace, kind: ContentKind) -> Result<Vec<ContentItem>> {
    let paths = files(place, kind)?;
    let present = if kind == ContentKind::Mods {
        describe::read_ahead(&paths);
        needs::provided(place, &paths)
    } else {
        Default::default()
    };
    let enabled = needs::Enabled::read(place, if kind == ContentKind::Mods { &paths } else { &[] });
    let mut items: Vec<ContentItem> = paths
        .iter()
        .map(|path| ContentItem {
            missing: needs::missing(place, path, &present),
            conflicts: titles(place, &enabled.against(path)),
            ..item(place, kind, path)
        })
        .collect();
    if needs::runs_fabric(&present) {
        items.iter_mut().filter(|item| item.wrong_loader == Some(LoaderKind::Fabric)).for_each(|item| item.wrong_loader = None);
    }
    items.sort_by_cached_key(|item| (item.name.to_lowercase(), item.file.clone()));
    Ok(items)
}

fn files(place: &ContentPlace, kind: ContentKind) -> Result<Vec<PathBuf>> {
    let dir = place.dir(kind);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err).at(&dir),
    };
    let paths = entries.flatten().map(|entry| entry.path());
    Ok(paths.filter(|path| if path.is_dir() { kind != ContentKind::Mods && describe::is_pack_dir(path, kind) } else { has_extension(path, kind) }).collect())
}

fn has_extension(path: &Path, kind: ContentKind) -> bool {
    let name = file_name(path).to_lowercase();
    match kind {
        // До 1.6 моды бывали и в zip.
        ContentKind::Mods => [".jar", ".zip"].iter().any(|ext| name.strip_suffix(DISABLED).unwrap_or(&name).ends_with(ext)),
        ContentKind::ResourcePacks | ContentKind::Shaders => name.ends_with(".zip"),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn item(place: &ContentPlace, kind: ContentKind, path: &Path) -> ContentItem {
    let file = file_name(path);
    let enabled = !file.ends_with(DISABLED);
    let found = if kind == ContentKind::Mods { describe::read_mod(path) } else { Default::default() };
    let about = found.best(place.loaders()).or(found.about.first());
    let plain = file.strip_suffix(DISABLED).unwrap_or(&file);
    let plain = [".jar", ".zip"].iter().find_map(|ext| plain.strip_suffix(ext)).unwrap_or(plain);
    let suits = place.loader.is_none() || found.best(place.loaders()).is_some();
    ContentItem {
        name: about.and_then(|about| about.name.clone()).unwrap_or_else(|| plain.to_string()),
        version: about.and_then(|about| about.version.clone()),
        size: std::fs::metadata(path).map_or(0, |meta| if meta.is_file() { meta.len() } else { 0 }),
        enabled,
        wrong_loader: about.map(|about| about.loader).filter(|_| !suits),
        missing: Vec::new(),
        conflicts: Vec::new(),
        file,
    }
}

fn titles(place: &ContentPlace, mods: &[PathBuf]) -> Vec<String> {
    mods.iter().map(|path| item(place, ContentKind::Mods, path).name).collect()
}

/// Копирует файл в нужную папку, вид определяет по содержимому. Прежний файл с тем же именем уходит в корзину.
pub fn add(place: &ContentPlace, source: &Path, to_trash: ToTrash<'_>) -> Result<ContentKind> {
    let kind = describe::kind_of(source).ok_or_else(|| CoreError::UnsupportedContent(file_name(source)))?;
    place.need_loader(kind)?;
    let dest = place.file(kind, &file_name(source))?;
    if dest.exists() && std::fs::canonicalize(&dest).ok() == std::fs::canonicalize(source).ok() {
        return Ok(kind); // перетащили из этой же папки
    }
    let dir = place.dir(kind);
    std::fs::create_dir_all(&dir).at(&dir)?;
    let part = dir.join(format!("{}.part", file_name(source)));
    let copied = std::fs::copy(source, &part).at(source).and_then(|_| {
        if dest.exists() {
            to_trash(&dest).at(&dest)?;
        }
        std::fs::rename(&part, &dest).at(&dest)
    });
    if copied.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    copied.map(|()| kind)
}

/// Включает или выключает мод.
pub fn set_enabled(place: &ContentPlace, file: &str, enabled: bool) -> Result<()> {
    let from = place.file(ContentKind::Mods, file)?;
    let plain = file.strip_suffix(DISABLED).unwrap_or(file);
    let to = place.file(ContentKind::Mods, &if enabled { plain.to_string() } else { format!("{plain}{DISABLED}") })?;
    if from == to {
        return Ok(());
    }
    // `rename` молча затёр бы файл с таким именем.
    if to.exists() {
        return Err(CoreError::IoAt { path: to, source: std::io::ErrorKind::AlreadyExists.into() });
    }
    std::fs::rename(&from, &to).at(&from)
}

/// Путь файла, который лежит в папке; чужой путь подставить нельзя.
pub fn existing_file(place: &ContentPlace, kind: ContentKind, file: &str) -> Result<PathBuf> {
    let path = place.file(kind, file)?;
    std::fs::symlink_metadata(&path).at(&path)?;
    Ok(path)
}

/// Убирает файл в корзину системы. Ядро само этого не умеет: моды без возврата не удаляем.
pub type ToTrash<'a> = &'a (dyn Fn(&Path) -> std::io::Result<()> + Sync);

/// Чтобы не считать SHA1 сотен модов при каждом поиске.
type Fingerprint = (u64, Option<SystemTime>);

fn fingerprint(path: &Path) -> Option<Fingerprint> {
    let meta = std::fs::metadata(path).ok().filter(|meta| meta.is_file())?;
    Some((meta.len(), meta.modified().ok()))
}
