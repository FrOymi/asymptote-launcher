//! Сквозные тесты фасада `Core` против поддельного Mojang: установка, повторный запуск без сети,
//! проверка файлов, старые раскладки ассетов, менеджер игр.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use asymptote_core::{
    noop_progress, Account, AssetLayout, CancellationToken, CoreError, GameEvent, GameManager, InstallStage,
    LaunchSettings, ProgressEvent,
};
use common::{walk, FakeMojang};

fn game_args(command: &asymptote_core::LaunchCommand) -> &[String] {
    &command.args
}

fn value_after<'a>(args: &'a [String], flag: &str) -> &'a str {
    let i = args.iter().position(|a| a == flag).unwrap_or_else(|| panic!("{flag} missing in {args:?}"));
    &args[i + 1]
}

#[tokio::test]
async fn install_marks_version_installed_and_second_start_is_offline() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());

    assert!(!core.is_installed("legacy-ok"));
    assert!(core.installed_versions().unwrap().is_empty());

    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let progress: asymptote_core::ProgressCallback = Arc::new(move |e| sink.lock().unwrap().push(e));
    core.install_version("legacy-ok", progress, CancellationToken::new()).await.unwrap();

    assert!(core.is_installed("legacy-ok"));
    assert_eq!(core.installed_versions().unwrap(), ["legacy-ok"]);
    let stages: Vec<InstallStage> = events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| if let ProgressEvent::Stage { stage } = e { Some(*stage) } else { None })
        .collect();
    assert_eq!(
        stages,
        [
            InstallStage::ResolvingVersion,
            InstallStage::CoreFiles,
            InstallStage::Assets,
            InstallStage::Natives,
            InstallStage::JavaRuntime,
            InstallStage::Done
        ]
    );
    assert!(walk(root.path()).iter().all(|p| !p.to_string_lossy().ends_with(".part")));

    // «Играть» ещё раз: версия загружается с диска, к серверу не обращаемся
    let hits = fake.server.hit_count();
    let version = core.ensure_installed("legacy-ok", noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!(version.id, "legacy-ok");
    assert_eq!(fake.server.hit_count(), hits);
}

#[tokio::test]
async fn repair_detects_same_size_corruption_that_quick_install_misses() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    core.install_version("legacy-ok", noop_progress(), CancellationToken::new()).await.unwrap();

    let lib = core.paths().library_path("a/b/lib/1.0/lib-1.0.jar");
    std::fs::write(&lib, vec![b'X'; common::LIB_JAR.len()]).unwrap(); // тот же размер, другое содержимое

    core.install_version("legacy-ok", noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!(std::fs::read(&lib).unwrap(), vec![b'X'; common::LIB_JAR.len()], "quick install trusts the size");

    core.repair_version("legacy-ok", noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!(std::fs::read(&lib).unwrap(), common::LIB_JAR, "repair re-checks SHA1 and restores the file");
}

#[tokio::test]
async fn parallel_installs_are_serialized_and_cancel_works() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = Arc::new(fake.core(root.path()));

    let (a, b) = (Arc::clone(&core), Arc::clone(&core));
    let first = tokio::spawn(async move { a.install_version("modern-ok", noop_progress(), CancellationToken::new()).await });
    let second = tokio::spawn(async move { b.install_version("modern-ok", noop_progress(), CancellationToken::new()).await });
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    assert!(core.is_installed("modern-ok"));
    assert!(walk(root.path()).iter().all(|p| !p.to_string_lossy().ends_with(".part")));

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let err = core.install_version("legacy-ok", noop_progress(), cancelled).await.unwrap_err();
    assert!(matches!(err, CoreError::Cancelled));
    assert!(!core.is_installed("legacy-ok"));
}

#[tokio::test]
async fn unknown_version_is_reported() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let err = fake.core(root.path()).install_version("nope", noop_progress(), CancellationToken::new()).await.unwrap_err();
    assert_eq!(err.kind(), "version_not_found");
}

#[tokio::test]
async fn virtual_assets_are_laid_out_under_their_names() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    let version = core.install_version("legacy-virtual", noop_progress(), CancellationToken::new()).await.unwrap();

    let virtual_dir = core.paths().virtual_assets("legacy");
    assert_eq!(std::fs::read(virtual_dir.join("sound").join("one.ogg")).unwrap(), common::SOUND_ONE);
    assert_eq!(std::fs::read(virtual_dir.join("music").join("two.ogg")).unwrap(), common::SOUND_TWO);
    assert_eq!(asymptote_core::install::asset_layout(core.paths(), &version).await.unwrap(), AssetLayout::Virtual);

    let settings = LaunchSettings { java_path: Some("java".into()), ..Default::default() };
    let game_dir = root.path().join("game");
    let command = core.prepare_launch(&version, &Account::offline("Steve"), &game_dir, &settings).await.unwrap();
    let args = game_args(&command);
    assert_eq!(value_after(args, "--assetsDir"), virtual_dir.to_string_lossy());
    // у версий до 1.6/1.7.2 первые аргументы позиционные: ник и сессия
    let main = args.iter().position(|a| a == "net.test.Main").unwrap();
    assert_eq!(args[main + 1], "Steve");
    assert!(args[main + 2].starts_with("token:"));
}

