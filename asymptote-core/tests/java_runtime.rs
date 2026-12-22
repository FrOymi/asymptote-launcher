//! Установка рантайма Java: локальный сервер изображает Mojang (индекс + манифест компонента + файлы).

mod common;

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use asymptote_core::runtime::{ensure_runtime_from, installed_runtime, platform_key};
use asymptote_core::{noop_progress, CancellationToken, CoreError, Downloader, InstallStage, LauncherPaths, Platform, ProgressEvent};
use common::{sha1_hex, start_server};

const COMPONENT: &str = "java-runtime-test";

fn file_entry(url: &str, body: &[u8], executable: bool) -> serde_json::Value {
    serde_json::json!({
        "type": "file",
        "executable": executable,
        "downloads": {
            "lzma": { "sha1": "00", "size": 1, "url": "http://unused.invalid/lzma" },
            "raw": { "sha1": sha1_hex(body), "size": body.len(), "url": url }
        }
    })
}

#[tokio::test]
async fn installs_runtime_from_mojang_style_manifests() {
    // «Java», которая печатает версию в stderr, как настоящая
    let java_script = b"#!/bin/sh\necho 'openjdk version \"17.0.9\" 2023-10-17' >&2\n".to_vec();
    let modules = b"MODULES-BLOB".to_vec();

    // сначала поднимаем сервер с файлами, потом строим манифесты со ссылками на него
    let mut files = HashMap::new();
    files.insert("/f/java".to_string(), java_script.clone());
    files.insert("/f/modules".to_string(), modules.clone());
    let files_server = start_server(files).await;

    let java_name = if cfg!(windows) { "bin/java.exe" } else { "bin/java" };
    let component_manifest = serde_json::json!({ "files": {
        "bin": { "type": "directory" },
        "lib": { "type": "directory" },
        java_name: file_entry(&files_server.url("/f/java"), &java_script, true),
        "lib/modules": file_entry(&files_server.url("/f/modules"), &modules, false),
        "lib/modules-link": { "type": "link", "target": "modules" }
    }})
    .to_string()
    .into_bytes();

    let platform = Platform::current();
    let key = platform_key(&platform).expect("tests run on a platform Mojang supports");

    let mut meta = HashMap::new();
    meta.insert("/manifest.json".to_string(), component_manifest.clone());
    let meta_server = start_server(meta).await;
    let index = serde_json::json!({ key: { COMPONENT: [{
        "availability": { "group": 1, "progress": 100 },
        "manifest": { "sha1": sha1_hex(&component_manifest), "size": component_manifest.len(), "url": meta_server.url("/manifest.json") },
        "version": { "name": "17.0.9", "released": "2023-10-17T12:00:00+00:00" }
    }] }})
    .to_string()
    .into_bytes();
    let mut index_routes = HashMap::new();
    index_routes.insert("/all.json".to_string(), index);
    let index_server = start_server(index_routes).await;
    let index_url = index_server.url("/all.json");

    let root = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(root.path());
    let downloader = Downloader::new(reqwest::Client::new());
    let cancel = CancellationToken::new();

    let events: Arc<Mutex<Vec<ProgressEvent>>> = Arc::default();
    let sink = Arc::clone(&events);
    let progress: asymptote_core::ProgressCallback = Arc::new(move |e| sink.lock().unwrap().push(e));

    assert!(installed_runtime(&paths, COMPONENT).is_none());

    // --- первая установка ---
    let java = ensure_runtime_from(&index_url, &paths, &downloader, &platform, COMPONENT, &progress, &cancel)
        .await
        .unwrap();
    assert!(java.starts_with(paths.runtime_dir(COMPONENT)));
    assert_eq!(std::fs::read(&java).unwrap(), java_script);
    assert_eq!(std::fs::read(paths.runtime_dir(COMPONENT).join("lib").join("modules")).unwrap(), modules);
    assert_eq!(installed_runtime(&paths, COMPONENT), Some(java.clone()));
    assert!(events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, ProgressEvent::Stage { stage: InstallStage::JavaRuntime })));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&java).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "java must be executable");
        let link = paths.runtime_dir(COMPONENT).join("lib").join("modules-link");
        assert_eq!(std::fs::read_link(link).unwrap(), std::path::Path::new("modules"));

        // и это действительно запускаемая «Java»
        let probed = asymptote_core::java::probe(&java).await.unwrap();
        assert_eq!(probed.major, 17);
    }

    // --- повторная установка не ходит в сеть ---
    let hits = |s: &common::TestServer| s.hits.load(Ordering::SeqCst);
    let before = (hits(&index_server), hits(&meta_server), hits(&files_server));
    ensure_runtime_from(&index_url, &paths, &downloader, &platform, COMPONENT, &noop_progress(), &cancel)
        .await
        .unwrap();
    assert_eq!(before, (hits(&index_server), hits(&meta_server), hits(&files_server)));

    // --- без маркера (установка была прервана) докачивается только недостающее ---
    std::fs::remove_file(paths.runtime_dir(COMPONENT).join(".asymptote-installed")).unwrap();
    std::fs::remove_file(paths.runtime_dir(COMPONENT).join("lib").join("modules")).unwrap();
    ensure_runtime_from(&index_url, &paths, &downloader, &platform, COMPONENT, &noop_progress(), &cancel)
        .await
        .unwrap();
    assert_eq!(hits(&files_server), before.2 + 1, "only the missing file is downloaded again");
    assert!(installed_runtime(&paths, COMPONENT).is_some());
}

