//! Загрузчики модов против поддельных сайтов: выбор версии, установка, починка, уборка.

mod common;

use std::collections::HashMap;
use std::io::Write;

use asymptote_core::{
    noop_progress, CancellationToken, Core, CoreError, Instance, Loader, LoaderEndpoints, LoaderKind,
};
use common::{sha1_hex, FakeMojang, TestServer};
use serde_json::json;

const GAME: &str = "modern-ok";
const LOADER_JAR: &[u8] = b"FABRIC-LOADER";
const LOADER_PATH: &str = "net/fabricmc/fabric-loader/0.19.2/fabric-loader-0.19.2.jar";

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in files {
        writer.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        writer.write_all(body).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn new_forge() -> Vec<u8> {
    let step = |outputs: serde_json::Value| {
        json!({ "jar": "a:tool:1", "classpath": [], "args": ["--output", "{PATCHED}"], "outputs": outputs, "sides": ["client"] })
    };
    let profile = json!({
        "json": "/version.json",
        "data": {
            "PATCHED": { "client": "[net.minecraftforge:forge:2.0:client]", "server": "x" },
            "PATCHED_SHA": { "client": format!("'{}'", sha1_hex(b"PATCHED")), "server": "x" },
            "BINPATCH": { "client": "/data/client.lzma", "server": "x" },
        },
        // Файл уже собран, поэтому Java не понадобится; шаг для сервера выполнять нельзя.
        "processors": [step(json!({ "{PATCHED}": "{PATCHED_SHA}" })), { "jar": "a:server:1", "sides": ["server"], "args": ["{NOPE}"] }],
        "libraries": [],
    });
    let version = json!({
        "id": "whatever", "inheritsFrom": GAME, "mainClass": "forge.Main",
        "arguments": { "game": ["--launchTarget", "forgeclient"], "jvm": ["-DignoreList=${version_name}.jar"] },
        "libraries": [{ "name": "net.minecraftforge:forge:2.0:client", "downloads": { "artifact": {
            "path": "net/minecraftforge/forge/2.0/forge-2.0-client.jar", "url": "" } } }],
    });
    zip(&[
        ("install_profile.json", profile.to_string().as_bytes()),
        ("version.json", version.to_string().as_bytes()),
        ("data/client.lzma", b"PATCH"),
        ("maven/net/minecraftforge/forge/2.0/forge-2.0-client.jar", b"PATCHED"),
        ("maven/../../evil.jar", b"EVIL"),
    ])
}

fn old_forge() -> Vec<u8> {
    let profile = json!({
        "install": { "path": "net.minecraftforge:forge:1.0", "filePath": "forge-universal.jar", "minecraft": GAME },
        "versionInfo": {
            "id": "old", "mainClass": "net.minecraft.launchwrapper.Launch", "jar": "somewhere-else",
            "minecraftArguments": "--username ${auth_player_name} --tweakClass FMLTweaker",
            "libraries": [{ "name": "net.minecraftforge:forge:1.0", "url": "http://files.minecraftforge.net/maven/" }],
        },
    });
    zip(&[("install_profile.json", profile.to_string().as_bytes()), ("forge-universal.jar", b"UNIVERSAL")])
}

async fn sites() -> TestServer {
    let pending = common::reserve_server().await;
    let profile = json!({
        "id": "x", "inheritsFrom": GAME, "mainClass": "fabric.Main", "arguments": { "game": [], "jvm": [] },
        "libraries": [{ "name": "net.fabricmc:fabric-loader:0.19.2", "url": pending.url("/maven/") }],
    });
    let forge = |v: &str| format!("/forge/net/minecraftforge/forge/{GAME}-{v}/forge-{GAME}-{v}-installer.jar");
    let routes: HashMap<String, Vec<u8>> = [
        (format!("/fabric/versions/loader/{GAME}"), br#"[{"loader":{"version":"0.20.0-beta.1"}},{"loader":{"version":"0.19.2"}}]"#.to_vec()),
        (format!("/fabric/versions/loader/{GAME}/0.19.2/profile/json"), profile.to_string().into_bytes()),
        (format!("/maven/{LOADER_PATH}"), LOADER_JAR.to_vec()),
        (format!("/maven/{LOADER_PATH}.sha1"), sha1_hex(LOADER_JAR).into_bytes()),
        (
            "/forge/net/minecraftforge/forge/maven-metadata.xml".into(),
            format!("<version>{GAME}-1.0</version><version>{GAME}-2.0</version>").into_bytes(),
        ),
        ("/promos".into(), format!(r#"{{"promos":{{"{GAME}-recommended":"1.0"}}}}"#).into_bytes()),
        (forge("1.0"), old_forge()),
        (forge("2.0"), new_forge()),
    ]
    .into();
    pending.serve(routes)
}

fn core(fake: &FakeMojang, sites: &TestServer, root: &std::path::Path) -> Core {
    fake.core(root).with_loader_endpoints(LoaderEndpoints {
        fabric: sites.url("/fabric"),
        quilt: sites.url("/quilt"),
        forge: sites.url("/forge"),
        forge_promotions: sites.url("/promos"),
        neoforge: sites.url("/neo"),
        neoforge_versions: sites.url("/neo-list"),
    })
}

fn build(core: &Core, kind: LoaderKind, version: &str) -> (Instance, String) {
    let build = core.create_instance("Моды", GAME, Some(Loader { kind, version: version.into() })).unwrap();
    let id = core.prepare_build(&build).unwrap();
    (build, id)
}

#[tokio::test]
async fn choices_list_only_what_exists_and_mark_silent_sites() {
    let (fake, sites, root) = (FakeMojang::start().await, sites().await, tempfile::tempdir().unwrap());
    let choices = core(&fake, &sites, root.path()).loader_choices(GAME).await;
    let short: Vec<_> = choices.iter().map(|c| (c.kind, c.versions.len(), c.recommended.as_deref())).collect();
    // Quilt ответил «не знаю такой версии», а список NeoForge не открылся.
    assert_eq!(
        short,
        [(LoaderKind::Fabric, 2, Some("0.19.2")), (LoaderKind::Forge, 2, Some("1.0")), (LoaderKind::NeoForge, 0, None)]
    );
}

#[tokio::test]
async fn fabric_installs_repairs_and_leaves_with_its_last_build() {
    let (fake, sites, root) = (FakeMojang::start().await, sites().await, tempfile::tempdir().unwrap());
    let core = core(&fake, &sites, root.path());
    let (build, id) = build(&core, LoaderKind::Fabric, "0.19.2");
    assert!(!core.is_installed(&id));

    let version = core.ensure_installed(&id, noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!((version.main_class.as_str(), version.jar_id()), ("fabric.Main", GAME));
    assert!(core.is_installed(&id));
    assert!(core.installed_versions().unwrap().is_empty(), "a loader is not a version of its own");
    assert_eq!(core.game_version(&id), GAME);

    let hits = (fake.server.hit_count(), sites.hit_count());
    core.ensure_installed(&id, noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!((fake.server.hit_count(), sites.hit_count()), hits, "the second start needs no network");

    let jar = core.paths().library_path(LOADER_PATH);
    std::fs::write(&jar, vec![b'X'; LOADER_JAR.len()]).unwrap();
    core.repair_launcher(noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!(std::fs::read(&jar).unwrap(), LOADER_JAR);

    // Игру удалили отдельно: сборка вернёт её сама.
    core.delete_version(GAME).await.unwrap();
    assert!(!core.is_installed(&id));
    core.ensure_installed(&id, noop_progress(), CancellationToken::new()).await.unwrap();

    core.remove_unused_loaders().await.unwrap();
    assert!(core.is_installed(&id));
    std::fs::remove_dir_all(core.paths().instance_dir(&build.id)).unwrap();
    core.remove_unused_loaders().await.unwrap();
    assert!(!core.paths().version_dir(&id).exists());
    assert!(core.paths().version_dir(GAME).exists());
}

#[tokio::test]
async fn new_forge_is_unpacked_and_restored() {
    let (fake, sites, root) = (FakeMojang::start().await, sites().await, tempfile::tempdir().unwrap());
    let home = root.path().join("home");
    let core = core(&fake, &sites, &home);
    let (_, id) = build(&core, LoaderKind::Forge, "2.0");

    let result = core.ensure_installed(&id, noop_progress(), CancellationToken::new()).await;
    // Для этой системы у поддельного Mojang может не быть Java, до шагов дело тогда не доходит.
    if matches!(result, Err(CoreError::JavaNotFound { .. })) {
        return;
    }
    let version = result.unwrap();
    assert_eq!(version.main_class, "forge.Main");
    let patched = core.paths().library_path("net/minecraftforge/forge/2.0/forge-2.0-client.jar");
    assert_eq!(std::fs::read(&patched).unwrap(), b"PATCHED");
    assert!(!core.paths().version_dir(&id).join("installer").exists(), "the installer is removed when done");
    assert!(common::walk(root.path()).iter().all(|p| !p.ends_with("evil.jar")));

    std::fs::remove_file(&patched).unwrap();
    core.ensure_installed(&id, noop_progress(), CancellationToken::new()).await.unwrap();
    assert!(patched.is_file(), "a missing local file is brought back");
}

#[tokio::test]
async fn old_forge_brings_its_own_jar() {
    let (fake, sites, root) = (FakeMojang::start().await, sites().await, tempfile::tempdir().unwrap());
    let core = core(&fake, &sites, root.path());
    let (_, id) = build(&core, LoaderKind::Forge, "1.0");
    match core.install_version(&id, noop_progress(), CancellationToken::new()).await {
        Ok(_) | Err(CoreError::JavaNotFound { .. }) => {}
        Err(err) => panic!("{err}"),
    }
    let version = core.load_version(&id).unwrap();
    assert_eq!(version.jar_id(), GAME);
    assert_eq!(version.arguments.game.len(), 4);
    assert_eq!(std::fs::read(core.paths().library_path("net/minecraftforge/forge/1.0/forge-1.0.jar")).unwrap(), b"UNIVERSAL");
}

#[tokio::test]
async fn unknown_loader_version_is_an_error() {
    let (fake, sites, root) = (FakeMojang::start().await, sites().await, tempfile::tempdir().unwrap());
    let core = core(&fake, &sites, root.path());
    let (_, id) = build(&core, LoaderKind::Fabric, "9.9.9");
    assert!(core.install_version(&id, noop_progress(), CancellationToken::new()).await.is_err());
    assert!(!core.is_installed(&id));
}