#[tokio::test]
async fn map_to_resources_assets_are_copied_into_the_game_folder() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    let version = core.install_version("pre16-resources", noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!(asymptote_core::install::asset_layout(core.paths(), &version).await.unwrap(), AssetLayout::MapToResources);

    let game_dir = root.path().join("instances").join("old");
    let settings = LaunchSettings { java_path: Some("java".into()), ..Default::default() };
    let command = core.prepare_launch(&version, &Account::offline("Steve"), &game_dir, &settings).await.unwrap();

    let resources = game_dir.join("resources");
    assert_eq!(std::fs::read(resources.join("sound").join("one.ogg")).unwrap(), common::SOUND_ONE);
    assert_eq!(value_after(game_args(&command), "--assetsDir"), resources.to_string_lossy());
}

#[tokio::test]
async fn regular_assets_point_to_the_shared_assets_folder() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    let version = core.install_version("modern-ok", noop_progress(), CancellationToken::new()).await.unwrap();

    let settings = LaunchSettings { java_path: Some("java".into()), ..Default::default() };
    let command = core.prepare_launch(&version, &Account::offline("Steve"), &root.path().join("g"), &settings).await.unwrap();
    assert_eq!(value_after(game_args(&command), "--assetsDir"), core.paths().assets().to_string_lossy());
}

#[cfg(unix)]
async fn wait_for(events: &Arc<Mutex<Vec<GameEvent>>>, what: &str, test: impl Fn(&GameEvent) -> bool) {
    for _ in 0..100 {
        if events.lock().unwrap().iter().any(&test) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}; got {:?}", events.lock().unwrap());
}

#[cfg(unix)]
#[tokio::test]
async fn game_manager_reports_start_log_crash_and_kill() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    let manager = GameManager::new();
    let account = Account::offline("Steve");
    let settings = LaunchSettings::default(); // Java берётся из установленного рантайма

    let events: Arc<Mutex<Vec<GameEvent>>> = Arc::default();
    let sink = Arc::clone(&events);
    let on_event: asymptote_core::GameEventCallback = Arc::new(move |e| sink.lock().unwrap().push(e));

    // --- игра падает сразу ---
    let crash = core.install_version("legacy-crash", noop_progress(), CancellationToken::new()).await.unwrap();
    let crash_id = manager.start(&core, &crash, &account, &root.path().join("g1"), &settings, Arc::clone(&on_event)).await.unwrap();
    wait_for(&events, "crash exit", |e| matches!(e, GameEvent::Exited { game_id, .. } if *game_id == crash_id)).await;
    {
        let events = events.lock().unwrap();
        assert!(events.contains(&GameEvent::Exited { game_id: crash_id, exit_code: Some(3), killed: false }));
        assert!(events.iter().any(|e| matches!(e, GameEvent::Log { game_id, line, .. } if *game_id == crash_id && line == "fatal: boom")));
    }
    assert!(manager.running().is_empty());

    // --- игра живёт, потом её останавливают ---
    let ok = core.install_version("legacy-ok", noop_progress(), CancellationToken::new()).await.unwrap();
    let game_id = manager.start(&core, &ok, &account, &root.path().join("g2"), &settings, Arc::clone(&on_event)).await.unwrap();
    assert_ne!(game_id, crash_id);
    wait_for(&events, "log line", |e| matches!(e, GameEvent::Log { game_id: id, line, .. } if *id == game_id && line == "Setting user: tester")).await;

    let running = manager.running();
    assert_eq!(running.len(), 1);
    assert_eq!(running[0].version, "legacy-ok");
    assert!(running[0].pid.is_some());

    assert!(manager.kill(game_id));
    assert!(!manager.kill(game_id), "second kill request is ignored");
    wait_for(&events, "killed exit", |e| matches!(e, GameEvent::Exited { game_id: id, killed: true, .. } if *id == game_id)).await;
    assert!(manager.running().is_empty());
    assert!(!manager.kill(9999));
}

// ---------------------------------------------------------------------------------------
// Надёжность служебных запросов, кэш списка версий, нестандартные пути
// ---------------------------------------------------------------------------------------

