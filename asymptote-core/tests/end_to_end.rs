//! Сквозной тест без интернета: локальный HTTP-сервер вместо Mojang, поддельная `java` вместо JVM.
//! Проверяет весь путь: установка файлов → нативки → повторная установка (без запросов) →
//! сборка команды → запуск процесса → перехват его вывода.

mod common;

use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use asymptote_core::install::install_files;
use asymptote_core::launch::{build_command, spawn_game, LaunchInputs};
use asymptote_core::mojang::raw::RawVersion;
use asymptote_core::{
    Account, CancellationToken, Downloader, GameLogLine, InstallStage, LaunchSettings, LauncherPaths, Platform,
    ProgressEvent, ResolvedVersion,
};
use common::{sha1_hex, start_server, walk};

fn zip_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn artifact(path: &str, url: &str, body: &[u8]) -> serde_json::Value {
    serde_json::json!({ "path": path, "url": url, "sha1": sha1_hex(body), "size": body.len() })
}

#[tokio::test]
async fn install_then_launch_with_fake_java() {
    // --- «файлы Mojang» ---
    let client_jar = b"CLIENT-JAR-BYTES".to_vec();
    let lib_jar = b"LIB-JAR-BYTES".to_vec();
    let natives_jar = zip_bytes(&[("lwjgl.dll", b"native-code"), ("META-INF/MANIFEST.MF", b"x")]);
    let log_xml = b"<Configuration/>".to_vec();
    let asset_index = br#"{"objects": {}}"#.to_vec();

    let mut routes = HashMap::new();
    routes.insert("/client.jar".to_string(), client_jar.clone());
    routes.insert("/lib.jar".to_string(), lib_jar.clone());
    routes.insert("/natives.jar".to_string(), natives_jar.clone());
    routes.insert("/log.xml".to_string(), log_xml.clone());
    routes.insert("/index.json".to_string(), asset_index.clone());
    let server = start_server(routes).await;
    let base = format!("http://127.0.0.1:{}", server.port);

    // --- манифест в старом формате (как 1.7.10) со ссылками на наш сервер ---
    let manifest = serde_json::json!({
        "id": "test-1.7.10",
        "type": "release",
        "mainClass": "net.minecraft.client.main.Main",
        "minecraftArguments": "--username ${auth_player_name} --version ${version_name} --gameDir ${game_directory}",
        "assetIndex": { "id": "test", "sha1": sha1_hex(&asset_index), "size": asset_index.len(), "url": format!("{base}/index.json") },
        "downloads": { "client": { "sha1": sha1_hex(&client_jar), "size": client_jar.len(), "url": format!("{base}/client.jar") } },
        "libraries": [
            { "name": "a.b:lib:1.0", "downloads": { "artifact": artifact("a/b/lib/1.0/lib-1.0.jar", &format!("{base}/lib.jar"), &lib_jar) } },
            {
                "name": "a.b:lib-platform:1.0",
                "natives": { "linux": "natives-linux", "windows": "natives-windows", "osx": "natives-osx" },
                "extract": { "exclude": ["META-INF/"] },
                "downloads": { "classifiers": {
                    "natives-linux": artifact("a/b/lib-platform/1.0/lib-platform-1.0-natives-linux.jar", &format!("{base}/natives.jar"), &natives_jar),
                    "natives-windows": artifact("a/b/lib-platform/1.0/lib-platform-1.0-natives-windows.jar", &format!("{base}/natives.jar"), &natives_jar),
                    "natives-osx": artifact("a/b/lib-platform/1.0/lib-platform-1.0-natives-osx.jar", &format!("{base}/natives.jar"), &natives_jar)
                } }
            }
        ],
        "logging": { "client": {
            "argument": "-Dlog4j.configurationFile=${path}",
            "file": { "id": "client.xml", "sha1": sha1_hex(&log_xml), "size": log_xml.len(), "url": format!("{base}/log.xml") }
        } }
    });

    let platform = Platform::current();
    let raw: RawVersion = serde_json::from_value(manifest).unwrap();
    let version = ResolvedVersion::from_raw(raw, &platform).unwrap();

    let root = tempfile::tempdir().unwrap();
    let paths = LauncherPaths::new(root.path());
    let downloader = Downloader::new(reqwest::Client::new());

    // --- установка ---
    let events: Arc<Mutex<Vec<ProgressEvent>>> = Arc::default();
    let sink = Arc::clone(&events);
    let progress: asymptote_core::ProgressCallback = Arc::new(move |e| sink.lock().unwrap().push(e));

    install_files(&paths, &downloader, &version, &progress, &CancellationToken::new()).await.unwrap();

    assert_eq!(std::fs::read(paths.version_jar("test-1.7.10")).unwrap(), client_jar);
    assert_eq!(std::fs::read(paths.library_path("a/b/lib/1.0/lib-1.0.jar")).unwrap(), lib_jar);
    assert_eq!(std::fs::read(paths.log_config("client.xml")).unwrap(), log_xml);
    assert_eq!(std::fs::read(paths.asset_index("test")).unwrap(), asset_index);
    assert_eq!(std::fs::read(paths.natives_dir("test-1.7.10").join("lwjgl.dll")).unwrap(), b"native-code");
    assert!(!paths.natives_dir("test-1.7.10").join("META-INF").exists());

    let stages: Vec<InstallStage> = events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            ProgressEvent::Stage { stage } => Some(*stage),
            _ => None,
        })
        .collect();
    assert_eq!(stages, [InstallStage::CoreFiles, InstallStage::Assets, InstallStage::Natives]);

    let last_download = events
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find_map(|e| match e {
            ProgressEvent::Download { done_files, total_files, .. } => Some((*done_files, *total_files)),
            _ => None,
        })
        .unwrap();
    assert_eq!(last_download.0, last_download.1, "progress must end complete");

    // нет временных файлов
    let leftovers = walk(root.path()).into_iter().filter(|p| p.to_string_lossy().ends_with(".part")).count();
    assert_eq!(leftovers, 0);

    // --- повторная установка не ходит в сеть ---
    let hits_after_first = server.hits.load(Ordering::SeqCst);
    assert!(hits_after_first >= 5);
    install_files(&paths, &downloader, &version, &progress, &CancellationToken::new()).await.unwrap();
    assert_eq!(server.hits.load(Ordering::SeqCst), hits_after_first, "second install must be offline");

    // --- повреждённый файл (другой размер) докачивается заново ---
    std::fs::write(paths.library_path("a/b/lib/1.0/lib-1.0.jar"), b"broken").unwrap();
    install_files(&paths, &downloader, &version, &progress, &CancellationToken::new()).await.unwrap();
    assert_eq!(std::fs::read(paths.library_path("a/b/lib/1.0/lib-1.0.jar")).unwrap(), lib_jar);
    assert_eq!(server.hits.load(Ordering::SeqCst), hits_after_first + 1);

    // --- запуск с поддельной java (только unix: скрипт печатает свои аргументы) ---
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let fake_java = root.path().join("fake-java");
        std::fs::write(&fake_java, "#!/bin/sh\nfor a in \"$@\"; do echo \"ARG:$a\"; done\necho oops >&2\nexit 3\n").unwrap();
        std::fs::set_permissions(&fake_java, std::fs::Permissions::from_mode(0o755)).unwrap();

        let account = Account::offline("Steve");
        let game_dir = paths.instance_dir("default");
        std::fs::create_dir_all(&game_dir).unwrap();
        let settings = LaunchSettings::default();
        let command = build_command(&LaunchInputs {
            paths: &paths,
            platform: &platform,
            version: &version,
            account: &account,
            game_dir: &game_dir,
            java_path: &fake_java,
            settings: &settings,
            asset_layout: asymptote_core::AssetLayout::Objects,
        })
        .unwrap();

        let lines: Arc<Mutex<Vec<GameLogLine>>> = Arc::default();
        let sink = Arc::clone(&lines);
        let mut game = spawn_game(&command, Arc::new(move |l| sink.lock().unwrap().push(l))).unwrap();
        let code = game.wait().await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(200)).await; // дочитать хвост вывода

        assert_eq!(code, Some(3));
        let lines = lines.lock().unwrap();
        let args: Vec<&str> = lines.iter().filter_map(|l| l.line.strip_prefix("ARG:")).collect();
        assert!(args.contains(&"net.minecraft.client.main.Main"));
        assert!(args.contains(&"Steve"));
        assert!(args.iter().any(|a| a.starts_with("-Djava.library.path=")));
        assert!(args.iter().any(|a| a.starts_with("-Dlog4j.configurationFile=") && a.ends_with("client.xml")));
        assert!(lines.iter().any(|l| l.line == "oops" && l.stream == asymptote_core::LogStream::Stderr));
    }
}

