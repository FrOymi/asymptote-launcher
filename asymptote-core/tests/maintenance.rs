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
async fn deleted_sounds_are_restored_before_launch() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    core.install_version("legacy-virtual", noop_progress(), CancellationToken::new()).await.unwrap();

    std::fs::remove_dir_all(core.paths().asset_objects()).unwrap();
    core.ensure_installed("legacy-virtual", noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!(walk(&core.paths().asset_objects()).len(), 2);

    // Удалили всё, кроме отметки и описания версии: самый неприятный случай ручной «уборки».
    std::fs::remove_dir_all(core.paths().assets()).unwrap();
    std::fs::remove_dir_all(core.paths().libraries()).unwrap();
    core.ensure_installed("legacy-virtual", noop_progress(), CancellationToken::new()).await.unwrap();
    assert!(core.paths().virtual_assets("legacy").join("sound").join("one.ogg").is_file());

    let hits = fake.server.hit_count();
    core.ensure_installed("legacy-virtual", noop_progress(), CancellationToken::new()).await.unwrap();
    assert_eq!(fake.server.hit_count(), hits, "an intact version starts without network");
}

#[tokio::test]
async fn every_version_has_its_own_folder() {
    let root = tempfile::tempdir().unwrap();
    let core = asymptote_core::Core::new(asymptote_core::LauncherPaths::new(root.path())).unwrap();
    assert_ne!(core.plain_game_dir("1.21.4").unwrap(), core.plain_game_dir("1.7.10").unwrap());
    for bad in ["..", "../instances", "", "C:"] {
        assert!(matches!(core.plain_game_dir(bad), Err(CoreError::InvalidName(_))), "{bad}");
    }
}

/// Старые версии пишут миры в `%APPDATA%\.minecraft`: они должны попасть в игровую папку, а не в систему.
#[cfg(windows)]
#[tokio::test]
async fn old_versions_keep_worlds_in_the_game_folder() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    let version = core.install_version("old-wrapper", noop_progress(), CancellationToken::new()).await.unwrap();
    let (account, settings) = (Account::offline("Steve"), LaunchSettings::default());

    let mut homes = Vec::new();
    let build = core.create_instance("Другая", "old-wrapper", None).unwrap();
    let dirs = [core.plain_game_dir("old-wrapper").unwrap(), core.paths().instance_dir(&build.id)];
    for n in [0, 1, 0] {
        let dir = dirs[n].clone();
        let command = core.prepare_launch(&version, &account, &dir, &settings).await.unwrap();
        let home = command.env.iter().find(|(name, _)| name == "APPDATA").unwrap().1.clone();
        std::fs::create_dir_all(home.join(".minecraft").join("saves").join(format!("World {n}"))).unwrap();
        homes.push(home);
    }
    assert_eq!(homes[0], homes[2]);
    assert_ne!(homes[0], homes[1], "both folders may be in use at the same time");
    for (n, dir) in dirs.iter().enumerate() {
        let saves = dir.join("saves");
        assert!(saves.join(format!("World {n}")).is_dir());
        assert_eq!(std::fs::read_dir(&saves).unwrap().count(), 1);
    }

    // Удаление версии убирает ссылки, но не то, на что они указывают.
    core.delete_version("old-wrapper").await.unwrap();
    assert!(!homes[0].exists());
    assert!(dirs[0].join("saves").join("World 0").is_dir());

    // Современным версиям окружение не меняем.
    let modern = core.install_version("legacy-ok", noop_progress(), CancellationToken::new()).await.unwrap();
    let dir = core.plain_game_dir("legacy-ok").unwrap();
    assert!(core.prepare_launch(&modern, &account, &dir, &settings).await.unwrap().env.is_empty());
}

#[tokio::test]
async fn deleting_a_version_keeps_worlds_and_rejects_paths() {
    let fake = FakeMojang::start().await;
    let root = tempfile::tempdir().unwrap();
    let core = fake.core(root.path());
    core.install_version("legacy-ok", noop_progress(), CancellationToken::new()).await.unwrap();
    let world = core.plain_game_dir("legacy-ok").unwrap().join("saves");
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
    let one = core.create_instance("Технологии", "legacy-ok", None).unwrap();
    let two = core.create_instance("Магия", "legacy-ok", None).unwrap();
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
