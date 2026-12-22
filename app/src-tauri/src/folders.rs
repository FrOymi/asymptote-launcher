//! Где лаунчер хранит файлы. Всё лежит в одной папке: программа, настройки, игра и кэш окна.

use std::io;
use std::path::{Path, PathBuf};

use asymptote_core::store::{read_json, write_json};
use asymptote_core::LauncherPaths;

use crate::settings::Settings;

pub const SETTINGS: &str = "settings.json";
pub const ACCOUNT: &str = "account.json";
/// Имя папки, которую лаунчер заводит внутри выбранной пользователем.
const FOLDER_NAME: &str = "AsymptoteLauncher";
/// По этому файлу рядом с программой видно, что её поставил установщик.
const UNINSTALLER: &str = "uninstall.exe";

/// Папка, куда поставили программу. `None` — запущен просто файл, без установки.
pub fn installed_dir(exe: Option<PathBuf>) -> Option<PathBuf> {
    let dir = exe?.parent()?.to_path_buf();
    dir.join(UNINSTALLER).is_file().then_some(dir)
}

/// Кэш окна (WebView2). Без явного адреса Windows завела бы для него ещё одну папку.
pub fn window_cache(home: &Path) -> PathBuf {
    home.join("webview")
}

/// Собирает файлы из прежних папок лаунчера в `home`. Возвращает папку, с которой работать: если перенести не вышло
/// (файлы заняты, имена совпали), это прежняя папка, чтобы миры не «пропали».
pub fn gather(home: PathBuf, old_places: &[PathBuf]) -> PathBuf {
    for old in old_places {
        if home.join(SETTINGS).is_file() {
            break;
        }
        let empty = std::fs::read_dir(old).map_or(true, |mut entries| entries.next().is_none());
        if *old == home || empty {
            continue;
        }
        let moved = match move_all(old, &home) {
            // Другой диск: гигабайты не копируем, игра остаётся на месте как выбранная папка.
            Err(err) if err.kind() == io::ErrorKind::CrossesDevices => adopt(old, &home),
            other => other,
        };
        if let Err(err) = moved {
            tracing::warn!(%err, old = %old.display(), "cannot move the launcher folder, keeping the old one");
            return old.clone();
        }
    }
    home
}

/// Переименовывает содержимое, поэтому это мгновенно при любом размере. Либо переезжает всё, либо ничего.
fn move_all(old: &Path, home: &Path) -> io::Result<()> {
    let settings = read_settings(old)?;
    let names: Vec<_> = std::fs::read_dir(old)?.map(|e| e.map(|e| e.file_name())).collect::<io::Result<_>>()?;
    if let Some(name) = names.iter().find(|name| home.join(name).exists()) {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, name.to_string_lossy().into_owned()));
    }
    std::fs::create_dir_all(home)?;
    let mut done = Vec::new();
    // Настройки последними: они означают, что переезд закончен. Прерванный продолжится при следующем запуске.
    let result = names.iter().filter(|name| *name != SETTINGS).try_for_each(|name| {
        std::fs::rename(old.join(name), home.join(name))?;
        done.push(name);
        Ok(())
    });
    let result = result.and_then(|()| match settings {
        Some(mut settings) => {
            settings.data_dir = settings.data_dir.and_then(|dir| relocated(dir, old, home)).filter(|dir| dir != home);
            settings.java_path = settings.java_path.and_then(|path| relocated(path, old, home));
            write_json(&home.join(SETTINGS), &settings).map_err(io::Error::other)?;
            let _ = std::fs::remove_file(old.join(SETTINGS));
            Ok(())
        }
        None => Ok(()),
    });
    if result.is_err() {
        for name in done {
            let _ = std::fs::rename(home.join(name), old.join(name));
        }
        return result;
    }
    let _ = std::fs::remove_dir(old);
    Ok(())
}

fn adopt(old: &Path, home: &Path) -> io::Result<()> {
    let mut settings = read_settings(old)?.unwrap_or_default();
    settings.data_dir.get_or_insert_with(|| old.to_path_buf());
    if old.join(ACCOUNT).is_file() {
        std::fs::copy(old.join(ACCOUNT), home.join(ACCOUNT))?;
    }
    write_json(&home.join(SETTINGS), &settings).map_err(io::Error::other)?;
    for name in [SETTINGS, ACCOUNT] {
        let _ = std::fs::remove_file(old.join(name));
    }
    Ok(())
}

