//! Моды, ресурспаки и шейдеры: файлы в папке и установка с поддельного Modrinth.

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use asymptote_core::content::{add, existing_file, list, set_enabled};
use asymptote_core::{noop_progress, CancellationToken, ContentKind, ContentPlace, Core, CoreError, LauncherPaths, LoaderKind};
use common::{sha1_hex, TestServer};
use serde_json::{json, Value};

fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in files {
        writer.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        writer.write_all(body.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn fabric_mod(name: &str) -> Vec<u8> {
    zip(&[("fabric.mod.json", &json!({ "name": name, "version": "1.0" }).to_string())])
}

fn place(root: &Path, loader: Option<LoaderKind>) -> ContentPlace {
    ContentPlace { game_dir: root.join("game"), game_version: "1.21.1".into(), loader }
}

fn save(dir: &Path, name: &str, body: &[u8]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), body).unwrap();
    dir.join(name)
}

fn no_trash(path: &Path) -> std::io::Result<()> {
    panic!("nothing should be thrown away: {}", path.display())
}

#[test]
fn dropped_files_go_to_their_folders_and_old_ones_to_the_trash() {
    let root = tempfile::tempdir().unwrap();
    let (place, desk) = (place(root.path(), Some(LoaderKind::Fabric)), root.path().join("desk"));
    let jar = save(&desk, "a.jar", &fabric_mod("Мод"));
    let pack = save(&desk, "pack.zip", &zip(&[("pack.mcmeta", "{}")]));
    let shader = save(&desk, "shader.zip", &zip(&[("pack.mcmeta", "{}"), ("shaders/a.fsh", "")]));
    assert_eq!(add(&place, &jar, &no_trash).unwrap(), ContentKind::Mods);
    assert_eq!(add(&place, &pack, &no_trash).unwrap(), ContentKind::ResourcePacks);
    assert_eq!(add(&place, &shader, &no_trash).unwrap(), ContentKind::Shaders);
    assert!(place.game_dir.join("resourcepacks/pack.zip").is_file() && place.game_dir.join("shaderpacks/shader.zip").is_file());

    // Тот же файл из самой папки не трогаем, а новый с тем же именем заменяет прежний через корзину.
    add(&place, &place.game_dir.join("mods/a.jar"), &no_trash).unwrap();
    save(&desk, "a.jar", &fabric_mod("Новый"));
    let thrown = Mutex::new(Vec::new());
    add(&place, &jar, &|path| { thrown.lock().unwrap().push(path.to_path_buf()); std::fs::remove_file(path) }).unwrap();
    assert_eq!(*thrown.lock().unwrap(), [place.game_dir.join("mods").join("a.jar")]);
    assert_eq!(list(&place, ContentKind::Mods).unwrap()[0].name, "Новый");

    for (name, body) in [("x.jar", b"not a zip".to_vec()), ("x.zip", zip(&[("readme.txt", "")])), ("x.exe", vec![])] {
        assert!(matches!(add(&place, &save(&desk, name, &body), &no_trash), Err(CoreError::UnsupportedContent(_))), "{name}");
    }
    assert!(matches!(add(&self::place(root.path(), None), &jar, &no_trash), Err(CoreError::ModsNeedLoader)));
    assert_eq!(std::fs::read_dir(place.game_dir.join("mods")).unwrap().count(), 1);
}