#[tokio::test]
async fn integrity_failure_is_reported_and_leaves_nothing_behind() {
    let mut routes = HashMap::new();
    routes.insert("/file.bin".to_string(), b"actual".to_vec());
    let server = start_server(routes).await;

    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("file.bin");
    let task = asymptote_core::DownloadTask {
        url: format!("http://127.0.0.1:{}/file.bin", server.port),
        dest: dest.clone(),
        sha1: Some(sha1_hex(b"something else")),
        size: Some(6),
    };
    let downloader = Downloader::new(reqwest::Client::new()).with_retries(2);
    let err = downloader
        .download_all(vec![task], &asymptote_core::noop_progress(), &CancellationToken::new())
        .await
        .unwrap_err();

    assert_eq!(err.kind(), "download_failed");
    assert!(err.to_string().contains("sha1"));
    assert_eq!(server.hits.load(Ordering::SeqCst), 2, "retried once");
    assert!(!dest.exists());
    assert!(walk(dir.path()).is_empty());
}

#[tokio::test]
async fn http_404_is_an_error_not_a_corrupt_file() {
    let server = start_server(HashMap::new()).await;
    let dir = tempfile::tempdir().unwrap();
    let task = asymptote_core::DownloadTask {
        url: format!("http://127.0.0.1:{}/missing", server.port),
        dest: dir.path().join("x.bin"),
        sha1: None,
        size: None,
    };
    let result = Downloader::new(reqwest::Client::new())
        .with_retries(1)
        .download_all(vec![task], &asymptote_core::noop_progress(), &CancellationToken::new())
        .await;
    assert!(result.is_err());
    assert!(!dir.path().join("x.bin").exists());
}
