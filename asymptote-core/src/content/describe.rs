//! Что за файл перед нами: вид архива, а у мода — название, загрузчик, какие моды ему нужны и с какими он не работает.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use regex::Regex;
use serde_json::Value;
use zip::ZipArchive;

use super::ranges::Range;
use super::{fingerprint, ContentKind, Fingerprint};
use crate::loaders::LoaderKind;

/// Описание мода весит килобайты. Больше — это уже не описание.
const MAX_DESCRIPTION: u64 = 1024 * 1024;
/// Моды внутри мода: крупнее и глубже этого не заглядываем.
const MAX_NESTED: u64 = 64 * 1024 * 1024;
const MAX_DEPTH: u32 = 3;

/// Есть всегда: это сама игра, Java и загрузчики.
const BUILT_IN: [&str; 12] = [
    "minecraft", "java", "forge", "neoforge", "fml", "javafml", "lowcodefml", "fabricloader", "fabric-loader", "quilt_loader", "quilt_base",
    "mixinextras",
];

/// Условие на другой мод, если тот стоит.
#[derive(Debug, Clone)]
pub(super) struct Rule {
    pub id: String,
    pub range: Range,
    /// `true` — с такими версиями игра не запустится, `false` — запустится только с такими.
    pub breaks: bool,
}

/// Описание мода для одного загрузчика.
#[derive(Debug, Clone)]
pub(super) struct About {
    pub loader: LoaderKind,
    pub name: Option<String>,
    pub version: Option<String>,
    /// Под какими id мод виден остальным.
    pub ids: Vec<String>,
    /// Без каких модов игра не запустится.
    pub needs: Vec<String>,
    pub rules: Vec<Rule>,
    /// Старые описания (`mcmod.info`) требований толком не содержат.
    pub knows_needs: bool,
}

/// Всё, что удалось узнать о файле. Пусто, если это не мод или описания нет.
#[derive(Debug, Default)]
pub(super) struct ModFile {
    pub about: Vec<About>,
    nested: Vec<ModFile>,
}

impl ModFile {
    /// В одном файле бывает сразу несколько описаний, по одному на загрузчик: берём подходящее сборке.
    pub fn best(&self, wanted: &[LoaderKind]) -> Option<&About> {
        wanted.iter().find_map(|loader| self.about.iter().find(|about| about.loader == *loader))
    }

    /// Id мода и всех модов, вложенных в его файл.
    pub fn provides(&self, wanted: &[LoaderKind]) -> Vec<String> {
        self.versions(wanted).into_iter().map(|(id, _)| id).collect()
    }

    /// То же вместе с версиями.
    pub fn versions(&self, wanted: &[LoaderKind]) -> Vec<(String, Option<String>)> {
        let own = self.best(wanted).into_iter().flat_map(|about| about.ids.iter().map(|id| (id.clone(), about.version.clone())));
        own.chain(self.nested.iter().flat_map(|file| file.versions(wanted))).collect()
    }
}

type Archive<R> = ZipArchive<R>;

fn open(path: &Path) -> Option<Archive<std::io::BufReader<File>>> {
    ZipArchive::new(std::io::BufReader::new(File::open(path).ok()?)).ok()
}

fn bytes<R: Read + Seek>(archive: &mut Archive<R>, name: &str, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    archive.by_name(name).ok()?.take(limit).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn text<R: Read + Seek>(archive: &mut Archive<R>, name: &str) -> Option<String> {
    let bytes = bytes(archive, name, MAX_DESCRIPTION)?;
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

/// Разбор сотен модов с вложенными занимает секунды, поэтому неизменившийся файл второй раз не читаем.
pub(super) fn read_mod(path: &Path) -> Arc<ModFile> {
    type Known = HashMap<PathBuf, (Fingerprint, Arc<ModFile>)>;
    static CACHE: OnceLock<Mutex<Known>> = OnceLock::new();
    let Some(mark) = fingerprint(path) else { return Arc::default() };
    let cache = CACHE.get_or_init(Default::default);
    if let Some((at, file)) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(path) {
        if *at == mark {
            return file.clone();
        }
    }
    let file = Arc::new(open(path).map(|mut archive| read(&mut archive, 0)).unwrap_or_default());
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_path_buf(), (mark, file.clone()));
    file
}

/// Читает моды заранее в несколько потоков: в больших сборках их сотни.
pub(super) fn read_ahead(paths: &[PathBuf]) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(6)).min(paths.len());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(path) = paths.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    read_mod(path);
                }
            });
        }
    });
}

