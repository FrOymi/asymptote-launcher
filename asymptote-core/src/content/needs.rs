//! Каких модов не хватает и какие не работают вместе. Сайту на слово не верим: авторы забывают указать там зависимости, а в самом файле
//! они записаны всегда, иначе загрузчик не узнал бы о них сам.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::describe::{self, ModFile, Rule};
use super::{file_name, ContentPlace, DISABLED};

/// Id всех включённых модов вместе с вложенными.
pub(super) fn provided(place: &ContentPlace, files: &[PathBuf]) -> HashSet<String> {
    let enabled = files.iter().filter(|path| !file_name(path).ends_with(DISABLED));
    enabled.flat_map(|path| describe::read_mod(path).provides(place.loaders())).collect()
}

/// Sinytra Connector запускает моды Fabric на Forge и NeoForge.
pub(super) fn runs_fabric(present: &HashSet<String>) -> bool {
    ["connector", "connectormod"].iter().any(|id| present.contains(*id))
}

pub(super) fn missing(place: &ContentPlace, path: &Path, present: &HashSet<String>) -> Vec<String> {
    let file = describe::read_mod(path);
    let own = file.provides(place.loaders());
    let needs = file.best(place.loaders()).map(|about| about.needs.clone()).unwrap_or_default();
    let mut missing: Vec<String> = needs.into_iter().filter(|id| !present.contains(id) && !own.contains(id)).map(|id| umbrella(&id).to_string()).collect();
    missing.dedup();
    missing.retain(|id| !present.contains(id));
    missing
}

/// Остался ли кто-то из включённых без того, что давал убранный файл.
pub(super) fn missing_after(place: &ContentPlace, files: &[PathBuf], gone: &Path, ids: &HashSet<String>) -> bool {
    let given = describe::read_mod(gone).provides(place.loaders());
    let enabled = files.iter().filter(|path| !file_name(path).ends_with(DISABLED));
    enabled.into_iter().any(|path| missing(place, path, ids).iter().any(|id| given.contains(id)))
}

/// Моды просят отдельные части Fabric API, но ставят его целиком.
fn umbrella(id: &str) -> &str {
    if id == "fabric" || (id.starts_with("fabric-") && !id.starts_with("fabric-language-") && !id.starts_with("fabric-permissions-api")) { "fabric-api" } else { id }
}

/// Под какими именами искать мод на сайте. Чаще всего имя страницы совпадает с id мода, остальное — известные исключения.
pub(super) fn site_names(id: &str) -> Vec<String> {
    let known = match id {
        "architectury" => "architectury-api",
        "kotlinforforge" => "kotlin-for-forge",
        "yet_another_config_lib_v3" | "yet_another_config_lib" => "yacl",
        "owo" => "owo-lib",
        "quilted_fabric_api" => "qsl",
        "cloth_config" | "cloth-config2" => "cloth-config",
        "forgeconfigapiport" => "forge-config-api-port",
        "resourcefullib" => "resourceful-lib",
        "resourcefulconfig" => "resourceful-config",
        _ if id.starts_with("cardinal-components") => "cardinal-components-api",
        _ => id,
    };
    let mut names = vec![known.to_string()];
    for other in [id.to_string(), id.replace('_', "-"), id.replace(['_', '-'], "")] {
        if !names.contains(&other) {
            names.push(other);
        }
    }
    names
}

/// Есть ли у файла свой список нужных модов. Если нет, остаётся верить сайту.
pub(super) fn knows_needs(place: &ContentPlace, path: &Path) -> bool {
    describe::read_mod(path).best(place.loaders()).is_some_and(|about| about.knows_needs)
}

pub(super) fn provides(place: &ContentPlace, path: &Path, id: &str) -> bool {
    describe::read_mod(path).provides(place.loaders()).iter().any(|own| own == id)
}

/// Включённые моды: с кем сравнивать, когда ищем споры.
pub(super) struct Enabled {
    place: ContentPlace,
    mods: Vec<Known>,
}

struct Known {
    path: PathBuf,
    file: Arc<ModFile>,
    versions: Vec<(String, Option<String>)>,
}

impl Known {
    fn read(place: &ContentPlace, path: &Path) -> Self {
        let file = describe::read_mod(path);
        Self { path: path.to_path_buf(), versions: file.versions(place.loaders()), file }
    }

    fn versions_of<'a>(&'a self, id: &'a str) -> impl Iterator<Item = Option<&'a str>> {
        self.versions.iter().filter(move |(own, _)| own == id).map(|(_, version)| version.as_deref())
    }
}

impl Enabled {
    pub fn read(place: &ContentPlace, files: &[PathBuf]) -> Self {
        let enabled = files.iter().filter(|path| !file_name(path).ends_with(DISABLED));
        Self { place: place.clone(), mods: enabled.map(|path| Known::read(place, path)).collect() }
    }

    /// Включённые моды, с которыми этот не уживётся: второй такой же, неподходящая версия или прямой запрет.
    pub fn against(&self, path: &Path) -> Vec<PathBuf> {
        let one = Known::read(&self.place, path);
        let others = || self.mods.iter().filter(|other| other.path != path);
        let bad = others().filter(|other| {
            // Сравниваем все id: прослойка для Accessories нарочно выдаёт себя за Curios, и вместе они работают.
            let ids = |known: &Known| known.file.best(self.place.loaders()).map(|about| about.ids.clone()).filter(|ids| !ids.is_empty());
            let twice = ids(&one).is_some_and(|own| ids(other) == Some(own));
            let all = || others().chain([&one]);
            twice || self.quarrel(&one, other, all()) || self.quarrel(other, &one, all())
        });
        bad.map(|other| other.path.clone()).collect()
    }

    /// Условия `one`, которые нарушает `other`. Нужная версия может найтись и у третьего мода, например вложенной.
    fn quarrel<'a>(&'a self, one: &Known, other: &Known, all: impl Iterator<Item = &'a Known> + Clone) -> bool {
        // Sodium заменяет собой Indium: загрузчик сам не возьмёт лишний мод, и его требования ничего не значат.
        let own = one.file.best(self.place.loaders()).and_then(|about| about.ids.first());
        let replaced = own.is_some_and(|id| other.versions_of(id).next().is_some());
        let broken = |rule: &Rule| {
            if replaced && !rule.breaks {
                return false;
            }
            if one.versions_of(&rule.id).next().is_some() || other.versions_of(&rule.id).next().is_none() {
                return false;
            }
            // Непонятную версию считаем подходящей.
            let wrong = |version: Option<&str>| rule.range.allows(version) == Some(rule.breaks);
            all.clone().all(|known| known.versions_of(&rule.id).all(wrong))
        };
        one.file.best(self.place.loaders()).is_some_and(|about| about.rules.iter().any(broken))
    }
}
