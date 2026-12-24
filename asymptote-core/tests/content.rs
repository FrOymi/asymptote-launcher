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
    assert_eq!(done.missing, ["Пропавший"]);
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
