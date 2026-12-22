//! Обслуживание установки: сборки, удаление, починка, восстановление пропавших файлов, быстрая отмена.
mod common;

use std::time::{Duration, Instant};

use asymptote_core::{noop_progress, Account, CancellationToken, CoreError, LaunchSettings};
use common::*;

#[tokio::test]
async fn missing_library_is_restored_before_launch() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    core.install_version("future-java", noop_progress(), CancellationToken::new()).await.unwrap();

    let library = core.paths().library_path("a/b/lib/1.0/lib-1.0.jar");
    std::fs::remove_file(&library).unwrap();
    core.ensure_installed("future-java", noop_progress(), CancellationToken::new()).await.unwrap();
    assert!(library.is_file(), "the launcher must notice the missing file instead of starting a broken game");

    std::fs::remove_dir_all(core.paths().runtimes()).unwrap();
    core.ensure_installed("future-java", noop_progress(), CancellationToken::new()).await.unwrap();
    assert!(core.paths().runtime_dir("test-runtime").is_dir(), "a deleted Java runtime comes back too");
}

#[tokio::test]
async fn deleting_a_version_keeps_worlds_and_rejects_paths() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    core.install_version("legacy-ok", noop_progress(), CancellationToken::new()).await.unwrap();
    let world = core.paths().version_game_dir("legacy-ok").join("saves");
    std::fs::create_dir_all(&world).unwrap();

    core.delete_version("legacy-ok").await.unwrap();
    assert!(!core.is_installed("legacy-ok"));
    assert!(world.exists());
    core.delete_version("legacy-ok").await.unwrap(); // повтор — не ошибка

    for bad in ["..", "../instances", "", "C:"] {
        assert!(matches!(core.delete_version(bad).await, Err(CoreError::InvalidName(_))), "{bad}");
        let install = core.install_version(bad, noop_progress(), CancellationToken::new()).await;
        assert!(matches!(install, Err(CoreError::InvalidName(_))), "{bad}");
    }
    assert!(core.paths().root().exists());
}

#[tokio::test]
async fn instances_share_files_but_not_folders() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    let one = core.create_instance("Технологии", "legacy-ok").unwrap();
    let two = core.create_instance("Магия", "legacy-ok").unwrap();
    let version = core.ensure_installed(&one.version_id, noop_progress(), CancellationToken::new()).await.unwrap();

    let settings = LaunchSettings::default();
    let mut dirs = Vec::new();
    for instance in [&one, &two] {
        let dir = core.paths().instance_dir(&instance.id);
        dirs.push(core.prepare_launch(&version, &Account::offline("Steve"), &dir, &settings).await.unwrap().working_dir);
    }
    assert_ne!(dirs[0], dirs[1]);
    assert_eq!(core.instances().unwrap().len(), 2);
}

#[tokio::test]
async fn repair_launcher_cleans_leftovers_and_fixes_versions() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    core.install_version("legacy-ok", noop_progress(), CancellationToken::new()).await.unwrap();
    let library = core.paths().library_path("a/b/lib/1.0/lib-1.0.jar");
    std::fs::write(&library, b"BAD-JAR").unwrap(); // тот же размер, другое содержимое
    std::fs::write(library.with_extension("jar.part"), b"half").unwrap();

    let report = core.repair_launcher(noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!((report.checked_versions, report.removed_leftovers), (1, 1));
    assert_eq!(std::fs::read(&library).unwrap(), LIB_JAR);
}

#[tokio::test]
async fn cancel_does_not_wait_for_a_stuck_server() {
    // Сервер принимает соединение и молчит.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/m.json", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut sockets = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            sockets.push(socket);
        }
    });
    let root = tempfile::tempdir().unwrap();
    let core = asymptote_core::Core::new(asymptote_core::LauncherPaths::new(root.path())).unwrap().with_manifest_url(url);
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        trigger.cancel();
    });
    let started = Instant::now();
    let result = core.install_version("x", noop_progress(), cancel).await;
    assert!(matches!(result, Err(CoreError::Cancelled)));
    assert!(started.elapsed() < Duration::from_secs(3));
}
