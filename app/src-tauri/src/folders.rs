//! Где лаунчер хранит файлы. Всё лежит в одной папке: и настройки, и игра.

use std::path::{Path, PathBuf};

use asymptote_core::LauncherPaths;

const SETTINGS: &str = "settings.json";
const ACCOUNT: &str = "account.json";
/// Имя папки, которую лаунчер заводит внутри выбранной пользователем.
const FOLDER_NAME: &str = "AsymptoteLauncher";

/// Папка лаунчера. Первые сборки держали файлы в `com.asymptote.launcher`: такая папка один раз переименовывается.
/// Если переименовать нельзя (новая уже занята, файлы открыты), продолжаем работать со старой: миры важнее имени.
pub fn launcher_home(new: PathBuf, old_config: &Path, old_data: &Path) -> PathBuf {
    if new.join(SETTINGS).is_file() || !(old_config.join(SETTINGS).is_file() || old_data.is_dir()) {
        return new;
    }
    if new.exists() {
        tracing::warn!(new = %new.display(), "both launcher folders exist, keeping the old one");
        return old_data.to_path_buf();
    }
    if old_data.is_dir() {
        if let Err(err) = std::fs::rename(old_data, &new) {
            tracing::warn!(%err, "cannot rename the launcher folder, keeping the old one");
            return old_data.to_path_buf();
        }
    }
    // В Linux настройки лежали отдельно от данных. В Windows и macOS они уже переехали вместе с папкой.
    for name in [SETTINGS, ACCOUNT] {
        let old = old_config.join(name);
        if old.is_file() {
            let moved = std::fs::create_dir_all(&new).and_then(|()| std::fs::rename(&old, new.join(name)));
            if let Err(err) = moved {
                tracing::warn!(%err, name, "cannot move the file to the new launcher folder");
            }
        }
    }
    new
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
    fn first_start_uses_the_new_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (new, old) = (dir.path().join("new"), dir.path().join("old"));
        assert_eq!(launcher_home(new.clone(), &old, &old), new);
        assert!(!old.exists());
    }

    #[test]
    fn old_folder_is_renamed_with_worlds_and_settings() {
        let dir = tempfile::tempdir().unwrap();
        let (new, old) = (dir.path().join("new"), dir.path().join("old"));
        write(old.join(SETTINGS));
        write(old.join("instances/default/saves/World/level.dat"));
        assert_eq!(launcher_home(new.clone(), &old, &old), new);
        assert!(new.join("instances/default/saves/World/level.dat").is_file());
        assert!(!old.exists(), "a second folder must not stay behind");
        assert_eq!(launcher_home(new.clone(), &old, &old), new, "the second start changes nothing");
    }

    #[test]
    fn settings_from_a_separate_config_folder_are_moved_too() {
        let dir = tempfile::tempdir().unwrap();
        let (new, config, data) = (dir.path().join("new"), dir.path().join("config"), dir.path().join("data"));
        write(config.join(SETTINGS));
        write(config.join(ACCOUNT));
        write(data.join("versions/1/1.json"));
        assert_eq!(launcher_home(new.clone(), &config, &data), new);
        assert!(new.join(SETTINGS).is_file() && new.join(ACCOUNT).is_file() && new.join("versions/1/1.json").is_file());
    }

    #[test]
    fn nothing_is_overwritten_when_both_folders_have_files() {
        let dir = tempfile::tempdir().unwrap();
        let (new, old) = (dir.path().join("new"), dir.path().join("old"));
        write(old.join(SETTINGS));
        write(new.join("instances/default/saves/Other/level.dat"));
        assert_eq!(launcher_home(new.clone(), &old, &old), old);
        assert!(old.join(SETTINGS).is_file());
        assert!(new.join("instances/default/saves/Other/level.dat").is_file());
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
