//! Готовые сборки с поддельного Modrinth.

mod common;

use std::io::Write;

use asymptote_core::{noop_progress, CancellationToken, Core, CoreError, Instance, LauncherPaths, LoaderKind};
use common::sha1_hex;
use serde_json::{json, Value};

fn archive(index: &Value, files: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let index = index.to_string();
    for (name, body) in [("modrinth.index.json", index.as_str())].iter().chain(files) {
        writer.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        writer.write_all(body.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

struct Site {
    core: Core,
    root: tempfile::TempDir,
    _server: common::TestServer,
}

/// `make` получает адрес файла мода и возвращает список `files` и содержимое архива. Мод `late.jar` на сервере есть, только если `complete`.
async fn site(complete: bool, make: impl Fn(&dyn Fn(&str) -> String) -> (Value, Vec<(&'static str, &'static str)>)) -> Site {
    let pending = common::reserve_server().await;
    let (files, inside) = make(&|name| pending.url(&format!("/file/{name}")));
    let index = json!({ "formatVersion": 1, "game": "minecraft", "versionId": "1", "name": "P", "files": files,
        "dependencies": { "minecraft": "1.21.1", "fabric-loader": "0.16.0" } });
    let pack = archive(&index, &inside);
    let version = |id: &str, kind: &str, day: &str, file: &str| json!({
        "id": id, "project_id": "pack", "version_number": id, "version_type": kind, "date_published": day,
        "game_versions": ["1.21", "1.21.1"], "loaders": ["fabric"],
        "files": [{ "url": pending.url("/file/other"), "filename": "sign.zip", "primary": false, "size": 1, "hashes": { "sha1": "0" } },
                  { "url": pending.url("/file/pack"), "filename": file, "primary": true, "size": pack.len(), "hashes": { "sha1": sha1_hex(&pack) } }],
    });
    let versions = json!([version("old", "release", "2025", "p.mrpack"), version("new", "beta", "2026", "p.mrpack"), version("server", "release", "2027", "p.zip")]);
    let mut routes: std::collections::HashMap<String, Vec<u8>> = [
        ("/project/pack/version", versions.to_string().into_bytes()),
        ("/version/old", versions[0].to_string().into_bytes()),
        ("/file/pack", pack.clone()),
        ("/file/a.jar", b"mod a".to_vec()),
        ("/search", json!({ "total_hits": 2, "hits": [{ "project_id": "x", "title": "Pack Plus" }, { "project_id": "pack", "title": "Pack" }] }).to_string().into_bytes()),
    ].map(|(path, body)| (path.to_string(), body)).into();
    // Что Modrinth знает о файлах сборки: у `aaaaaaaa` сумма верная, у `bbbbbbbb` не та, что у самого файла, `cccccccc` он не знает.
    let known = |name: &str, body: &str| json!({ "id": name, "project_id": "m", "files": [{ "url": pending.url(&format!("/data/m/versions/{name}/{name}.jar")),
        "filename": "x.jar", "size": body.len(), "hashes": { "sha1": sha1_hex(body.as_bytes()) } }] });
    routes.insert("/versions".into(), json!([known("aaaaaaaa", "mod a"), known("bbbbbbbb", "mod b")]).to_string().into_bytes());
    for name in ["aaaaaaaa", "bbbbbbbb", "cccccccc"] {
        routes.insert(format!("/data/m/versions/{name}/{name}.jar"), b"mod a".to_vec());
    }
    if complete {
        routes.insert("/file/late.jar".into(), b"late".to_vec());
    }
    let server = pending.serve(routes);
    let root = tempfile::tempdir().unwrap();
    let core = Core::new(LauncherPaths::new(root.path())).unwrap().with_modrinth_url(server.url(""));
    Site { core, root, _server: server }
}

fn file(path: &str, url: String, body: &str, client: &str) -> Value {
    json!({ "path": path, "hashes": { "sha1": sha1_hex(body.as_bytes()), "sha512": "" }, "env": { "client": client, "server": "required" },
        "downloads": [url], "fileSize": body.len() })
}

impl Site {
    async fn install(&self) -> Result<Instance, CoreError> {
        let build = match self.core.instances().unwrap().pop() {
            Some(build) => build,
            None => self.core.create_pack("old", "Моя").await.unwrap(),
        };
        self.core.install_pack(build, noop_progress(), CancellationToken::new()).await
    }
}

#[tokio::test]
async fn pack_is_found_and_installed() {
    let site = site(true, |url| {
        let files = json!([
            file("mods/a.jar", url("a.jar"), "mod a", "required"),
            file("mods/server.jar", url("nowhere"), "x", "unsupported"),
        ]);
        (files, vec![("overrides/", ""), ("client-overrides/options.txt", "client"), ("overrides/options.txt", "both"), ("overrides/config/a/b.toml", "x"), ("server-overrides/s.txt", "")])
    }).await;
    let found = site.core.search_packs("pack", None, 0).await.unwrap().found;
    assert_eq!(found.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["pack", "x"], "the exact name goes first");
    let versions = site.core.pack_versions("pack").await.unwrap();
    let short: Vec<_> = versions.iter().map(|v| (v.id.as_str(), v.game_version.as_str(), v.loaders.as_slice(), v.stable)).collect();
    let fabric = [LoaderKind::Fabric];
    assert_eq!(short, [("new", "1.21.1", fabric.as_slice(), false), ("old", "1.21.1", fabric.as_slice(), true)], "newest first, only .mrpack");

    let build = site.core.create_pack("old", "Моя").await.unwrap();
    assert!(build.is_pending() && build.loader.is_none());
    let build = site.install().await.unwrap();
    assert!(!build.is_pending());
    let loader = build.loader.clone().unwrap();
    assert_eq!((loader.kind, loader.version.as_str(), build.version_id.as_str()), (LoaderKind::Fabric, "0.16.0", "1.21.1"));
    assert_eq!(site.core.instance(&build.id).unwrap(), build, "saved");
    let dir = site.root.path().join("instances").join(&build.id);
    assert_eq!(std::fs::read_to_string(dir.join("options.txt")).unwrap(), "client");
    assert!(dir.join("mods/a.jar").is_file() && dir.join("config/a/b.toml").is_file());
    assert!(!dir.join("mods/server.jar").exists() && !dir.join("s.txt").exists() && !dir.join("asymptote-pack.mrpack").exists());

    // Готовую сборку второй раз не трогаем: игрок мог поменять настройки.
    std::fs::write(dir.join("options.txt"), "mine").unwrap();
    site.install().await.unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("options.txt")).unwrap(), "mine");
}

#[tokio::test]
async fn wrong_hash_in_the_pack_is_corrected_by_the_site() {
    let link = |url: &dyn Fn(&str) -> String, name: &str| url("").replace("/file/", &format!("/data/m/versions/{name}/{name}.jar"));
    // В сборке сумма другого файла той же длины, как у копии с CurseForge.
    let site_a = site(true, |url| (json!([file("mods/a.jar", link(url, "aaaaaaaa"), "mod A", "required")]), vec![])).await;
    let build = site_a.install().await.unwrap();
    let saved = site_a.root.path().join("instances").join(&build.id).join("mods/a.jar");
    assert_eq!(std::fs::read_to_string(saved).unwrap(), "mod a");

    // Файл не совпал и с суммой сайта или сайт его не знает: проверка по-прежнему не пускает.
    for name in ["bbbbbbbb", "cccccccc"] {
        let site = site(true, |url| (json!([file("mods/b.jar", link(url, name), "mod B", "required")]), vec![])).await;
        assert!(matches!(site.install().await, Err(CoreError::DownloadFailed { .. })), "{name}");
        assert!(site.core.instances().unwrap()[0].is_pending());
    }
}

#[tokio::test]
async fn interrupted_pack_stays_pending() {
    let site = site(false, |url| (json!([file("mods/late.jar", url("late.jar"), "late", "required")]), vec![])).await;
    assert!(site.install().await.is_err());
    let build = site.core.instances().unwrap().pop().unwrap();
    assert!(build.is_pending(), "the next start must continue");
    let dir = site.root.path().join("instances").join(&build.id);
    std::fs::create_dir_all(dir.join("mods")).unwrap();
    std::fs::write(dir.join("mods/late.jar"), "late").unwrap();
    site.core.update_instance(&build.id, "Новое имя", None).unwrap();
    let done = site.core.install_pack(build, noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!((done.name.as_str(), done.is_pending()), ("Новое имя", false), "a rename during the download survives");
}

#[tokio::test]
async fn pack_cannot_write_outside_or_download_from_anywhere() {
    for path in ["../evil.txt", "mods/../../evil.txt", "C:/evil.txt", "/evil.txt", "mods/.. /evil.txt", "asymptote-instance.json", "Asymptote-Instance.json"] {
        let site = site(true, |url| (json!([file(path, url("a.jar"), "mod a", "required")]), vec![])).await;
        assert!(matches!(site.install().await, Err(CoreError::BrokenModpack(_))), "{path}");
    }
    for name in ["overrides/../../evil.txt", "overrides/asymptote-instance.json", "overrides/..\\..\\evil.txt"] {
        let site = site(true, |_| (json!([]), vec![(name, "x")])).await;
        assert!(matches!(site.install().await, Err(CoreError::BrokenModpack(_))), "{name}");
        assert!(!site.root.path().join("evil.txt").exists());
    }
    for url in ["https://example.com/a.jar", "http://cdn.modrinth.com/a.jar", "https://cdn.modrinth.com.example.com/a.jar", "file:///a.jar"] {
        let site = site(true, |_| (json!([file("mods/a.jar", url.to_string(), "mod a", "required")]), vec![])).await;
        assert!(matches!(site.install().await, Err(CoreError::BrokenModpack(_))), "{url}");
    }
}
