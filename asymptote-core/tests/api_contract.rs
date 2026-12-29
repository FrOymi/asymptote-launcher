//! Контракт ядра с приложением: (1) тип можно держать в состоянии Tauri и вызывать из async-команд,
//! (2) формат JSON, который видит фронтенд. Если тест здесь упал, значит, сломана совместимость
//! с TypeScript-типами из `docs/frontend-types.ts`: поправьте их вместе.

use std::sync::Arc;

use asymptote_core::mojang::raw::RawVersion;
use asymptote_core::{
    noop_progress, Account, AuthFailure, CancellationToken, Core, CoreError, GameEvent, GameManager, InstallStage, Instance,
    LaunchSettings, LauncherPaths, Loader, LoaderChoice, LoaderKind, LogStream, ProgressEvent, Resolution, ResolvedVersion, RunningGameInfo, VersionManifest,
};
use serde_json::json;

fn to_json<T: serde::Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).unwrap()
}

// ---- пригодность для Tauri ----

fn assert_send<T: Send>(_: &T) {}
fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn shared_types_can_live_in_tauri_state() {
    assert_send_sync::<Core>();
    assert_send_sync::<GameManager>();
    assert_send_sync::<CoreError>();
    assert_send_sync::<LaunchSettings>();
}

/// Tauri-команды `async` требуют `Send` от всего будущего. Если в ядре где-то держать блокировку
/// через `.await`, этот тест перестанет компилироваться — и мы заметим это сразу, а не в приложении.
#[tokio::test]
async fn public_async_api_returns_send_futures() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::new(LauncherPaths::new(dir.path())).unwrap();
    let manager = GameManager::new();
    let version = ResolvedVersion::from_raw(
        serde_json::from_str::<RawVersion>(include_str!("fixtures/modern.json")).unwrap(),
        core.platform(),
    )
    .unwrap();
    let account = Account::offline("Steve");
    let settings = LaunchSettings::default();

    let (progress, cancel) = (noop_progress(), CancellationToken::new());
    assert_send(&core.fetch_version_list());
    assert_send(&core.install_version("x", Arc::clone(&progress), cancel.clone()));
    assert_send(&core.repair_version("x", Arc::clone(&progress), cancel.clone()));
    assert_send(&core.ensure_installed("x", Arc::clone(&progress), cancel.clone()));
    assert_send(&core.loader_choices("x"));
    assert_send(&core.remove_unused_loaders());
    assert_send(&core.ensure_java(&version, &progress, &cancel));
    assert_send(&core.prepare_launch(&version, &account, dir.path(), &settings));
    assert_send(&core.launch(&version, &account, dir.path(), &settings, Arc::new(|_| {})));
    assert_send(&manager.start(&core, &version, &account, dir.path(), &settings, Arc::new(|_| {})));
}

// ---- формат JSON ----

#[test]
fn progress_events_json() {
    assert_eq!(
        to_json(&ProgressEvent::Stage { stage: InstallStage::CoreFiles }),
        json!({ "event": "stage", "stage": "coreFiles" })
    );
    assert_eq!(
        to_json(&ProgressEvent::Stage { stage: InstallStage::JavaRuntime }),
        json!({ "event": "stage", "stage": "javaRuntime" })
    );
    assert_eq!(
        to_json(&ProgressEvent::Download { done_files: 1, total_files: 2, done_bytes: 3, total_bytes: 4 }),
        json!({ "event": "download", "doneFiles": 1, "totalFiles": 2, "doneBytes": 3, "totalBytes": 4 })
    );
}

#[test]
fn game_events_json() {
    assert_eq!(
        to_json(&GameEvent::Started { game_id: 1, pid: Some(42), version: "1.7.10".into() }),
        json!({ "event": "started", "gameId": 1, "pid": 42, "version": "1.7.10" })
    );
    assert_eq!(
        to_json(&GameEvent::WindowShown { game_id: 1 }),
        json!({ "event": "windowShown", "gameId": 1 })
    );
    assert_eq!(
        to_json(&GameEvent::Log { game_id: 1, stream: LogStream::Stderr, line: "boom".into() }),
        json!({ "event": "log", "gameId": 1, "stream": "stderr", "line": "boom" })
    );
    assert_eq!(
        to_json(&GameEvent::Exited { game_id: 1, exit_code: Some(3), killed: false }),
        json!({ "event": "exited", "gameId": 1, "exitCode": 3, "killed": false })
    );
    assert_eq!(
        to_json(&GameEvent::Exited { game_id: 2, exit_code: None, killed: true }),
        json!({ "event": "exited", "gameId": 2, "exitCode": null, "killed": true })
    );
    assert_eq!(
        to_json(&RunningGameInfo { game_id: 1, version: "x".into(), pid: None }),
        json!({ "gameId": 1, "version": "x", "pid": null })
    );
}