#[test]
fn list_reads_names_and_notices_mods_for_another_loader() {
    let root = tempfile::tempdir().unwrap();
    let place = place(root.path(), Some(LoaderKind::Fabric));
    assert!(list(&place, ContentKind::Mods).unwrap().is_empty(), "no folder yet");
    let mods = place.dir(ContentKind::Mods);
    let toml = "modLoader=\"javafml\"\nversion=\"0\"\n[[mods]]\nmodId=\"b\"\nversion=\"${file.jarVersion}\"\ndisplayName=\"Bee\"\n";
    save(&mods, "b.jar", &zip(&[("META-INF/mods.toml", toml)]));
    save(&mods, "both.jar", &zip(&[("META-INF/mods.toml", toml), ("fabric.mod.json", "{\"name\":\"Both\",\"version\":\"2\",\"description\":\"a\nb\"}")]));
    save(&mods, "broken.jar", b"?");
    save(&mods, "notes.txt", b"");
    std::fs::create_dir(mods.join("folder")).unwrap();
    let items = list(&place, ContentKind::Mods).unwrap();
    let short: Vec<_> = items.iter().map(|i| (i.name.as_str(), i.version.as_deref(), i.wrong_loader)).collect();
    assert_eq!(short, [("Bee", None, Some(LoaderKind::Forge)), ("Both", Some("2"), None), ("broken", None, None)]);

    set_enabled(&place, "both.jar", false).unwrap();
    let off = list(&place, ContentKind::Mods).unwrap().remove(1);
    assert_eq!((off.name.as_str(), off.file.as_str(), off.enabled), ("Both", "both.jar.disabled", false));
    save(&mods, "both.jar", b"another");
    assert!(set_enabled(&place, "both.jar.disabled", true).is_err(), "another file must survive");
    assert_eq!(std::fs::read(mods.join("both.jar")).unwrap(), b"another");

    for bad in ["../a.jar", "..", "C:\\a.jar", ""] {
        assert!(existing_file(&place, ContentKind::Mods, bad).is_err(), "{bad}");
        assert!(set_enabled(&place, bad, false).is_err(), "{bad}");
    }
    let old = ContentPlace { game_version: "1.5.2".into(), ..place };
    assert!(old.dir(ContentKind::ResourcePacks).ends_with("texturepacks"));
}

struct Site {
    server: TestServer,
    core: Core,
    place: ContentPlace,
    _root: tempfile::TempDir,
}

/// Мод `main` просит точную версию `exact`, та — `api` (который всегда берём новейшим) и `gone`, которого нет.
async fn site() -> Site {
    let pending = common::reserve_server().await;
    let root = tempfile::tempdir().unwrap();
    let version = |project: &str, file: &str, kind: &str, day: u8, deps: Value| {
        let body = fabric_mod(file);
        json!({
            "project_id": project, "version_type": kind, "date_published": format!("2026-01-{day:02}"), "loaders": ["fabric"],
            "game_versions": ["1.21.1"], "dependencies": deps,
            "files": [{ "url": pending.url(&format!("/file/{file}")), "filename": format!("{file}.jar"), "primary": true,
                        "size": body.len(), "hashes": { "sha1": sha1_hex(&body) } }],
        })
    };
    let needs = json!([
        { "project_id": "exact", "version_id": "exact1", "dependency_type": "required" },
        { "project_id": "extra", "version_id": null, "dependency_type": "optional" },
    ]);
    let deeper = json!([
        { "project_id": "P7dR8mSH", "version_id": "api1", "dependency_type": "required" },
        { "project_id": "gone", "version_id": null, "dependency_type": "required" },
        { "project_id": "main", "version_id": null, "dependency_type": "required" },
    ]);
    let none = json!([]);
    let api2 = version("P7dR8mSH", "api2", "release", 2, none.clone());
    let mut routes: std::collections::HashMap<String, Vec<u8>> = ["main2", "exact1", "api2"].map(|f| (format!("/file/{f}"), fabric_mod(f))).into();
    for (path, body) in [
        ("/project/main/version", json!([
            version("main", "main1", "release", 1, none.clone()),
            version("main", "main2", "release", 2, needs),
            version("main", "main3", "beta", 3, none.clone()),
        ])),
        ("/version/exact1", version("exact", "exact1", "release", 1, deeper)),
        ("/project/P7dR8mSH/version", json!([api2])),
        ("/project/gone/version", json!([])),
        ("/project/gone", json!({ "title": "Пропавший" })),
        ("/version_files", json!({ sha1_hex(&fabric_mod("api2")): api2 })),
        ("/search", json!({ "total_hits": 41, "hits": [
            { "project_id": "main", "title": "Main", "description": "d", "author": "a", "icon_url": "javascript:1", "downloads": 7 },
        ] })),
    ] {
        routes.insert(path.to_string(), body.to_string().into_bytes());
    }
    let server = pending.serve(routes);
    let core = Core::new(LauncherPaths::new(root.path())).unwrap().with_modrinth_url(server.url(""));
    Site { core, place: place(root.path(), Some(LoaderKind::Fabric)), server, _root: root }
}