#[tokio::test]
async fn service_requests_are_retried_on_server_errors_but_not_on_404() {
    use asymptote_core::download::fetch_bytes_with_retry;
    use std::collections::HashMap;

    let mut routes = HashMap::new();
    routes.insert("/data".to_string(), b"payload".to_vec());
    let client = reqwest::Client::new();

    // два сбоя 503 подряд, третья попытка успешна
    let flaky = common::start_flaky_server(routes.clone(), 2).await;
    let bytes = fetch_bytes_with_retry(&client, &flaky.url("/data"), 3).await.unwrap();
    assert_eq!(bytes, b"payload");
    assert_eq!(flaky.hit_count(), 3);

    // попыток не хватило
    let too_flaky = common::start_flaky_server(routes.clone(), 5).await;
    assert!(fetch_bytes_with_retry(&client, &too_flaky.url("/data"), 2).await.is_err());
    assert_eq!(too_flaky.hit_count(), 2);

    // 404 — повторять бессмысленно
    let healthy = common::start_server(routes).await;
    let err = fetch_bytes_with_retry(&client, &healthy.url("/missing"), 3).await.unwrap_err();
    assert_eq!(err.kind(), "network");
    assert_eq!(healthy.hit_count(), 1);
}

#[tokio::test]
async fn version_list_is_cached_for_offline_use() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());

    assert!(core.cached_version_list().unwrap().is_none(), "nothing cached before the first fetch");
    let fetched = core.fetch_version_list().await.unwrap();

    // «без интернета»: тот же каталог данных, но адрес списка версий недоступен
    let offline = asymptote_core::Core::new(asymptote_core::LauncherPaths::new(root.path()))
        .unwrap()
        .with_manifest_url("http://127.0.0.1:1/version_manifest_v2.json");
    assert!(offline.fetch_version_list().await.is_err());
    let cached = offline.cached_version_list().unwrap().expect("cache is available offline");
    assert_eq!(cached.latest.release, fetched.latest.release);
    assert_eq!(cached.versions.len(), fetched.versions.len());
    assert_eq!(cached.find("legacy-ok").unwrap().sha1, fetched.find("legacy-ok").unwrap().sha1);

    // повреждённый кэш не ломает работу
    std::fs::write(offline.paths().version_list_cache(), b"{ broken").unwrap();
    assert!(offline.cached_version_list().unwrap().is_none());
}

#[tokio::test]
async fn non_ascii_data_folder_works_in_the_core() {
    let fake = FakeMojang::start().await;
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("Иван Петров").join("Asymptote Launcher");
    let core = fake.core(&root);
    assert!(core.paths().has_non_ascii());

    let version = core.install_version("legacy-virtual", noop_progress(), CancellationToken::new()).await.unwrap();
    assert!(core.is_installed("legacy-virtual"));
    let settings = LaunchSettings { java_path: Some("java".into()), ..Default::default() };
    let command = core.prepare_launch(&version, &Account::offline("Steve"), &root.join("instances").join("Мир"), &settings).await.unwrap();
    assert!(command.args.iter().any(|a| a.contains("Иван Петров") && a.contains("lib-1.0.jar")), "classpath keeps the Unicode path");
}

#[cfg(unix)]
#[tokio::test]
async fn game_events_arrive_in_order_started_log_exited() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    let version = core.install_version("legacy-crash", noop_progress(), CancellationToken::new()).await.unwrap();

    let events: Arc<Mutex<Vec<GameEvent>>> = Arc::default();
    let sink = Arc::clone(&events);
    let manager = GameManager::new();
    // Скрипт-«игра» печатает строки мгновенно: это худший случай для порядка событий.
    for round in 0..10 {
        events.lock().unwrap().clear();
        let sink = Arc::clone(&sink);
        let id = manager
            .start(&core, &version, &Account::offline("Steve"), &root.path().join(format!("g{round}")), &LaunchSettings::default(), Arc::new(move |e| sink.lock().unwrap().push(e)))
            .await
            .unwrap();
        wait_for(&events, "exit", |e| matches!(e, GameEvent::Exited { game_id, .. } if *game_id == id)).await;

        let events = events.lock().unwrap();
        assert!(matches!(events.first(), Some(GameEvent::Started { .. })), "round {round}: Started must come first: {events:?}");
        assert!(matches!(events.last(), Some(GameEvent::Exited { exit_code: Some(3), .. })), "round {round}: Exited must come last: {events:?}");
        let logs: Vec<&str> = events.iter().filter_map(|e| if let GameEvent::Log { line, .. } = e { Some(line.as_str()) } else { None }).collect();
        assert!(logs.contains(&"fatal: boom"), "round {round}: the last words of a crashed game must not be lost: {logs:?}");
    }
}