#[test]
fn content_json() {
    use asymptote_core::{ContentItem, ContentKind, Elsewhere, FoundProject, InstalledContent, SearchPage, ShaderMod};
    assert_eq!(to_json(&[ContentKind::Mods, ContentKind::ResourcePacks, ContentKind::Shaders]), json!(["mods", "resourcepacks", "shaders"]));
    let item = ContentItem {
        file: "a.jar".into(), name: "A".into(), version: None, size: 1, enabled: true, wrong_loader: Some(LoaderKind::Forge),
        missing: vec!["b".into()],
        conflicts: vec!["C".into()],
    };
    assert_eq!(to_json(&item), json!({ "file": "a.jar", "name": "A", "version": null, "size": 1, "enabled": true, "wrongLoader": "forge", "missing": ["b"], "conflicts": ["C"] }));
    let found = FoundProject { id: "x".into(), title: "T".into(), description: "D".into(), author: "me".into(), icon: None, downloads: 5,
        elsewhere: Some(Elsewhere { game_version: "1.21.1".into(), loaders: vec![LoaderKind::NeoForge] }) };
    assert_eq!(
        to_json(&SearchPage { found: vec![found], total: 1 }),
        json!({ "found": [{ "id": "x", "title": "T", "description": "D", "author": "me", "icon": null, "downloads": 5,
            "elsewhere": { "gameVersion": "1.21.1", "loaders": ["neoforge"] } }], "total": 1 })
    );
    assert_eq!(to_json(&InstalledContent { names: vec!["A".into()], missing: vec![], conflicts: vec!["B".into()], disabled: true }), json!({ "names": ["A"], "missing": [], "conflicts": ["B"], "disabled": true }));
    assert_eq!(to_json(&ShaderMod { id: None, name: "Iris".into() }), json!({ "id": null, "name": "Iris" }));
}

#[test]
fn build_and_loader_json() {
    let build: Instance = serde_json::from_value(json!({ "id": "a", "name": "A", "versionId": "1.21.1" })).unwrap();
    assert_eq!((&build.loader, &build.pack), (&None, &None), "old descriptions have neither");
    let pack = asymptote_core::Modpack { project: "p".into(), version: "v".into(), ready: false };
    assert_eq!(to_json(&pack), json!({ "project": "p", "version": "v", "ready": false }));
    let version = asymptote_core::PackVersion { id: "v".into(), name: "1.0".into(), game_version: "1.21.1".into(), loaders: vec![LoaderKind::Forge], stable: true };
    assert_eq!(to_json(&version), json!({ "id": "v", "name": "1.0", "gameVersion": "1.21.1", "loaders": ["forge"], "stable": true }));
    let loader = Loader { kind: LoaderKind::NeoForge, version: "21.1.77".into() };
    let value = to_json(&Instance { loader: Some(loader), ..build });
    assert_eq!(value["loader"], json!({ "kind": "neoforge", "version": "21.1.77" }));
    assert_eq!(
        to_json(&LoaderChoice { kind: LoaderKind::Fabric, versions: vec!["0.19.2".into()], recommended: Some("0.19.2".into()) }),
        json!({ "kind": "fabric", "versions": ["0.19.2"], "recommended": "0.19.2" })
    );
}

#[test]
fn errors_json_has_stable_kind_and_message() {
    assert_eq!(to_json(&CoreError::Cancelled), json!({ "kind": "cancelled", "message": "operation cancelled" }));
    let java = to_json(&CoreError::JavaNotFound { required_major: 8 });
    assert_eq!(java["kind"], "java_not_found");
    assert!(java["message"].as_str().unwrap().contains('8'));

    let io = CoreError::IoAt { path: "/x/y.jar".into(), source: std::io::Error::from(std::io::ErrorKind::NotFound) };
    let io = to_json(&io);
    assert_eq!(io["kind"], "io");
    assert!(io["message"].as_str().unwrap().contains("y.jar"), "the message names the file: {io}");
}

