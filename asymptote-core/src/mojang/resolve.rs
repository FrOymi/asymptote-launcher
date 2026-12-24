//! Нормализация манифеста: `RawVersion` → `ResolvedVersion`.
//!
//! Здесь живёт ВСЯ разница между 1.7.10 и 26.1:
//! * `minecraftArguments` (строка) превращается в тот же список аргументов, что и `arguments.game`;
//! * нативки старого формата (`natives` + `classifiers`) становятся `LibraryKind::Native`;
//! * библиотеки без блока `downloads` (Fabric, старый Forge) получают путь и URL по Maven-координатам;
//! * библиотеки, не подходящие текущей платформе, отбрасываются.
//!
//! Установщик и сборщик команды запуска работают только с `ResolvedVersion`.

use std::collections::HashSet;

use crate::error::{CoreError, Result};
use crate::mojang::raw::{Argument, AssetIndexInfo, RawArtifact, RawLibrary, RawVersion};
use crate::mojang::rules::{rules_allow, RuleContext};
use crate::platform::Platform;

/// Репозиторий библиотек Mojang — база по умолчанию, если у библиотеки нет своего `url`.
pub const DEFAULT_LIBRARIES_URL: &str = "https://libraries.minecraft.net/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSpec {
    pub url: String,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}

impl FileSpec {
    /// `None`, если URL пустой: такой файл лаунчер не качает (его кладёт установщик Forge и т.п.).
    fn from_artifact(artifact: &RawArtifact) -> Option<Self> {
        if artifact.url.is_empty() {
            return None;
        }
        Some(Self { url: artifact.url.clone(), sha1: artifact.sha1.clone(), size: artifact.size })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryKind {
    /// Обычная библиотека: попадает в classpath.
    Classpath,
    /// Нативки старого формата: НЕ в classpath, распаковываются в папку natives.
    Native { exclude: Vec<String> },
}

#[derive(Debug, Clone)]
pub struct ResolvedLibrary {
    pub name: String,
    /// Путь относительно папки `libraries/`.
    pub path: String,
    pub file: Option<FileSpec>,
    pub kind: LibraryKind,
}

#[derive(Debug, Clone)]
pub struct LoggingSpec {
    pub id: String,
    /// Шаблон JVM-аргумента с `${path}`.
    pub argument: String,
    pub file: FileSpec,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaRequirement {
    /// Имя рантайма Mojang (`java-runtime-delta`, `jre-legacy`, ...).
    pub component: String,
    pub major_version: u32,
}

#[derive(Debug, Clone, Default)]
pub struct ResolvedArguments {
    pub jvm: Vec<Argument>,
    pub game: Vec<Argument>,
    pub default_user_jvm: Vec<Argument>,
    /// Аргументы игры заданы одной строкой (`minecraftArguments`): такая строка всегда полная.
    pub legacy: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedVersion {
    pub id: String,
    pub kind: String,
    pub inherits_from: Option<String>,
    /// Явно указанный `jar`; `None` значит «свой собственный» (см. `jar_id`).
    pub jar: Option<String>,
    pub main_class: String,
    pub client: Option<FileSpec>,
    pub libraries: Vec<ResolvedLibrary>,
    pub asset_index: Option<AssetIndexInfo>,
    pub logging: Option<LoggingSpec>,
    pub java: Option<JavaRequirement>,
    pub arguments: ResolvedArguments,
}

impl ResolvedVersion {
    /// Нормализует один манифест. Результат ещё может быть «неполным» (у версии с
    /// `inheritsFrom` не хватает частей) — полноту проверяет `validate` после слияния.
    pub fn from_raw(raw: RawVersion, platform: &Platform) -> Result<Self> {
        let libraries = resolve_libraries(&raw.libraries, platform)?;
        let arguments = resolve_arguments(&raw);

        let client = raw
            .downloads
            .as_ref()
            .and_then(|d| d.client.as_ref())
            .and_then(FileSpec::from_artifact);

        let logging = match raw.logging.and_then(|l| l.client) {
            Some(c) => Some(LoggingSpec {
                id: checked_file_name(c.file.id)?,
                argument: c.argument,
                file: FileSpec { url: c.file.url, sha1: c.file.sha1, size: c.file.size },
            }),
            None => None,
        };

        let asset_index = match raw.asset_index {
            Some(mut index) => {
                index.id = checked_file_name(index.id)?;
                Some(index)
            }
            None => None,
        };

        let java = raw.java_version.map(|j| JavaRequirement {
            component: if j.component.is_empty() { "jre-legacy".into() } else { j.component },
            major_version: j.major_version,
        });

        Ok(Self {
            id: raw.id,
            kind: raw.kind.unwrap_or_else(|| "release".to_string()),
            inherits_from: raw.inherits_from,
            jar: raw.jar,
            main_class: raw.main_class.unwrap_or_default(),
            client,
            libraries,
            asset_index,
            logging,
            java,
            arguments,
        })
    }

    /// Проверка «версия достаточно полная, чтобы её запускать».
    pub fn validate(&self) -> Result<()> {
        if self.main_class.trim().is_empty() {
            return Err(CoreError::InvalidManifest(format!("version {} has no mainClass", self.id)));
        }
        Ok(())
    }

    /// Чей `<id>.jar` кладётся в classpath: у Fabric/Forge это обычно ванильная версия-родитель.
    pub fn jar_id(&self) -> &str {
        self.jar.as_deref().unwrap_or(&self.id)
    }

    /// Какая Java нужна. У версий без `javaVersion` (старше ~1.17) это Java 8.
    pub fn java_requirement(&self) -> JavaRequirement {
        self.java.clone().unwrap_or(JavaRequirement { component: "jre-legacy".into(), major_version: 8 })
    }

    /// Значение `${assets_index_name}`.
    pub fn asset_index_name(&self) -> &str {
        self.asset_index.as_ref().map_or("legacy", |i| i.id.as_str())
    }

    /// Слияние по `inheritsFrom`: `self` — потомок (loader), `parent` — ванильная версия.
    /// Потомок главнее: его библиотеки идут первыми и вытесняют одноимённые из родителя,
    /// аргументы объединяются (сначала родителя, потом потомка). Исключение — старый формат: строка
    /// `minecraftArguments` у Forge повторяет все аргументы игры, поэтому заменяет родительскую.
    pub fn inherit(self, parent: ResolvedVersion) -> ResolvedVersion {
        let jar = self.jar.clone().or_else(|| Some(parent.jar_id().to_string()));

        let own_keys: HashSet<String> = self.libraries.iter().map(ResolvedLibrary::key).collect();
        let mut libraries = self.libraries;
        // Старый Forge перечисляет и библиотеки самой игры, но без проверочных сумм: у родителя они есть.
        for lib in libraries.iter_mut().filter(|lib| lib.file.as_ref().is_some_and(|file| file.sha1.is_none())) {
            if let Some(same) = parent.libraries.iter().find(|p| p.name == lib.name && p.key() == lib.key()) {
                *lib = same.clone();
            }
        }
        libraries.extend(parent.libraries.into_iter().filter(|lib| !own_keys.contains(&lib.key())));

        let mut jvm = parent.arguments.jvm;
        jvm.extend(self.arguments.jvm);
        let legacy = self.arguments.legacy;
        let mut game = if legacy { Vec::new() } else { parent.arguments.game };
        game.extend(self.arguments.game);
        let mut default_user_jvm = parent.arguments.default_user_jvm;
        default_user_jvm.extend(self.arguments.default_user_jvm);

        ResolvedVersion {
            id: self.id,
            kind: self.kind,
            inherits_from: self.inherits_from,
            jar,
            main_class: if self.main_class.trim().is_empty() { parent.main_class } else { self.main_class },
            client: self.client.or(parent.client),
            libraries,
            asset_index: self.asset_index.or(parent.asset_index),
            logging: self.logging.or(parent.logging),
            java: self.java.or(parent.java),
            arguments: ResolvedArguments { jvm, game, default_user_jvm, legacy: legacy || parent.arguments.legacy },
        }
    }

    /// Старый Forge: полный манифест + `"jar": "1.7.10"`. Библиотеки и аргументы у него уже полные,
    /// поэтому из «базовой» версии берём только то, чего не хватает.
    pub fn fill_missing_from(&mut self, base: &ResolvedVersion) {
        if self.client.is_none() {
            self.client = base.client.clone();
        }
        if self.asset_index.is_none() {
            self.asset_index = base.asset_index.clone();
        }
        if self.logging.is_none() {
            self.logging = base.logging.clone();
        }
        if self.java.is_none() {
            self.java = base.java.clone();
        }
    }
}

impl ResolvedLibrary {
    /// Идентичность библиотеки без версии: `group:artifact:classifier:is_native`.
    fn key(&self) -> String {
        let mut parts = self.name.split(':');
        let group = parts.next().unwrap_or_default();
        let artifact = parts.next().unwrap_or_default();
        let _version = parts.next();
        let classifier = parts.next().unwrap_or_default();
        format!("{group}:{artifact}:{classifier}:{}", matches!(self.kind, LibraryKind::Native { .. }))
    }
}

fn resolve_arguments(raw: &RawVersion) -> ResolvedArguments {
    if let Some(args) = &raw.arguments {
        return ResolvedArguments {
            jvm: args.jvm.clone(),
            game: args.game.clone(),
            default_user_jvm: args.default_user_jvm.clone(),
            legacy: false,
        };
    }
    if let Some(legacy) = &raw.minecraft_arguments {
        return ResolvedArguments {
            jvm: Vec::new(), // JVM-аргументы старых версий лаунчер добавляет сам (см. launch)
            game: legacy.split_whitespace().map(|s| Argument::Plain(s.to_string())).collect(),
            default_user_jvm: Vec::new(),
            legacy: true,
        };
    }
    ResolvedArguments::default()
}

pub(crate) fn resolve_libraries(raw: &[RawLibrary], platform: &Platform) -> Result<Vec<ResolvedLibrary>> {
    let no_features = HashSet::new();
    let ctx = RuleContext { platform, features: &no_features };
    let mut out = Vec::new();

    for lib in raw {
        if !rules_allow(&lib.rules, &ctx) {
            continue;
        }
        let base_url = lib.url.as_deref().unwrap_or(DEFAULT_LIBRARIES_URL);
        let downloads = lib.downloads.as_ref();

        // 1. Обычный артефакт.
        match downloads.and_then(|d| d.artifact.as_ref()) {
            Some(artifact) => out.push(ResolvedLibrary {
                name: lib.name.clone(),
                path: artifact_path(artifact, &lib.name, None)?,
                file: FileSpec::from_artifact(artifact),
                kind: LibraryKind::Classpath,
            }),
            // Нет блока downloads вообще (Fabric, старый Forge): всё берём из Maven-координат.
            None if downloads.is_none() && lib.natives.is_none() => {
                let path = checked_relative_path(maven_path(&lib.name, None)?)?;
                let file = FileSpec { url: join_url(base_url, &path), sha1: lib.sha1.clone(), size: lib.size };
                out.push(ResolvedLibrary {
                    name: lib.name.clone(),
                    path,
                    file: Some(file),
                    kind: LibraryKind::Classpath,
                });
            }
            None => {}
        }

        // 2. Нативки старого формата для нашей ОС.
        if let Some(template) = lib.natives.as_ref().and_then(|n| n.get(&platform.os)) {
            let classifier = template.replace("${arch}", platform.pointer_width());
            let exclude = lib.extract.as_ref().map(|e| e.exclude.clone()).unwrap_or_default();
            let from_classifiers = downloads.and_then(|d| d.classifiers.as_ref()).and_then(|c| c.get(&classifier));

            let (path, file) = match (from_classifiers, downloads) {
                (Some(artifact), _) => {
                    (artifact_path(artifact, &lib.name, Some(&classifier))?, FileSpec::from_artifact(artifact))
                }
                (None, None) => {
                    let path = checked_relative_path(maven_path(&lib.name, Some(&classifier))?)?;
                    let file = FileSpec { url: join_url(base_url, &path), sha1: None, size: None };
                    (path, Some(file))
                }
                // Блок downloads есть, но для этого классификатора файла нет — нативок для платформы нет.
                (None, Some(_)) => continue,
            };
            out.push(ResolvedLibrary { name: lib.name.clone(), path, file, kind: LibraryKind::Native { exclude } });
        }
    }
    Ok(out)
}

fn artifact_path(artifact: &RawArtifact, name: &str, classifier: Option<&str>) -> Result<String> {
    let path = match &artifact.path {
        Some(p) => p.clone(),
        None => maven_path(name, classifier)?,
    };
    checked_relative_path(path)
}

/// `group:artifact:version[:classifier][@ext]` → `group/as/dirs/artifact/version/artifact-version[-classifier].ext`
pub fn maven_path(name: &str, classifier: Option<&str>) -> Result<String> {
    let bad = || CoreError::InvalidManifest(format!("bad library name '{name}'"));

    let (coords, ext) = name.split_once('@').unwrap_or((name, "jar"));
    let mut parts = coords.split(':');
    let group = parts.next().filter(|s| !s.is_empty()).ok_or_else(bad)?;
    let artifact = parts.next().filter(|s| !s.is_empty()).ok_or_else(bad)?;
    let version = parts.next().filter(|s| !s.is_empty()).ok_or_else(bad)?;
    let classifier = classifier.or(parts.next());

    let file = match classifier {
        Some(c) => format!("{artifact}-{version}-{c}.{ext}"),
        None => format!("{artifact}-{version}.{ext}"),
    };
    Ok(format!("{}/{artifact}/{version}/{file}", group.replace('.', "/")))
}

fn join_url(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), path)
}

/// Пути приходят из сети, поэтому не даём манифесту выйти за пределы папки (`../../`).
pub(crate) fn checked_relative_path(path: String) -> Result<String> {
    let unsafe_path = path.is_empty()
        || path.starts_with(['/', '\\'])
        || path.contains(':')
        || path.split(['/', '\\']).any(|part| part == "..");
    if unsafe_path {
        return Err(CoreError::InvalidManifest(format!("unsafe path in manifest: '{path}'")));
    }
    Ok(path)
}

pub(crate) fn checked_file_name(name: String) -> Result<String> {
    // `:` опасен на Windows: `join("C:")` заменил бы весь путь.
    if name.trim().is_empty() || name == "." || name == ".." || name.contains(['/', '\\', ':']) {
        return Err(CoreError::InvalidManifest(format!("unsafe file name in manifest: '{name}'")));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mojang::raw::ArgumentValue;

    const LEGACY: &str = include_str!("../../tests/fixtures/legacy_1_7_10.json");
    const MODERN: &str = include_str!("../../tests/fixtures/modern.json");

    fn windows() -> Platform {
        Platform::new("windows", "x86_64", Some("10.0.19045".into()))
    }

    fn resolve(json: &str, platform: &Platform) -> ResolvedVersion {
        ResolvedVersion::from_raw(serde_json::from_str(json).unwrap(), platform).unwrap()
    }

    fn names(libs: &[ResolvedLibrary], native: bool) -> Vec<&str> {
        libs.iter()
            .filter(|l| matches!(l.kind, LibraryKind::Native { .. }) == native)
            .map(|l| l.name.as_str())
            .collect()
    }

    #[test]
    fn legacy_libraries_are_split_into_classpath_and_natives() {
        let v = resolve(LEGACY, &windows());
        assert_eq!(names(&v.libraries, false), ["com.mojang:authlib:1.5.21", "org.lwjgl.lwjgl:lwjgl:2.9.1"]);
        assert_eq!(names(&v.libraries, true), ["org.lwjgl.lwjgl:lwjgl-platform:2.9.1", "net.java.jinput:jinput-platform:2.0.5"]);

        let native = v.libraries.iter().find(|l| l.name.contains("lwjgl-platform")).unwrap();
        assert!(native.path.ends_with("lwjgl-platform-2.9.1-natives-windows.jar"));
        assert_eq!(native.kind, LibraryKind::Native { exclude: vec!["META-INF/".into()] });
        assert!(native.file.is_some());
    }

    #[test]
    fn legacy_platform_filter_applies() {
        let on_mac = resolve(LEGACY, &Platform::new("osx", "x86_64", None));
        assert!(names(&on_mac.libraries, false).contains(&"some.mac:only:1.0"));
        let on_win = resolve(LEGACY, &windows());
        assert!(!names(&on_win.libraries, false).contains(&"some.mac:only:1.0"));
    }

    #[test]
    fn legacy_arguments_are_normalized() {
        let v = resolve(LEGACY, &windows());
        assert!(v.arguments.jvm.is_empty());
        assert_eq!(v.arguments.game.len(), 18);
        assert!(matches!(&v.arguments.game[0], Argument::Plain(s) if s == "--username"));
        // у старой версии нет javaVersion и logging — это не ошибка
        assert!(v.java.is_none() && v.logging.is_none());
        assert_eq!(v.java_requirement().major_version, 8);
        assert_eq!(v.asset_index_name(), "1.7.10");
        v.validate().unwrap();
    }

    #[test]
    fn modern_manifest_resolves() {
        let v = resolve(MODERN, &windows());
        assert_eq!(v.java_requirement().major_version, 21);
        assert_eq!(v.logging.as_ref().unwrap().id, "client-1.12.xml");
        assert!(v.client.is_some());
        // lwjgl-natives для Windows в classpath, для Linux — нет
        let all = names(&v.libraries, false);
        assert!(all.contains(&"org.lwjgl:lwjgl:3.3.3:natives-windows"));
        assert!(!all.contains(&"org.lwjgl:lwjgl:3.3.3:natives-linux"));
        assert!(!v.arguments.jvm.is_empty());
    }

    #[test]
    fn inherits_from_merges_child_over_parent() {
        let parent = resolve(MODERN, &windows());
        let child_json = r#"{
            "id": "fabric-loader-0.16.9-1.21.4",
            "inheritsFrom": "1.21.4",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments": {"game": [], "jvm": ["-DFabricMcEmu= net.minecraft.client.main.Main "]},
            "libraries": [
                {"name": "net.fabricmc:fabric-loader:0.16.9", "url": "https://maven.fabricmc.net/"},
                {"name": "com.mojang:brigadier:9.9.9"}
            ]
        }"#;
        let child = resolve(child_json, &windows());
        let merged = child.inherit(parent.clone());

        assert_eq!(merged.id, "fabric-loader-0.16.9-1.21.4");
        assert_eq!(merged.jar_id(), "1.21.4");
        assert_eq!(merged.main_class, "net.fabricmc.loader.impl.launch.knot.KnotClient");
        assert_eq!(merged.client, parent.client);
        assert_eq!(merged.java_requirement().major_version, 21);

        // loader идёт первым, его версия brigadier вытесняет родительскую
        assert_eq!(merged.libraries[0].name, "net.fabricmc:fabric-loader:0.16.9");
        assert_eq!(
            merged.libraries[0].file.as_ref().unwrap().url,
            "https://maven.fabricmc.net/net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar"
        );
        let brigadier: Vec<_> = merged.libraries.iter().filter(|l| l.name.contains("brigadier")).collect();
        assert_eq!(brigadier.len(), 1);
        assert_eq!(brigadier[0].name, "com.mojang:brigadier:9.9.9");

        // аргументы: сначала родитель, потом потомок
        assert_eq!(merged.arguments.jvm.len(), parent.arguments.jvm.len() + 1);
        assert!(matches!(merged.arguments.jvm.last(), Some(Argument::Plain(s)) if s.starts_with("-DFabricMcEmu")));
        merged.validate().unwrap();
    }

    #[test]
    fn old_forge_replaces_game_arguments_and_borrows_checksums() {
        let forge = r#"{
            "id": "1.7.10-forge-x", "inheritsFrom": "1.7.10", "mainClass": "net.minecraft.launchwrapper.Launch",
            "minecraftArguments": "--username ${auth_player_name} --tweakClass FMLTweaker",
            "libraries": [{"name": "org.lwjgl.lwjgl:lwjgl:2.9.1"}, {"name": "net.minecraft:launchwrapper:1.12", "sha1": "ab"}]
        }"#;
        let parent = resolve(LEGACY, &windows());
        let expected = parent.libraries.iter().find(|l| l.name == "org.lwjgl.lwjgl:lwjgl:2.9.1").unwrap().file.clone();
        let merged = resolve(forge, &windows()).inherit(parent);
        assert_eq!(merged.arguments.game.len(), 4, "the parent's arguments must not be repeated");
        assert_eq!(merged.libraries[0].file, expected);
        assert_eq!(merged.libraries[1].file.as_ref().unwrap().sha1.as_deref(), Some("ab"));
    }

    #[test]
    fn child_without_main_class_fails_validation_until_merged() {
        let child = resolve(r#"{"id":"patch","inheritsFrom":"1.21.4"}"#, &windows());
        assert!(child.validate().is_err());
        let merged = child.inherit(resolve(MODERN, &windows()));
        merged.validate().unwrap();
    }

    #[test]
    fn maven_coordinates_to_path() {
        assert_eq!(
            maven_path("net.fabricmc:fabric-loader:0.16.9", None).unwrap(),
            "net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar"
        );
        assert_eq!(
            maven_path("org.lwjgl:lwjgl:3.3.3:natives-windows", None).unwrap(),
            "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar"
        );
        assert_eq!(
            maven_path("a.b:c:1.0@zip", Some("x")).unwrap(),
            "a/b/c/1.0/c-1.0-x.zip"
        );
        assert!(maven_path("broken", None).is_err());
    }

    #[test]
    fn unsafe_manifest_paths_are_rejected() {
        let json = r#"{"id":"x","mainClass":"M","libraries":[
            {"name":"a:b:1","downloads":{"artifact":{"path":"../../evil.jar","url":"https://x","sha1":"aa","size":1}}}]}"#;
        let err = ResolvedVersion::from_raw(serde_json::from_str(json).unwrap(), &windows());
        assert!(matches!(err, Err(CoreError::InvalidManifest(_))));
    }

    #[test]
    fn argument_value_shapes() {
        let v = resolve(MODERN, &windows());
        let has_list = v.arguments.game.iter().any(|a| matches!(a, Argument::Conditional { value: ArgumentValue::Multiple(_), .. }));
        let has_single = v.arguments.game.iter().any(|a| matches!(a, Argument::Conditional { value: ArgumentValue::Single(_), .. }));
        assert!(has_list && has_single);
    }
}