fn read<R: Read + Seek>(archive: &mut Archive<R>, depth: u32) -> ModFile {
    let mut about = Vec::new();
    about.extend(json(archive, "quilt.mod.json").map(|json| quilt(&json)));
    about.extend(json(archive, "fabric.mod.json").map(|json| fabric(&json)));
    about.extend(text(archive, "META-INF/neoforge.mods.toml").map(|toml| forge(&toml, LoaderKind::NeoForge)));
    if let Some(toml) = text(archive, "META-INF/mods.toml") {
        about.push(forge(&toml, LoaderKind::Forge));
    }
    if let Some(json) = json(archive, "mcmod.info") {
        if !about.iter().any(|a: &About| a.loader == LoaderKind::Forge) {
            let mods = json.get("modList").unwrap_or(&json);
            about.push(About {
                loader: LoaderKind::Forge,
                name: string(&mods[0]["name"]),
                version: string(&mods[0]["version"]).filter(|v| !v.contains('$')),
                ids: mods.as_array().into_iter().flatten().filter_map(|m| string(&m["modid"])).collect(),
                needs: Vec::new(),
                rules: Vec::new(),
                knows_needs: false,
            });
        }
    }

    let mut nested = Vec::new();
    if depth < MAX_DEPTH {
        let inside = |name: &&str| name.ends_with(".jar") && (name.starts_with("META-INF/jars/") || name.starts_with("META-INF/jarjar/"));
        let names: Vec<String> = archive.file_names().filter(inside).map(str::to_string).collect();
        for name in names {
            let inner = bytes(archive, &name, MAX_NESTED).and_then(|bytes| ZipArchive::new(Cursor::new(bytes)).ok());
            nested.extend(inner.map(|mut inner| read(&mut inner, depth + 1)));
        }
    }
    ModFile { about, nested }
}

fn needed(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut ids: Vec<String> = ids.into_iter().filter(|id| !BUILT_IN.contains(&id.as_str())).collect();
    ids.sort();
    ids.dedup();
    ids
}

fn rule(id: &str, range: Range, breaks: bool) -> Option<Rule> {
    (!BUILT_IN.contains(&id)).then(|| Rule { id: id.to_string(), range, breaks })
}

/// `"id": "условие"` или `"id": ["условие", "условие"]`.
fn fabric_rules(list: &Value, breaks: bool) -> Vec<Rule> {
    let range = |value: &Value| match value {
        Value::String(one) => Range::Fabric(vec![one.clone()]),
        Value::Array(any) => Range::Fabric(any.iter().filter_map(string).collect()),
        _ => Range::Any,
    };
    list.as_object().into_iter().flatten().filter_map(|(id, value)| rule(id, range(value), breaks)).collect()
}

fn fabric(json: &Value) -> About {
    let provides = json["provides"].as_array().into_iter().flatten().filter_map(string);
    About {
        loader: LoaderKind::Fabric,
        name: string(&json["name"]),
        version: string(&json["version"]).filter(|v| !v.contains('$')),
        ids: string(&json["id"]).into_iter().chain(provides).collect(),
        needs: needed(json["depends"].as_object().into_iter().flatten().map(|(id, _)| id.clone())),
        rules: [fabric_rules(&json["depends"], false), fabric_rules(&json["breaks"], true)].concat(),
        knows_needs: true,
    }
}

fn quilt(json: &Value) -> About {
    let about = &json["quilt_loader"];
    // Элемент списка — строка `группа:id` или объект с полем `id`.
    let id = |value: &Value| string(value).or_else(|| string(&value["id"])).map(|id| id.rsplit(':').next().unwrap_or_default().to_string());
    let list = |name: &str| about[name].as_array().cloned().unwrap_or_default();
    About {
        loader: LoaderKind::Quilt,
        name: string(&about["metadata"]["name"]),
        version: string(&about["version"]).filter(|v| !v.contains('$')),
        ids: string(&about["id"]).into_iter().chain(list("provides").iter().filter_map(id)).collect(),
        // `unless` — замена, с которой мод обойдётся; разбирать её незачем: лишнего лучше не требовать.
        needs: needed(list("depends").iter().filter(|v| v["optional"] != true && v["unless"].is_null()).filter_map(id)),
        // Диапазоны Quilt сложнее, поэтому замечаем только споры с любой версией.
        rules: list("breaks").iter().filter(|v| v["versions"].is_null() && v["unless"].is_null()).filter_map(id).filter_map(|id| rule(&id, Range::Any, true)).collect(),
        knows_needs: true,
    }
}