fn read_settings(dir: &Path) -> io::Result<Option<Settings>> {
    read_json(&dir.join(SETTINGS)).map_err(io::Error::other)
}

/// Путь внутри прежней папки после переезда.
fn relocated(path: PathBuf, old: &Path, home: &Path) -> Option<PathBuf> {
    Some(match path.strip_prefix(old) {
        Ok(rest) if rest.as_os_str().is_empty() => home.to_path_buf(),
        Ok(rest) => home.join(rest),
        Err(_) => path,
    })
}

/// Папка для игры внутри выбранной пользователем. Пустую папку и прежнюю папку лаунчера берём как есть, а в папке
/// с чужими файлами (`D:\Games`) заводим свою, чтобы не рассыпать по ней `versions`, `assets` и остальное.
pub fn inside_chosen(dir: PathBuf) -> PathBuf {
    let paths = LauncherPaths::new(&dir);
    let ours = paths.version_list_cache().is_file() || paths.instances().is_dir();
    let empty = std::fs::read_dir(&dir).map_or(true, |mut entries| entries.next().is_none());
    if ours || empty {
        dir
    } else {
        dir.join(FOLDER_NAME)
    }
}

/// Настоящий путь для Проводника. Windows может подменять AppData программам, запущенным из приложений Microsoft Store:
/// лаунчер видит свою папку, а Проводник по тому же пути — нет.
pub fn real_path(dir: &Path) -> PathBuf {
    let Ok(real) = std::fs::canonicalize(dir) else { return dir.to_path_buf() };
    if !cfg!(windows) {
        return real;
    }
    // canonicalize добавляет `\\?\`, а Проводник такие пути не открывает.
    let text = real.to_string_lossy();
    match (text.strip_prefix(r"\\?\UNC\"), text.strip_prefix(r"\\?\")) {
        (Some(share), _) => PathBuf::from(format!(r"\\{share}")),
        (None, Some(path)) => PathBuf::from(path),
        (None, None) => real.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: PathBuf) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "{}").unwrap();
    }

    #[test]
    fn installed_program_keeps_everything_beside_itself() {
        let dir = tempfile::tempdir().unwrap();
        let exe = Some(dir.path().join("asymptote-launcher.exe"));
        assert_eq!(installed_dir(exe.clone()), None);
        write(dir.path().join(UNINSTALLER));
        assert_eq!(installed_dir(exe).as_deref(), Some(dir.path()));
    }

    #[test]
    fn first_start_moves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (new, old) = (dir.path().join("new"), dir.path().join("old"));
        assert_eq!(gather(new.clone(), std::slice::from_ref(&old)), new);
        assert!(!old.exists() && !new.exists());
    }

    #[test]
    fn old_folder_moves_next_to_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let (new, old) = (dir.path().join("new"), dir.path().join("old"));
        write(new.join("asymptote-launcher.exe"));
        write(new.join(UNINSTALLER));
        write(old.join(ACCOUNT));
        write(old.join("instances/default/saves/World/level.dat"));
        let settings = serde_json::json!({ "nick": "Steve", "dataDir": old, "javaPath": old.join("runtimes").join("java.exe") });
        fs::write(old.join(SETTINGS), settings.to_string()).unwrap();

        assert_eq!(gather(new.clone(), std::slice::from_ref(&old)), new);
        assert!(new.join("instances/default/saves/World/level.dat").is_file() && new.join(ACCOUNT).is_file());
        assert!(!old.exists(), "a second folder must not stay behind");
        let settings = read_settings(&new).unwrap().unwrap();
        assert_eq!((settings.nick.as_str(), settings.data_dir), ("Steve", None));
        assert_eq!(settings.java_path, Some(new.join("runtimes").join("java.exe")));
        assert_eq!(gather(new.clone(), &[old]), new, "the second start changes nothing");
    }

    #[test]
    fn chosen_game_folder_is_not_touched() {
        let dir = tempfile::tempdir().unwrap();
        let (new, old, games) = (dir.path().join("new"), dir.path().join("old"), dir.path().join("games"));
        write(games.join("instances/default/saves/World/level.dat"));
        fs::create_dir(&old).unwrap();
        fs::write(old.join(SETTINGS), serde_json::json!({ "dataDir": games }).to_string()).unwrap();
        assert_eq!(gather(new.clone(), &[old]), new);
        assert_eq!(read_settings(&new).unwrap().unwrap().data_dir, Some(games.clone()));
        assert!(games.join("instances/default/saves/World/level.dat").is_file());
    }

    #[test]
    fn settings_from_a_separate_config_folder_are_moved_too() {
        let dir = tempfile::tempdir().unwrap();
        let (new, config, data) = (dir.path().join("new"), dir.path().join("config"), dir.path().join("data"));
        write(config.join(SETTINGS));
        write(config.join(ACCOUNT));
        write(data.join("versions/1/1.json"));
        assert_eq!(gather(new.clone(), &[data, config]), new);
        assert!(new.join(SETTINGS).is_file() && new.join(ACCOUNT).is_file() && new.join("versions/1/1.json").is_file());
    }

    #[test]
    fn nothing_is_overwritten_when_both_folders_have_worlds() {
        let dir = tempfile::tempdir().unwrap();
        let (new, old) = (dir.path().join("new"), dir.path().join("old"));
        write(old.join(SETTINGS));
        write(old.join("instances/default/saves/World/level.dat"));
        write(new.join("instances/default/saves/Other/level.dat"));
        assert_eq!(gather(new.clone(), std::slice::from_ref(&old)), old);
        assert!(old.join(SETTINGS).is_file() && old.join("instances/default/saves/World/level.dat").is_file());
        assert!(new.join("instances/default/saves/Other/level.dat").is_file());
    }

    /// Игра ещё идёт из прежней папки: ничего не должно разъехаться по двум местам.
    #[cfg(windows)]
    #[test]
    fn busy_files_cancel_the_whole_move() {
        let dir = tempfile::tempdir().unwrap();
        let (new, old) = (dir.path().join("new"), dir.path().join("old"));
        write(old.join("assets/a"));
        write(old.join("versions/1.jar"));
        write(old.join(SETTINGS));
        let busy = fs::File::open(old.join("versions/1.jar")).unwrap();
        assert_eq!(gather(new.clone(), std::slice::from_ref(&old)), old);
        assert!(old.join("assets/a").is_file() && old.join(SETTINGS).is_file() && !new.join("assets").exists());
        drop(busy);
        assert_eq!(gather(new.clone(), std::slice::from_ref(&old)), new);
        assert!(new.join("assets/a").is_file() && new.join("versions/1.jar").is_file() && !old.exists());
    }

    #[test]
    fn game_on_another_disk_stays_there() {
        let dir = tempfile::tempdir().unwrap();
        let (new, old) = (dir.path().join("new"), dir.path().join("old"));
        write(old.join(ACCOUNT));
        write(old.join("instances/default/saves/World/level.dat"));
        fs::write(old.join(SETTINGS), r#"{ "nick": "Steve" }"#).unwrap();
        fs::create_dir(&new).unwrap();
        adopt(&old, &new).unwrap();
        let settings = read_settings(&new).unwrap().unwrap();
        assert_eq!((settings.nick.as_str(), settings.data_dir), ("Steve", Some(old.clone())));
        assert!(new.join(ACCOUNT).is_file() && !old.join(ACCOUNT).exists() && !old.join(SETTINGS).exists());
        assert!(old.join("instances/default/saves/World/level.dat").is_file());
    }

    #[test]
    fn files_are_not_scattered_over_a_chosen_folder() {
        let dir = tempfile::tempdir().unwrap();
        let games = dir.path().join("Games");
        fs::create_dir(&games).unwrap();
        assert_eq!(inside_chosen(games.clone()), games, "an empty folder is taken as is");
        write(games.join("other-game/data.bin"));
        let ours = games.join(FOLDER_NAME);
        assert_eq!(inside_chosen(games.clone()), ours);
        write(ours.join("version_manifest_v2.json"));
        assert_eq!(inside_chosen(ours.clone()), ours, "our own folder can be chosen again");
        assert_eq!(inside_chosen(games), ours);
    }

    #[test]
    fn real_path_is_readable_for_the_file_manager() {
        let dir = tempfile::tempdir().unwrap();
        let real = real_path(dir.path());
        assert!(real.is_dir());
        assert!(!real.to_string_lossy().starts_with(r"\\?\"));
    }
}