#[test]
fn launch_settings_json_roundtrip_with_defaults() {
    // фронтенд может прислать только то, что изменил пользователь
    let settings: LaunchSettings = serde_json::from_value(json!({
        "maxMemoryMb": 4096,
        "extraJvmArgs": ["-Dfoo=bar"],
        "resolution": { "width": 1280, "height": 720 }
    }))
    .unwrap();
    assert_eq!(settings.max_memory_mb, Some(4096));
    assert_eq!(settings.resolution, Some(Resolution { width: 1280, height: 720 }));
    assert_eq!(settings.java_path, None);
    assert_eq!(settings.launcher_name, "AsymptoteLauncher");

    let value = to_json(&LaunchSettings::default());
    for key in ["javaPath", "minMemoryMb", "maxMemoryMb", "extraJvmArgs", "extraGameArgs", "resolution", "launcherName", "launcherVersion"] {
        assert!(value.get(key).is_some(), "missing key {key}: {value}");
    }
}

#[test]
fn version_manifest_json() {
    let manifest: VersionManifest = serde_json::from_value(json!({
        "latest": { "release": "1.21.4", "snapshot": "25w01a" },
        "versions": [
            { "id": "1.21.4", "type": "release", "url": "https://x/1.json", "sha1": "ab", "releaseTime": "2024-12-03T10:12:57+00:00" },
            { "id": "b1.7.3", "type": "old_beta", "url": "https://x/2.json" }
        ]
    }))
    .unwrap();
    let value = to_json(&manifest);
    assert_eq!(value["latest"]["release"], "1.21.4");
    assert_eq!(value["versions"][0], json!({
        "id": "1.21.4", "type": "release", "url": "https://x/1.json", "sha1": "ab", "releaseTime": "2024-12-03T10:12:57+00:00"
    }));
    assert_eq!(value["versions"][1]["type"], "old_beta");
}

/// `docs/frontend-types.ts` написан вручную; этот тест не даёт ему тихо разойтись с кодом.
#[test]
fn frontend_types_cover_every_stage_event_and_error_kind() {
    let ts = include_str!("../docs/frontend-types.ts");

    for stage in [
        InstallStage::ResolvingVersion,
        InstallStage::CoreFiles,
        InstallStage::Assets,
        InstallStage::Natives,
        InstallStage::JavaRuntime,
        InstallStage::ModLoader,
        InstallStage::Modpack,
        InstallStage::Done,
    ] {
        let name = to_json(&stage);
        assert!(ts.contains(&format!("\"{}\"", name.as_str().unwrap())), "frontend-types.ts lacks stage {name}");
    }

    for tag in ["stage", "download", "started", "windowShown", "log", "exited"] {
        assert!(ts.contains(&format!("event: \"{tag}\"")), "frontend-types.ts lacks event {tag}");
    }

    let errors = [
        CoreError::Io(std::io::Error::from(std::io::ErrorKind::NotFound)),
        CoreError::IoAt { path: "x".into(), source: std::io::Error::from(std::io::ErrorKind::NotFound) },
        CoreError::NoDataDir,
        CoreError::BrokenModpack("x".into()),
        CoreError::VersionNotFound("x".into()),
        CoreError::InvalidManifest("x".into()),
        CoreError::Unsupported("x".into()),
        CoreError::DownloadFailed { name: "x".into(), reason: "y".into() },
        CoreError::Integrity("x".into()),
        CoreError::JavaNotFound { required_major: 8 },
        CoreError::JavaRuntimeUnavailable { component: "c".into(), platform: "p".into() },
        CoreError::InvalidName("x".into()),
        CoreError::InstanceNotFound("x".into()),
        CoreError::LoaderFailed { step: "x".into(), reason: "y".into() },
        CoreError::UnsupportedContent("x".into()),
        CoreError::ModsNeedLoader,
        CoreError::NothingSuitable("x".into()),
        CoreError::Auth(AuthFailure::NotConfigured),
        CoreError::Auth(AuthFailure::AppNotApproved),
        CoreError::Auth(AuthFailure::AppMisconfigured("x".into())),
        CoreError::Auth(AuthFailure::Declined),
        CoreError::Auth(AuthFailure::CodeExpired),
        CoreError::Auth(AuthFailure::SessionExpired),
        CoreError::Auth(AuthFailure::NoXboxProfile),
        CoreError::Auth(AuthFailure::RegionBlocked),
        CoreError::Auth(AuthFailure::ChildAccount),
        CoreError::Auth(AuthFailure::AgeVerification),
        CoreError::Auth(AuthFailure::NoMinecraft),
        CoreError::Auth(AuthFailure::Other("x".into())),
        CoreError::Cancelled,
        CoreError::Json(serde_json::from_str::<u8>("x").unwrap_err()),
    ];
    for error in errors {
        assert!(ts.contains(&format!("\"{}\"", error.kind())), "frontend-types.ts lacks error kind {}", error.kind());
    }
    assert!(ts.contains("\"network\"") && ts.contains("\"archive\""));
}
