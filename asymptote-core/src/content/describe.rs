//! Что за файл перед нами: вид архива, название и загрузчик мода.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use regex::Regex;
use serde_json::Value;
use zip::ZipArchive;

use super::ContentKind;
use crate::loaders::LoaderKind;

/// Описание мода весит килобайты. Больше — это уже не описание.
const MAX_DESCRIPTION: u64 = 1024 * 1024;

#[derive(Default)]
pub(super) struct About {
    pub name: Option<String>,
    pub version: Option<String>,
    /// Пусто, если узнать не удалось.
    pub loaders: Vec<LoaderKind>,
}

type Archive = ZipArchive<std::io::BufReader<File>>;

fn open(path: &Path) -> Option<Archive> {
    ZipArchive::new(std::io::BufReader::new(File::open(path).ok()?)).ok()
}

fn text(archive: &mut Archive, name: &str) -> Option<String> {
    let mut bytes = Vec::new();
    archive.by_name(name).ok()?.take(MAX_DESCRIPTION).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string())
}

pub(super) fn kind_of(path: &Path) -> Option<ContentKind> {
    if !path.is_file() {
        return None;
    }
    let extension = path.extension()?.to_string_lossy().to_lowercase();
    let archive = open(path)?;
    match extension.as_str() {
        "jar" => Some(ContentKind::Mods),
        "zip" => {
            let has = |found: fn(&str) -> bool| archive.file_names().any(found);
            // Шейдеры проверяем первыми: у некоторых есть и pack.mcmeta.
            if has(|name| name.starts_with("shaders/")) {
                Some(ContentKind::Shaders)
            } else if has(|name| matches!(name, "pack.mcmeta" | "pack.txt")) {
                Some(ContentKind::ResourcePacks)
            } else if has(|name| name == "mcmod.info") {
                Some(ContentKind::Mods)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(super) fn is_pack_dir(path: &Path, kind: ContentKind) -> bool {
    match kind {
        ContentKind::Shaders => path.join("shaders").is_dir(),
        _ => path.join("pack.mcmeta").is_file(),
    }
}

/// В одном файле бывает сразу несколько описаний, по одному на загрузчик: берём подходящее сборке.
pub(super) fn describe_mod(path: &Path, wanted: &[LoaderKind]) -> About {
    let Some(mut archive) = open(path) else { return About::default() };
    let mut found: Vec<(LoaderKind, Option<String>, Option<String>)> = Vec::new();
    if let Some(json) = json(&mut archive, "quilt.mod.json") {
        let about = &json["quilt_loader"];
        found.push((LoaderKind::Quilt, string(&about["metadata"]["name"]), string(&about["version"])));
    }
    if let Some(json) = json(&mut archive, "fabric.mod.json") {
        found.push((LoaderKind::Fabric, string(&json["name"]), string(&json["version"])));
    }
    if let Some(toml) = text(&mut archive, "META-INF/neoforge.mods.toml") {
        found.push((LoaderKind::NeoForge, toml_value(&toml, "displayName"), toml_value(&toml, "version")));
    }
    if let Some(toml) = text(&mut archive, "META-INF/mods.toml") {
        found.push((LoaderKind::Forge, toml_value(&toml, "displayName"), toml_value(&toml, "version")));
    }
    if let Some(json) = json(&mut archive, "mcmod.info") {
        let about = json.get("modList").unwrap_or(&json)[0].clone();
        found.push((LoaderKind::Forge, string(&about["name"]), string(&about["version"])));
    }

    let best = found.iter().find(|(loader, ..)| wanted.contains(loader)).or(found.first()).cloned();
    let (name, version) = best.map_or((None, None), |(_, name, version)| (name, version));
    // `${file.jarVersion}` и подобное подставляет уже сам загрузчик.
    About { name, version: version.filter(|v| !v.contains('$')), loaders: found.into_iter().map(|(loader, ..)| loader).collect() }
}

fn json(archive: &mut Archive, name: &str) -> Option<Value> {
    let text = text(archive, name)?;
    // Авторы модов оставляют в строках настоящие переводы строк, а строгий разбор их не принимает.
    serde_json::from_str(&text).or_else(|_| serde_json::from_str(&text.replace(['\n', '\r', '\t'], " "))).ok().or(Some(Value::Null))
}

fn string(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string)
}

/// Первое `ключ = "значение"` после `[[mods]]`. Целый разборщик TOML ради двух строк не нужен.
fn toml_value(toml: &str, key: &str) -> Option<String> {
    let mods = &toml[toml.find("[[mods]]")?..];
    let line = Regex::new(&format!(r#"(?m)^\s*{key}\s*=\s*["']([^"'\r\n]+)["']"#)).ok()?;
    Some(line.captures(mods)?[1].trim().to_string())
}
