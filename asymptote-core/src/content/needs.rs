//! Каких модов не хватает. Сайту на слово не верим: авторы забывают указать там зависимости, а в самом файле
//! они записаны всегда, иначе загрузчик не узнал бы о них сам.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::{describe, file_name, ContentPlace, DISABLED};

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
