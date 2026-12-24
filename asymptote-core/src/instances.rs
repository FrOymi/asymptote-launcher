//! Сборки: именованные копии игры со своей папкой (миры, моды, настройки).
//!
//! Файлы самой игры (`versions/`, `libraries/`, `assets/`) общие, поэтому десять сборок на 1.21.4
//! не занимают место десяти установок. Описание сборки лежит внутри её папки
//! (`instances/<id>/asymptote-instance.json`): папку можно скопировать на другой компьютер целиком.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::content::modpack::Modpack;
use crate::error::{CoreError, IoContext, Result};
use crate::loaders::Loader;
use crate::mojang::manifest::VersionManifest;
use crate::mojang::resolve::checked_file_name;
use crate::old_layout::SHARED;
use crate::paths::LauncherPaths;
use crate::store;

const DESCRIPTION_FILE: &str = "asymptote-instance.json";
const MAX_NAME_CHARS: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    /// Имя папки. Не меняется при переименовании сборки.
    pub id: String,
    /// Имя для человека: любые символы, может повторяться.
    pub name: String,
    /// Версия игры.
    pub version_id: String,
    /// Загрузчик модов; `None` — игра без модов.
    #[serde(default)]
    pub loader: Option<Loader>,
    /// Готовая сборка с сайта; `None` — собрана самим игроком.
    #[serde(default)]
    pub pack: Option<Modpack>,
    /// Своя память для сборки; `None` — как в общих настройках.
    #[serde(default)]
    pub max_memory_mb: Option<u32>,
    /// Секунды с 1970 года.
    #[serde(default)]
    pub created_at: u64,
}

impl Instance {
    /// Содержимое готовой сборки ещё не скачано.
    pub fn is_pending(&self) -> bool {
        self.pack.as_ref().is_some_and(|pack| !pack.ready)
    }

    /// Какую версию из `versions/` запускать.
    pub fn launch_id(&self) -> String {
        self.loader.as_ref().map_or_else(|| self.version_id.clone(), |loader| loader.version_id(&self.version_id))
    }
}

fn description(paths: &LauncherPaths, id: &str) -> PathBuf {
    paths.instance_dir(id).join(DESCRIPTION_FILE)
}

/// Все сборки по порядку создания. Папки без описания (это обычные версии) пропускаются.
pub fn list(paths: &LauncherPaths) -> Result<Vec<Instance>> {
    let dir = paths.instances();
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).at(&dir)? {
        let id = entry.at(&dir)?.file_name().to_string_lossy().into_owned();
        if let Some(mut instance) = store::read_json::<Instance>(&description(paths, &id))? {
            instance.id = id; // папку могли переименовать или скопировать
            out.push(instance);
        }
    }
    out.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
    Ok(out)
}

pub(crate) fn is_build(paths: &LauncherPaths, id: &str) -> bool {
    description(paths, id).is_file()
}

/// Имя, которое нужно папке обычной версии. Сборка «25w03a» не должна занять папку снапшота 25w03a.
fn is_taken_by_version(paths: &LauncherPaths, id: &str) -> bool {
    let list = std::fs::read(paths.version_list_cache()).ok().and_then(|bytes| serde_json::from_slice::<VersionManifest>(&bytes).ok());
    id == SHARED || paths.version_dir(id).exists() || list.is_some_and(|list| list.versions.iter().any(|v| v.id.eq_ignore_ascii_case(id)))
}

pub fn get(paths: &LauncherPaths, id: &str) -> Result<Instance> {
    let id = checked_file_name(id.to_string()).map_err(|_| CoreError::InvalidName(id.to_string()))?;
    let mut instance = store::read_json::<Instance>(&description(paths, &id))?
        .ok_or_else(|| CoreError::InstanceNotFound(id.clone()))?;
    instance.id = id;
    Ok(instance)
}

pub fn create(paths: &LauncherPaths, name: &str, version_id: &str, loader: Option<Loader>, pack: Option<Modpack>) -> Result<Instance> {
    let name = checked_name(name)?;
    checked_file_name(version_id.to_string()).map_err(|_| CoreError::InvalidName(version_id.to_string()))?;
    loader.as_ref().map_or(Ok(()), Loader::check)?;

    let instances = paths.instances();
    std::fs::create_dir_all(&instances).at(&instances)?;
    let slug = slug(&name);
    let mut n = 1;
    let id = loop {
        let id = if n == 1 { slug.clone() } else { format!("{slug}-{n}") };
        if !is_taken_by_version(paths, &id) {
            // `create_dir` атомарно занимает имя: две одинаковые сборки не попадут в одну папку.
            match std::fs::create_dir(paths.instance_dir(&id)) {
                Ok(()) => break id,
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(err).at(paths.instance_dir(&id)),
            }
        }
        n += 1;
    };
    let created_at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let instance = Instance { id, name, version_id: version_id.to_string(), loader, pack, max_memory_mb: None, created_at };
    save(paths, &instance)?;
    Ok(instance)
}