fn forge(source: &str, loader: LoaderKind) -> About {
    let Ok(toml) = source.parse::<toml::Table>() else {
        // Загрузчик терпимее нашего разборщика: хотя бы название найдём.
        let find = |key| toml_value(source, key);
        return About { loader, name: find("displayName"), version: None, ids: find("modId").into_iter().collect(), needs: Vec::new(), rules: Vec::new(), knows_needs: false };
    };
    let text = |table: &toml::Table, key: &str| table.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let tables = |value: Option<&toml::Value>| -> Vec<toml::Table> {
        value.and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_table().cloned()).collect()
    };
    let mods = tables(toml.get("mods"));
    let ids: Vec<String> = mods.iter().filter_map(|m| text(m, "modId")).collect();
    let provides = toml.get("provides").into_iter().chain(mods.iter().filter_map(|m| m.get("provides")));
    let provides: Vec<String> = provides.filter_map(|v| v.as_array()).flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();

    let groups = toml.get("dependencies").and_then(|v| v.as_table());
    let own = groups.into_iter().flatten().filter(|(owner, _)| ids.contains(owner)).flat_map(|(_, list)| tables(Some(list)));
    let own: Vec<toml::Table> = own.filter(|need| !text(need, "side").is_some_and(|side| side.eq_ignore_ascii_case("server"))).collect();
    // Диапазон действует и для необязательного мода, если тот стоит.
    let rules = own.iter().filter_map(|need| {
        let kind = text(need, "type").unwrap_or_default().to_lowercase();
        let range = text(need, "versionRange").map_or(Range::Any, Range::Maven);
        if kind == "discouraged" { None } else { rule(&text(need, "modId")?, range, kind == "incompatible") }
    });
    let rules = rules.collect();
    let required = own.iter().filter(|need| {
        // Forge пишет `mandatory`, NeoForge — `type`, и без него мод обязателен.
        match (need.get("mandatory").and_then(|v| v.as_bool()), text(need, "type")) {
            (_, Some(kind)) => kind.eq_ignore_ascii_case("required"),
            (Some(mandatory), None) => mandatory,
            (None, None) => loader == LoaderKind::NeoForge,
        }
    });
    // Моды на Kotlin часто указывают его только здесь.
    let language = text(&toml, "modLoader").filter(|name| name == "kotlinforforge");
    About {
        loader,
        name: mods.first().and_then(|m| text(m, "displayName")),
        // `${file.jarVersion}` и подобное подставляет уже сам загрузчик.
        version: mods.first().and_then(|m| text(m, "version")).filter(|v| !v.contains('$')),
        needs: needed(required.filter_map(|need| text(need, "modId")).chain(language)),
        rules,
        ids: ids.into_iter().chain(provides).collect(),
        knows_needs: true,
    }
}

fn json<R: Read + Seek>(archive: &mut Archive<R>, name: &str) -> Option<Value> {
    let text = text(archive, name)?;
    // Авторы модов оставляют в строках настоящие переводы строк, а строгий разбор их не принимает.
    serde_json::from_str(&text).or_else(|_| serde_json::from_str(&text.replace(['\n', '\r', '\t'], " "))).ok().or(Some(Value::Null))
}

fn string(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string)
}

/// Первое `ключ = "значение"` после `[[mods]]`.
fn toml_value(toml: &str, key: &str) -> Option<String> {
    let mods = &toml[toml.find("[[mods]]")?..];
    let line = Regex::new(&format!(r#"(?m)^\s*{key}\s*=\s*["']([^"'\r\n]+)["']"#)).ok()?;
    Some(line.captures(mods)?[1].trim().to_string())
}