#[tokio::test]
async fn unknown_component_is_reported_as_unavailable() {
    let platform = Platform::current();
    let key = platform_key(&platform).unwrap();
    let index = serde_json::json!({ key: { "jre-legacy": [] } }).to_string().into_bytes();
    let mut routes = HashMap::new();
    routes.insert("/all.json".to_string(), index);
    let server = start_server(routes).await;

    let root = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(root.path());
    let downloader = Downloader::new(reqwest::Client::new());

    for component in ["no-such-component", "jre-legacy"] {
        let err = ensure_runtime_from(&server.url("/all.json"), &paths, &downloader, &platform, component, &noop_progress(), &CancellationToken::new())
            .await
            .unwrap_err();
        assert!(matches!(err, CoreError::JavaRuntimeUnavailable { .. }), "{component}: {err}");
        assert_eq!(err.kind(), "java_runtime_unavailable");
    }
}

#[tokio::test]
async fn unsupported_platform_fails_before_any_network_call() {
    let root = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(root.path());
    let downloader = Downloader::new(reqwest::Client::new());
    let platform = Platform::new("linux", "arm64", None);

    let err = ensure_runtime_from("http://127.0.0.1:1/never", &paths, &downloader, &platform, "java-runtime-delta", &noop_progress(), &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::JavaRuntimeUnavailable { .. }));
}

#[tokio::test]
async fn tampered_component_manifest_is_rejected() {
    let platform = Platform::current();
    let key = platform_key(&platform).unwrap();

    let manifest = br#"{"files": {}}"#.to_vec();
    let mut meta = HashMap::new();
    meta.insert("/manifest.json".to_string(), manifest.clone());
    let meta_server = start_server(meta).await;

    // в индексе записан другой sha1
    let index = serde_json::json!({ key: { COMPONENT: [{
        "manifest": { "sha1": sha1_hex(b"something else"), "size": manifest.len(), "url": meta_server.url("/manifest.json") },
        "version": { "name": "1" }
    }] }})
    .to_string()
    .into_bytes();
    let mut routes = HashMap::new();
    routes.insert("/all.json".to_string(), index);
    let server = start_server(routes).await;

    let root = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(root.path());
    let err = ensure_runtime_from(&server.url("/all.json"), &paths, &Downloader::new(reqwest::Client::new()), &platform, COMPONENT, &noop_progress(), &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::Integrity(_)), "{err}");
    assert!(installed_runtime(&paths, COMPONENT).is_none());
}