pub(crate) fn save(paths: &LauncherPaths, instance: &Instance) -> Result<()> {
    store::write_json(&description(paths, &instance.id), instance)
}

/// Меняет имя и память. Версия и папка остаются прежними.
pub fn update(paths: &LauncherPaths, id: &str, name: &str, max_memory_mb: Option<u32>) -> Result<Instance> {
    let mut instance = get(paths, id)?;
    instance.name = checked_name(name)?;
    instance.max_memory_mb = max_memory_mb;
    save(paths, &instance)?;
    Ok(instance)
}

fn checked_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(CoreError::InvalidName(name.to_string()));
    }
    Ok(name.to_string())
}

/// Имя папки только из латиницы, цифр и `-`: Java 8 и часть модов плохо переносят другие символы в пути.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        match transliterate(c) {
            Some(text) => out.push_str(text),
            None if c.is_ascii_alphanumeric() => out.push(c),
            None if !out.is_empty() && !out.ends_with('-') => out.push('-'),
            None => {}
        }
    }
    let out = out.trim_matches('-').to_string();
    // `con`, `nul`, `com1`... — зарезервированные имена устройств Windows.
    let device = matches!(out.as_str(), "con" | "prn" | "aux" | "nul")
        || (out.len() == 4 && (out.starts_with("com") || out.starts_with("lpt")) && out.ends_with(|c: char| c.is_ascii_digit()));
    if out.is_empty() || device {
        return "build".to_string();
    }
    out
}

fn transliterate(c: char) -> Option<&'static str> {
    Some(match c {
        'а' => "a", 'б' => "b", 'в' => "v", 'г' | 'ґ' => "g", 'д' => "d", 'е' | 'э' => "e", 'ё' => "yo", 'є' => "ye",
        'ж' => "zh", 'з' => "z", 'и' => "i", 'і' => "i", 'ї' => "yi", 'й' => "y", 'к' => "k", 'л' => "l", 'м' => "m",
        'н' => "n", 'о' => "o", 'п' => "p", 'р' => "r", 'с' => "s", 'т' => "t", 'у' | 'ў' => "u", 'ф' => "f",
        'х' => "h", 'ц' => "ts", 'ч' => "ch", 'ш' => "sh", 'щ' => "sch", 'ъ' | 'ь' => "", 'ы' => "y", 'ю' => "yu",
        'я' => "ya",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_version_and_name_can_be_used_many_times() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let a = create(&paths, "Моя сборка", "1.21.4", None, None).unwrap();
        let b = create(&paths, "Моя сборка", "1.21.4", None, None).unwrap();
        assert_eq!((a.id.as_str(), b.id.as_str()), ("moya-sborka", "moya-sborka-2"));
        assert_eq!(list(&paths).unwrap().len(), 2);

        let loader = Loader { kind: crate::loaders::LoaderKind::Fabric, version: "0.19.2".into() };
        let c = create(&paths, "С модами", "1.21.4", Some(loader), None).unwrap();
        assert_eq!((a.launch_id().as_str(), c.launch_id().as_str()), ("1.21.4", "1.21.4-fabric-0.19.2"));
        assert_eq!(get(&paths, &c.id).unwrap(), c);
        assert!(create(&paths, "x", "1.21.4", Some(Loader { kind: crate::loaders::LoaderKind::Forge, version: "../1".into() }), None).is_err());

        let renamed = update(&paths, &a.id, "Другая", Some(6144)).unwrap();
        assert_eq!((renamed.id, renamed.name), (a.id, "Другая".to_string()));
    }

    #[test]
    fn unsafe_names_never_become_paths() {
        assert_eq!(slug("../../etc"), "etc");
        assert_eq!(slug("CON"), "build");
        assert_eq!(slug("我的世界"), "build");
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        assert_ne!(create(&paths, "Default", "1.0", None, None).unwrap().id, "default");
        std::fs::create_dir_all(paths.version_dir("25w03a")).unwrap();
        assert_eq!(create(&paths, "25w03a", "25w03a", None, None).unwrap().id, "25w03a-2");
        assert!(matches!(create(&paths, "  ", "1.0", None, None), Err(CoreError::InvalidName(_))));
        assert!(matches!(create(&paths, "x", "../1", None, None), Err(CoreError::InvalidName(_))));
        assert!(matches!(get(&paths, ".."), Err(CoreError::InvalidName(_))));
    }
}