#[tokio::test]
async fn install_brings_everything_the_mod_needs() {
    let Site { core, place, server, _root } = site().await;
    let install = || core.install_content(&place, ContentKind::Mods, "main", &no_trash, noop_progress(), CancellationToken::new());
    let done = install().await.unwrap();
    assert_eq!(done.names, ["main2", "exact1", "api2"]);
    assert!(done.missing.is_empty() && !done.disabled, "the file itself does not ask for the lost mod");
    let files: Vec<_> = list(&place, ContentKind::Mods).unwrap().into_iter().map(|i| i.file).collect();
    assert_eq!(files, ["api2.jar", "exact1.jar", "main2.jar"]);
    assert_eq!(core.installed_projects(&place, ContentKind::Mods).await.unwrap(), ["P7dR8mSH"]);

    // Уже поставленное второй раз не ставится, а чужой файл с тем же именем уходит в корзину, а не пропадает.
    let main = place.dir(ContentKind::Mods).join("main2.jar");
    std::fs::write(&main, b"mine").unwrap();
    let thrown = Mutex::new(0);
    let to_trash = |path: &Path| { *thrown.lock().unwrap() += 1; std::fs::remove_file(path) };
    let again = core.install_content(&place, ContentKind::Mods, "main", &to_trash, noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!((again.names, *thrown.lock().unwrap()), (vec!["main2".to_string(), "exact1".to_string()], 1));

    let hits = server.hit_count();
    let plain = ContentPlace { loader: None, ..place.clone() };
    let refused = core.install_content(&plain, ContentKind::Mods, "main", &no_trash, noop_progress(), CancellationToken::new()).await;
    assert!(matches!(refused, Err(CoreError::ModsNeedLoader)));
    assert_eq!(server.hit_count(), hits);
    for unknown in ["gone", "nowhere"] {
        let result = core.install_content(&place, ContentKind::Mods, unknown, &no_trash, noop_progress(), CancellationToken::new()).await;
        assert!(matches!(result, Err(CoreError::NothingSuitable(_))), "{unknown}");
    }
    assert!(core.install_content(&place, ContentKind::Mods, "../x", &no_trash, noop_progress(), CancellationToken::new()).await.is_err());
}

#[tokio::test]
async fn search_returns_a_page_and_hides_strange_icons() {
    let Site { core, place, .. } = site().await;
    let page = core.search_content(&place, ContentKind::Mods, "ma in&x", 0).await.unwrap();
    assert_eq!((page.total, page.found[0].title.as_str(), page.found[0].icon.as_ref()), (41, "Main", None));
}

/// Мод Forge: id, список нужных и вложенные файлы.
fn forge_mod(id: &str, needs: &[&str], nested: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut toml = format!("modLoader='javafml'\n[[mods]]\nmodId='{id}' # id\ndisplayName='{id}!'\ndescription='''\nтекст [[mods]]\n'''\n");
    toml += &format!("[[dependencies.{id}]]\nmodId='forge'\nmandatory=true\n[[dependencies.{id}]]\nmodId='maybe'\nmandatory=false\n");
    toml += &format!("[[dependencies.{id}]]\nmodId='only-server'\nmandatory=true\nside='SERVER'\n");
    for need in needs {
        toml += &format!("[[dependencies.{id}]]\nmodId = \"{need}\"\nmandatory = true\nside = 'CLIENT'\n");
    }
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("META-INF/mods.toml", options).unwrap();
    writer.write_all(toml.as_bytes()).unwrap();
    for (name, body) in nested {
        writer.start_file(format!("META-INF/jarjar/{name}"), options).unwrap();
        writer.write_all(body).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn missing_of(place: &ContentPlace) -> Vec<(String, Vec<String>)> {
    list(place, ContentKind::Mods).unwrap().into_iter().map(|item| (item.file, item.missing)).collect()
}

#[test]
fn list_shows_what_mods_lack() {
    let root = tempfile::tempdir().unwrap();
    let forge = place(root.path(), Some(LoaderKind::Forge));
    let mods = forge.dir(ContentKind::Mods);
    save(&mods, "a.jar", &forge_mod("a", &["b", "inner", "other"], &[("inner.jar", forge_mod("inner", &[], &[]))]));
    save(&mods, "c.jar", &forge_mod("c", &[], &[("b.jar", forge_mod("b", &[], &[]))]));
    assert_eq!(missing_of(&forge), [("a.jar".to_string(), vec!["other".to_string()]), ("c.jar".into(), vec![])]);
    set_enabled(&forge, "c.jar", false).unwrap();
    assert_eq!(missing_of(&forge)[0].1, ["b", "other"], "a disabled mod helps nobody");

    // Мод для Fabric на Forge чужой, пока нет Connector, который такие моды запускает.
    save(&mods, "f.jar", &fabric_mod("F"));
    let foreign = || list(&forge, ContentKind::Mods).unwrap().into_iter().filter(|item| item.wrong_loader.is_some()).count();
    assert_eq!(foreign(), 1);
    save(&mods, "full.jar", &forge_mod("full", &[], &[("mod.jar", forge_mod("connector", &[], &[]))]));
    assert_eq!(foreign(), 0);

    let fabric = ContentPlace { game_dir: root.path().join("fabric"), loader: Some(LoaderKind::Fabric), ..forge };
    let about = json!({ "id": "m", "depends": { "minecraft": "*", "fabricloader": "*", "java": ">=17", "fabric-events-v0": "*", "fabric": "*", "lib": "*" } });
    save(&fabric.dir(ContentKind::Mods), "m.jar", &zip(&[("fabric.mod.json", &about.to_string())]));
    assert_eq!(missing_of(&fabric)[0].1, ["fabric-api", "lib"]);
}

/// На сайте зависимости не указаны ни у кого: `hidden` просит `lib_one`, та — `lib-two`; `hopeless` просит то, чего на сайте нет.
#[tokio::test]
async fn needs_are_read_from_the_file_when_the_site_is_silent() {
    let pending = common::reserve_server().await;
    let root = tempfile::tempdir().unwrap();
    let mut routes = std::collections::HashMap::new();
    for (page, body) in [
        ("hidden", forge_mod("hidden", &["lib_one"], &[])),
        ("lib-one", forge_mod("lib_one", &["lib-two"], &[])),
        ("lib-two", forge_mod("lib-two", &[], &[])),
        ("hopeless", forge_mod("hopeless", &["nobody", "liar", "lib-two"], &[])),
        ("liar", forge_mod("something-else", &[], &[])),
    ] {
        let version = json!([{
            "project_id": page, "version_type": "release", "loaders": ["forge"], "game_versions": ["1.21.1"],
            "files": [{ "url": pending.url(&format!("/file/{page}")), "filename": format!("{page}.jar"), "size": body.len(), "hashes": { "sha1": sha1_hex(&body) } }],
        }]);
        routes.insert(format!("/project/{page}/version"), version.to_string().into_bytes());
        routes.insert(format!("/file/{page}"), body);
    }
    routes.insert("/version_files".into(), b"{}".to_vec());
    let server = pending.serve(routes);
    let core = Core::new(LauncherPaths::new(root.path())).unwrap().with_modrinth_url(server.url(""));
    let place = place(root.path(), Some(LoaderKind::Forge));
    let mods = place.dir(ContentKind::Mods);
    let install = |id: &'static str| core.install_content(&place, ContentKind::Mods, id, &no_trash, noop_progress(), CancellationToken::new());

    // Нужный мод уже лежит, но выключен: включаем его, а не скачиваем второй.
    save(&mods, "my-lib.jar.disabled", &forge_mod("lib-two", &[], &[]));
    let done = install("hidden").await.unwrap();
    assert_eq!((done.names.as_slice(), done.missing.len(), done.disabled), (["hidden!", "lib_one!", "lib-two!"].map(String::from).as_slice(), 0, false));
    assert!(mods.join("my-lib.jar").is_file() && !mods.join("lib-two.jar").exists());
    assert!(missing_of(&place).iter().all(|(_, missing)| missing.is_empty()));

    let done = install("hopeless").await.unwrap();
    assert_eq!((done.missing, done.disabled), (vec!["liar".to_string(), "nobody".to_string()], true));
    assert!(mods.join("hopeless.jar.disabled").is_file() && !mods.join("liar.jar").exists(), "the game must still start");

    std::fs::remove_file(mods.join("lib-one.jar")).unwrap();
    let done = core.install_needed(&place, "hidden.jar", &no_trash, CancellationToken::new()).await.unwrap();
    assert_eq!(done.names, ["hidden!", "lib_one!"]);

    assert_eq!(core.shader_mod(&place).await.unwrap().unwrap().id, None);
    save(&mods, "iris.jar", &forge_mod("iris", &[], &[]));
    assert_eq!(core.shader_mod(&place).await.unwrap(), None);
}

/// Мод Fabric с версией и условиями на другие моды.
fn strict_mod(id: &str, version: &str, depends: Value, breaks: Value) -> Vec<u8> {
    zip(&[("fabric.mod.json", &json!({ "id": id, "name": id, "version": version, "depends": depends, "breaks": breaks }).to_string())])
}

#[test]
fn list_shows_mods_that_cannot_work_together() {
    let root = tempfile::tempdir().unwrap();
    let place = place(root.path(), Some(LoaderKind::Fabric));
    let mods = place.dir(ContentKind::Mods);
    let conflicts = || -> Vec<(String, Vec<String>)> {
        list(&place, ContentKind::Mods).unwrap().into_iter().filter(|i| !i.conflicts.is_empty()).map(|i| (i.file, i.conflicts)).collect()
    };
    let with = |file: &str, others: &[&str]| (file.to_string(), others.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    save(&mods, "sodium.jar", &strict_mod("sodium", "0.8.13+mc1.21.1", json!({}), json!({ "old": "<2" })));
    save(&mods, "iris.jar", &strict_mod("iris", "1.8", json!({ "sodium": ["0.8.x"] }), json!({ "embeddium": "*" })));
    save(&mods, "old.jar", &strict_mod("old", "2.0", json!({}), json!({})));
    assert_eq!(conflicts(), []);

    save(&mods, "embeddium.jar", &strict_mod("embeddium", "1", json!({}), json!({})));
    assert_eq!(conflicts(), [with("embeddium.jar", &["iris"]), with("iris.jar", &["embeddium"])]);
    // Выключенный мод никому не мешает, но видно, почему он выключен.
    set_enabled(&place, "embeddium.jar", false).unwrap();
    assert_eq!(conflicts(), [with("embeddium.jar.disabled", &["iris"])]);
    std::fs::remove_file(mods.join("embeddium.jar.disabled")).unwrap();

    save(&mods, "reese.jar", &strict_mod("reese", "2", json!({ "sodium": "=0.8.15" }), json!({})));
    save(&mods, "old.jar", &strict_mod("old", "1.9.1", json!({}), json!({})));
    assert_eq!(conflicts(), [with("old.jar", &["sodium"]), with("reese.jar", &["sodium"]), with("sodium.jar", &["old", "reese"])]);
    for file in ["old.jar", "reese.jar"] {
        std::fs::remove_file(mods.join(file)).unwrap();
    }
    save(&mods, "sodium-2.jar", &strict_mod("sodium", "0.8.15", json!({}), json!({})));
    assert_eq!(conflicts(), [with("sodium-2.jar", &["sodium"]), with("sodium.jar", &["sodium"])]);
}

/// Нажали все кнопки «Скачать» сразу. `iris` просит Sodium 1, `reese` — только Sodium 2, `picky` — только Sodium 1, `rival` не терпит `iris`.
#[tokio::test]
async fn many_mods_at_once_leave_a_working_game() {
    let pending = common::reserve_server().await;
    let root = tempfile::tempdir().unwrap();
    let mut routes = std::collections::HashMap::new();
    let mut known = serde_json::Map::new();
    let need = |version: &str| json!([{ "project_id": "sodium", "version_id": version, "dependency_type": "required" }]);
    for (project, version, body, deps) in [
        ("sodium", "sodium1", strict_mod("sodium", "1.0", json!({}), json!({})), json!([])),
        ("sodium", "sodium2", strict_mod("sodium", "2.0", json!({}), json!({})), json!([])),
        ("iris", "iris", strict_mod("iris", "1", json!({ "sodium": ">=1" }), json!({})), need("sodium1")),
        ("reese", "reese", strict_mod("reese", "1", json!({ "sodium": "=2.0" }), json!({})), need("sodium2")),
        ("picky", "picky", strict_mod("picky", "1", json!({ "sodium": "=1.0" }), json!({})), need("sodium1")),
        ("rival", "rival", strict_mod("rival", "1", json!({}), json!({ "iris": "*" })), json!([])),
    ] {
        let sha1 = sha1_hex(&body);
        let about = json!({
            "id": version, "project_id": project, "version_type": "release", "date_published": version, "loaders": ["fabric"], "game_versions": ["1.21.1"],
            "dependencies": deps,
            "files": [{ "url": pending.url(&format!("/file/{version}")), "filename": format!("{version}.jar"), "size": body.len(), "hashes": { "sha1": sha1 } }],
        });
        routes.insert(format!("/project/{project}/version"), json!([about]).to_string().into_bytes());
        routes.insert(format!("/version/{version}"), about.to_string().into_bytes());
        routes.insert(format!("/version_file/{sha1}"), about.to_string().into_bytes());
        routes.insert(format!("/file/{version}"), body);
        known.insert(sha1, about);
    }
    known.retain(|_, about| ["iris", "sodium1"].contains(&about["id"].as_str().unwrap()));
    let mut later = routes.clone();
    later.insert("/version_files".into(), Value::Object(known).to_string().into_bytes());
    routes.insert("/version_files".into(), b"{}".to_vec());
    // Поддельный сайт всегда отвечает одно и то же, поэтому их два: до того как поставили Iris и после.
    let (before, after) = (pending.serve(routes), common::start_server(later).await);
    let core = |server: &common::TestServer| Core::new(LauncherPaths::new(root.path())).unwrap().with_modrinth_url(server.url(""));
    let (before, after) = (std::sync::Arc::new(core(&before)), std::sync::Arc::new(core(&after)));
    let place = place(root.path(), Some(LoaderKind::Fabric));
    let thrown = Mutex::new(Vec::new());
    let to_trash = |path: &Path| {
        thrown.lock().unwrap().push(path.file_name().unwrap().to_string_lossy().into_owned());
        std::fs::remove_file(path)
    };
    let install = |core: &std::sync::Arc<Core>, id: &'static str| {
        let (core, place, to_trash) = (core.clone(), &place, &to_trash);
        async move { core.install_content(place, ContentKind::Mods, id, to_trash, noop_progress(), CancellationToken::new()).await.unwrap() }
    };
    let files = || -> Vec<String> { list(&place, ContentKind::Mods).unwrap().into_iter().map(|i| i.file).collect() };

    let (iris, rival) = tokio::join!(install(&before, "iris"), install(&before, "rival"));
    assert!(!iris.disabled);
    assert_eq!((rival.disabled, rival.conflicts), (true, vec!["iris".to_string()]));
    assert_eq!(files(), ["iris.jar", "rival.jar.disabled", "sodium1.jar"]);

    // Sodium приехал вместе с Iris, пока до его кнопки дошла очередь: второй не нужен.
    assert!(install(&after, "sodium").await.names.is_empty());
    assert_eq!(files(), ["iris.jar", "rival.jar.disabled", "sodium1.jar"]);

    // Новая версия Sodium устраивает всех, поэтому прежняя уходит в корзину.
    let reese = install(&after, "reese").await;
    assert!(!reese.disabled && reese.conflicts.is_empty());
    assert_eq!((files(), thrown.lock().unwrap().clone()), (["iris.jar", "reese.jar", "rival.jar.disabled", "sodium2.jar"].map(String::from).to_vec(), vec!["sodium1.jar".to_string()]));

    // А ради этого мода пришлось бы сломать прежний: выключаем новый.
    let picky = install(&after, "picky").await;
    assert_eq!((picky.disabled, picky.conflicts), (true, vec!["sodium".to_string()]));
    assert_eq!(files(), ["iris.jar", "picky.jar.disabled", "reese.jar", "rival.jar.disabled", "sodium2.jar"]);
    assert_eq!(thrown.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn search_puts_the_exact_name_first_and_explains_what_does_not_fit() {
    let hit = |id: &str, title: &str| json!({ "project_id": id, "slug": id, "title": title });
    let search = |page: Value, anywhere: Value| {
        let version = |game: &str, loader: &str, day: &str| json!({ "project_id": "create", "game_versions": [game], "loaders": [loader], "date_published": day });
        let versions = json!([version("1.20.1", "forge", "2025"), version("1.21.1", "neoforge", "2026"), version("1.18.2", "forge", "2023")]);
        async move {
            let query = |facets: &str, limit: u32| {
                let url = reqwest::Url::parse_with_params("http://x/search", [
                    ("query", "create"), ("index", "relevance"), ("offset", "0"), ("limit", &limit.to_string()), ("facets", facets),
                ]).unwrap();
                format!("/search?{}", url.query().unwrap())
            };
            let server = common::start_server([
                (query(r#"[["project_type:mod"],["versions:1.21.1"],["categories:forge"]]"#, 20), page.to_string().into_bytes()),
                (query(r#"[["project_type:mod"]]"#, 5), anywhere.to_string().into_bytes()),
                ("/project/create/version".to_string(), versions.to_string().into_bytes()),
            ].into()).await;
            let root = tempfile::tempdir().unwrap();
            let core = Core::new(LauncherPaths::new(root.path())).unwrap().with_modrinth_url(server.url(""));
            core.search_content(&place(root.path(), Some(LoaderKind::Forge)), ContentKind::Mods, "create", 0).await.unwrap().found
        }
    };
    let addons = json!({ "total_hits": 2, "hits": [hit("deco", "Create Deco"), hit("big", "Create Big Cannons")] });
    let found = search(addons.clone(), json!({ "total_hits": 9, "hits": [hit("create", "Create")] })).await;
    assert_eq!(found.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["create", "deco", "big"]);
    let elsewhere = found[0].elsewhere.as_ref().unwrap();
    assert_eq!((elsewhere.game_version.as_str(), elsewhere.loaders.as_slice()), ("1.21.1", [LoaderKind::NeoForge].as_slice()));

    let page = json!({ "total_hits": 2, "hits": [hit("deco", "Create Deco"), hit("create", "Create")] });
    let found = search(page, json!({ "total_hits": 9, "hits": [hit("create", "Create")] })).await;
    assert_eq!((found.len(), found[0].id.as_str(), found[0].elsewhere.is_none()), (2, "create", true));

    // Для этой версии игры нет вовсе: называем самую новую из подходящих загрузчику, хотя 1.18.2 обновили позже.
    let version = |game: &str, day: &str| json!({ "project_id": "x", "game_versions": [game], "loaders": ["forge"], "date_published": day });
    let server = common::start_server([
        ("/search?query=create&index=relevance&offset=0&limit=20&facets=%5B%5B%22project_type%3Amod%22%5D%2C%5B%22versions%3A1.21.1%22%5D%2C%5B%22categories%3Aforge%22%5D%5D".to_string(), br#"{"total_hits":0,"hits":[]}"#.to_vec()),
        ("/search".to_string(), json!({ "total_hits": 1, "hits": [hit("x", "Create")] }).to_string().into_bytes()),
        ("/project/x/version".to_string(), json!([version("1.9.4", "2024"), version("1.20.1", "2025"), version("1.18.2", "2026")]).to_string().into_bytes()),
    ].into()).await;
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(LauncherPaths::new(root.path())).unwrap().with_modrinth_url(server.url(""));
    let place = place(root.path(), Some(LoaderKind::Forge));
    let found = core.search_content(&place, ContentKind::Mods, "create", 0).await.unwrap().found;
    assert_eq!(found[0].elsewhere.as_ref().unwrap().game_version, "1.20.1");
}
