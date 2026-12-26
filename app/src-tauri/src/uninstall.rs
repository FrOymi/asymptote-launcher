//! Уборка перед удалением программы. Установщик (`installer/hooks.nsh`) запускает лаунчер с ключом `--remove-files`,
//! окно при этом не открывается.
//!
//! Скачанное (версии, библиотеки, Java) удаляется всегда: лаунчер скачает его снова. Миры, моды и настройки остаются,
//! если человек не попросил иного, и даже тогда миры с модами уходят в корзину, а не стираются.
//! Вход в аккаунт стирается всегда: ключ к нему не должен пережить программу.

use std::path::{Path, PathBuf};
use std::time::Duration;

use asymptote_core::store::read_json;
use asymptote_core::LauncherPaths;

use crate::account;
use crate::folders::{self, ACCOUNT, SETTINGS};
use crate::settings::Settings;
use crate::update;

/// Код завершения, если программу запустили ради уборки. Не ноль — удалилось не всё.
pub fn from_args(args: &[String], exe: Option<PathBuf>) -> Option<i32> {
    if !args.iter().any(|arg| arg == "--remove-files") {
        return None;
    }
    // Только для установленной программы: иначе ключ стёр бы файлы рядом с чужим exe.
    let Some(home) = folders::installed_dir(exe) else { return Some(2) };
    let worlds = args.iter().any(|arg| arg == "--with-worlds");
    account::clear_secret();
    let clean = remove(&home, worlds, |dir| trash::delete(dir).map_err(std::io::Error::other));
    Some(if clean { 0 } else { 1 })
}

fn remove(home: &Path, worlds: bool, to_trash: impl Fn(&Path) -> std::io::Result<()>) -> bool {
    let settings: Settings = read_json(&home.join(SETTINGS)).ok().flatten().unwrap_or_default();
    let data = settings.data_dir.unwrap_or_else(|| home.to_path_buf());
    let paths = LauncherPaths::new(&data);

    for name in [ACCOUNT, "account.broken"] {
        let _ = std::fs::remove_file(home.join(name));
    }
    // Сначала миры: если корзина их не примет, настройки с адресом папки должны уцелеть.
    let mut clean = true;
    if worlds {
        for dir in [paths.instances(), paths.games()] {
            if dir.is_dir() && std::fs::remove_dir(&dir).is_err() {
                clean &= report(&dir, to_trash(&dir));
            }
        }
    }
    for dir in [paths.versions(), paths.libraries(), paths.assets(), paths.runtimes(), folders::window_cache(home), home.join(update::DIR)] {
        clean &= report(&dir, delete_dir(&dir));
    }
    let _ = std::fs::remove_file(paths.version_list_cache());
    if worlds && clean {
        for name in [SETTINGS, "settings.broken"] {
            let _ = std::fs::remove_file(home.join(name));
        }
    }
    if data != home {
        let _ = std::fs::remove_dir(&data); // только если пустая
    }
    clean
}

/// Окно закрывается не мгновенно, и его кэш ещё пару секунд бывает занят.
pub fn delete_dir(dir: &Path) -> std::io::Result<()> {
    let mut result = Ok(());
    for attempt in 0..12 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(250));
        }
        result = match std::fs::remove_dir_all(dir) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
        if result.is_ok() {
            break;
        }
    }
    result
}

fn report(dir: &Path, result: std::io::Result<()>) -> bool {
    if let Err(err) = &result {
        tracing::warn!(dir = %dir.display(), %err, "cannot remove");
    }
    result.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: PathBuf) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }

    fn fill(home: &Path, data: &Path) {
        for file in ["versions/1/1.jar", "libraries/a.jar", "assets/objects/a", "runtimes/j/java.exe", "version_manifest_v2.json"] {
            write(data.join(file));
        }
        write(data.join("instances/default/saves/World/level.dat"));
        write(data.join("games/1.0/saves/Other/level.dat"));
        write(data.join("чужой файл.txt"));
        write(home.join("webview/cache"));
        write(home.join(update::DIR).join("setup.exe"));
    }

    #[test]
    fn downloads_go_and_worlds_stay() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        fill(home, home);
        fs::write(home.join(SETTINGS), r#"{ "nick": "Steve" }"#).unwrap();
        write(home.join(ACCOUNT));
        assert!(remove(home, false, |_| panic!("worlds must not be touched")));
        let mut left: Vec<_> = fs::read_dir(home).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["games", "instances", "settings.json", "чужой файл.txt"]);
        assert!(home.join("instances/default/saves/World/level.dat").is_file());
    }

    #[test]
    fn worlds_go_to_the_trash_from_the_chosen_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (home, data, bin) = (dir.path().join("home"), dir.path().join("data"), dir.path().join("bin"));
        fill(&home, &data);
        fs::create_dir(&bin).unwrap();
        fs::write(home.join(SETTINGS), serde_json::json!({ "dataDir": data }).to_string()).unwrap();
        assert!(remove(&home, true, |dir| fs::rename(dir, bin.join(dir.file_name().unwrap()))));
        assert!(bin.join("instances/default/saves/World/level.dat").is_file());
        assert!(bin.join("games/1.0/saves/Other/level.dat").is_file());
        assert!(data.join("чужой файл.txt").is_file(), "foreign files are not ours to delete");
        assert_eq!(fs::read_dir(&data).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&home).unwrap().count(), 0);
    }

    #[test]
    fn worlds_and_the_way_to_them_survive_a_broken_trash() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        fill(home, home);
        fs::write(home.join(SETTINGS), "{}").unwrap();
        write(home.join(ACCOUNT));
        assert!(!remove(home, true, |_| Err(std::io::Error::other("no trash here"))));
        assert!(home.join("instances/default/saves/World/level.dat").is_file());
        assert!(home.join(SETTINGS).is_file());
        assert!(!home.join(ACCOUNT).exists(), "the sign-in goes even if something else stays");
    }

    #[cfg(windows)]
    #[test]
    fn links_to_worlds_inside_old_versions_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        fill(home, home);
        let link = home.join(r"versions\1\home\abc\.minecraft");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        let made = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(&link).arg(home.join("instances").join("default")).output();
        assert!(made.unwrap().status.success() && link.join("saves/World/level.dat").is_file());
        assert!(remove(home, false, |_| Ok(())));
        assert!(!home.join("versions").exists());
        assert!(home.join("instances/default/saves/World/level.dat").is_file());
    }

    #[test]
    fn the_key_does_nothing_outside_an_installed_program() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path().join("versions/1/1.jar"));
        let exe = Some(dir.path().join("asymptote-launcher.exe"));
        assert_eq!(from_args(&["--remove-files".into()], exe.clone()), Some(2));
        assert!(dir.path().join("versions/1/1.jar").is_file());
        assert_eq!(from_args(&[], exe), None);
    }
}
