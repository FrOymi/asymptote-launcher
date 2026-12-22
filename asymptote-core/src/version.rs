//! Загрузка версии с диска: читает `versions/<id>/<id>.json`, нормализует и сливает с родителями.

use std::path::Path;

use crate::error::{CoreError, IoContext, Result};
use crate::mojang::raw::RawVersion;
use crate::mojang::resolve::ResolvedVersion;
use crate::paths::LauncherPaths;
use crate::platform::Platform;

/// Ограничение глубины цепочки `inheritsFrom`/`jar` (защита от циклов).
const MAX_CHAIN: u32 = 8;

pub fn read_raw(path: &Path) -> Result<RawVersion> {
    let bytes = std::fs::read(path).at(path)?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Версия, готовая к установке и запуску. Работает только с диском (сеть не нужна).
pub fn load_resolved(paths: &LauncherPaths, platform: &Platform, id: &str) -> Result<ResolvedVersion> {
    load_inner(paths, platform, id, 0)
}

fn load_inner(paths: &LauncherPaths, platform: &Platform, id: &str, depth: u32) -> Result<ResolvedVersion> {
    if depth > MAX_CHAIN {
        return Err(CoreError::InvalidManifest(format!("inheritance chain of '{id}' is too deep or cyclic")));
    }
    let json_path = paths.version_json(id);
    if !json_path.exists() {
        return Err(CoreError::VersionNotFound(id.to_string()));
    }

    let mut version = ResolvedVersion::from_raw(read_raw(&json_path)?, platform)?;

    if let Some(parent_id) = version.inherits_from.clone() {
        // Fabric/Quilt/NeoForge: полное слияние с ванильной версией.
        let parent = load_inner(paths, platform, &parent_id, depth + 1)?;
        version = version.inherit(parent);
    } else if let Some(base_id) = version.jar.clone().filter(|jar| jar != &version.id) {
        // Старый Forge: свой полный манифест, но jar и часть метаданных берутся у базовой версии.
        if paths.version_json(&base_id).exists() {
            let base = load_inner(paths, platform, &base_id, depth + 1)?;
            version.fill_missing_from(&base);
        }
    }

    if depth == 0 {
        version.validate()?;
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY: &str = include_str!("../tests/fixtures/legacy_1_7_10.json");
    const MODERN: &str = include_str!("../tests/fixtures/modern.json");

    fn write_version(paths: &LauncherPaths, id: &str, json: &str) {
        let path = paths.version_json(id);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, json).unwrap();
    }

    fn platform() -> Platform {
        Platform::new("linux", "x86_64", None)
    }

    #[test]
    fn missing_version_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        assert!(matches!(load_resolved(&paths, &platform(), "nope"), Err(CoreError::VersionNotFound(_))));
    }

    #[test]
    fn loads_chain_through_inherits_from() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        write_version(&paths, "1.21.4", MODERN);
        write_version(
            &paths,
            "fabric-1.21.4",
            r#"{"id":"fabric-1.21.4","inheritsFrom":"1.21.4","mainClass":"net.fabricmc.Knot","libraries":[]}"#,
        );
        let v = load_resolved(&paths, &platform(), "fabric-1.21.4").unwrap();
        assert_eq!(v.main_class, "net.fabricmc.Knot");
        assert_eq!(v.jar_id(), "1.21.4");
        assert!(v.client.is_some());
    }

    #[test]
    fn old_forge_style_jar_fills_missing_metadata_only() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        write_version(&paths, "1.7.10", LEGACY);
        let forge = r#"{
            "id": "1.7.10-Forge10.13.4.1614-1.7.10", "jar": "1.7.10",
            "mainClass": "net.minecraft.launchwrapper.Launch",
            "minecraftArguments": "--username ${auth_player_name} --tweakClass cpw.mods.fml.common.launcher.FMLTweaker",
            "libraries": [{"name": "net.minecraftforge:forge:1.7.10-10.13.4.1614-1.7.10"}]
        }"#;
        write_version(&paths, "1.7.10-Forge10.13.4.1614-1.7.10", forge);

        let v = load_resolved(&paths, &platform(), "1.7.10-Forge10.13.4.1614-1.7.10").unwrap();
        assert_eq!(v.jar_id(), "1.7.10");
        assert!(v.client.is_some(), "client download comes from the base version");
        assert!(v.asset_index.is_some());
        // библиотеки и аргументы НЕ сливаются: остаются только forge'овские
        assert_eq!(v.libraries.len(), 1);
        assert_eq!(v.arguments.game.len(), 4);
        assert_eq!(v.main_class, "net.minecraft.launchwrapper.Launch");
    }

    #[test]
    fn cyclic_inheritance_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        write_version(&paths, "a", r#"{"id":"a","inheritsFrom":"b","mainClass":"M"}"#);
        write_version(&paths, "b", r#"{"id":"b","inheritsFrom":"a","mainClass":"M"}"#);
        assert!(matches!(load_resolved(&paths, &platform(), "a"), Err(CoreError::InvalidManifest(_))));
    }
}
