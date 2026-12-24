//! Переезд со старого устройства папок. Раньше обычные версии играли в общей папке `instances/default`
//! или, по желанию, в `games/<версия>`. Теперь у каждой версии своя папка `instances/<версия>`.
//!
//! Файлы только переименовываются и никогда не перезаписываются. Если что-то занято (игра ещё идёт), переезд прерывается
//! и продолжается при следующем запуске: каждый шаг можно повторить.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::{IoContext, Result};
use crate::instances;
use crate::mojang::resolve::checked_file_name;
use crate::paths::LauncherPaths;

/// Бывшая общая папка обычных версий.
pub(crate) const SHARED: &str = "default";

/// Это игра создаёт сама. Если в общей папке больше ничего нет, хранить её незачем.
const SERVICE_FILES: [&str; 11] = [
    "logs", "crash-reports", "debug", "downloads", "options.txt", "optionsof.txt", "optionsshaders.txt", "command_history.txt",
    "usercache.json", "usernamecache.json", "realms_persistence.json",
];

/// `recent` — обычные версии от недавно запущенных к давним: последняя получает то, у чего версия неизвестна.
pub fn separate(
    paths: &LauncherPaths,
    recent: &[String],
    installed: &[String],
    to_trash: impl Fn(&Path) -> std::io::Result<()>,
) -> Result<()> {
    for dir in entries(&paths.games())? {
        if let Some(id) = dir.file_name().and_then(|name| name.to_str()).filter(|_| dir.is_dir()) {
            move_missing(&dir, &paths.instance_dir(id))?;
        }
    }
    let _ = std::fs::remove_dir(paths.games()); // только если пустая

    let shared = paths.instance_dir(SHARED);
    if !shared.is_dir() {
        return Ok(());
    }
    let is_installed = |id: &String| installed.contains(id);
    let Some(heir) = recent.iter().find(|id| is_installed(id)).or(recent.first()).or(installed.first()) else {
        return Ok(());
    };

    // Миру нужна версия, которую видно в лаунчере: неустановленной нет в списке, и мир бы «пропал».
    let has_place = |id: &String| {
        checked_file_name(id.clone()).is_ok() && id != SHARED && (is_installed(id) || paths.instance_dir(id).is_dir()) && !instances::is_build(paths, id)
    };
    for world in entries(&shared.join("saves"))? {
        if let Some(version) = world_version(&world).filter(|id| id != heir && has_place(id)) {
            move_world(&world, &paths.instance_dir(&version))?;
        }
    }

    let target = paths.instance_dir(heir);
    if !target.exists() {
        return std::fs::rename(&shared, &target).at(&shared);
    }
    for world in entries(&shared.join("saves"))? {
        move_world(&world, &target)?;
    }
    move_missing(&shared, &target)?;
    // Остались только тёзки. Моды и настройки модов из двух папок не смешиваем, а служебные файлы больше не нужны.
    let only_service = entries(&shared)?.iter().all(|path| path.file_name().and_then(|n| n.to_str()).is_some_and(|n| SERVICE_FILES.contains(&n)));
    if shared.is_dir() && only_service {
        to_trash(&shared).at(&shared)?;
    }
    Ok(())
}

fn entries(dir: &Path) -> Result<Vec<PathBuf>> {
    match std::fs::read_dir(dir) {
        Ok(list) => list.map(|entry| entry.map(|e| e.path()).at(dir)).collect(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(err).at(dir),
    }
}

/// Переносит то, чего в `to` ещё нет. Опустевшие папки убирает, тёзок оставляет на месте.
fn move_missing(from: &Path, to: &Path) -> Result<()> {
    if !to.exists() {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).at(parent)?;
        }
        return std::fs::rename(from, to).at(from);
    }
    for path in entries(from)? {
        let target = to.join(path.file_name().unwrap_or_default());
        if !target.exists() {
            std::fs::rename(&path, &target).at(&path)?;
        } else if path.is_dir() {
            let _ = std::fs::remove_dir(&path); // только если пустая
        }
    }
    let _ = std::fs::remove_dir(from);
    Ok(())
}

/// Мир с занятым именем получает номер: «Мир (2)».
fn move_world(world: &Path, game_dir: &Path) -> Result<()> {
    let saves = game_dir.join("saves");
    std::fs::create_dir_all(&saves).at(&saves)?;
    let name = world.file_name().unwrap_or_default().to_string_lossy();
    let mut target = saves.join(name.as_ref());
    let mut n = 2;
    while target.exists() {
        target = saves.join(format!("{name} ({n})"));
        n += 1;
    }
    std::fs::rename(world, &target).at(world)
}

/// Версия, в которой мир открывали последней. Её пишут все версии с 1.9: `Data.Version.Name` в `level.dat`.
fn world_version(world: &Path) -> Option<String> {
    let mut data = Vec::new();
    let file = std::fs::File::open(world.join("level.dat")).ok()?;
    flate2::read::GzDecoder::new(file).take(16 * 1024 * 1024).read_to_end(&mut data).ok()?;
    // Полный разбор NBT не нужен: ищем раздел `Version`, а в нём строку `Name` (тип, длина имени, имя, длина, текст).
    let start = find(&data, b"\x0a\x00\x07Version")?;
    let rest = &data[start..];
    let rest = &rest[find(rest, b"\x08\x00\x04Name")?..];
    let length = u16::from_be_bytes([*rest.first()?, *rest.get(1)?]) as usize;
    String::from_utf8(rest.get(2..2 + length)?.to_vec()).ok()
}

/// Место сразу после `what`.
fn find(data: &[u8], what: &[u8]) -> Option<usize> {
    data.windows(what.len()).position(|part| part == what).map(|at| at + what.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    fn write(path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn world(dir: PathBuf, version: Option<&str>) {
        let mut data = b"\x0a\x00\x00\x0a\x00\x04Data\x08\x00\x09LevelName\x00\x01x".to_vec();
        if let Some(version) = version {
            data.extend(b"\x0a\x00\x07Version\x03\x00\x02Id\x00\x00\x00\x01\x08\x00\x04Name");
            data.extend((version.len() as u16).to_be_bytes());
            data.extend(version.as_bytes());
            data.extend(b"\x01\x00\x08Snapshot\x00\x00");
        }
        data.extend(b"\x00\x00");
        fs::create_dir_all(&dir).unwrap();
        let mut gz = flate2::write::GzEncoder::new(fs::File::create(dir.join("level.dat")).unwrap(), flate2::Compression::fast());
        gz.write_all(&data).unwrap();
        gz.finish().unwrap();
    }

    fn names(dir: PathBuf) -> Vec<String> {
        let mut names: Vec<_> = entries(&dir).unwrap().iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|id| id.to_string()).collect()
    }

    fn no_trash(dir: &Path) -> std::io::Result<()> {
        panic!("{} must stay", dir.display())
    }

    #[test]
    fn worlds_go_to_their_versions_and_the_rest_to_the_last_played() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let shared = paths.instance_dir(SHARED);
        world(shared.join("saves/New"), Some("1.21.4"));
        world(shared.join("saves/Middle"), Some("1.12.2"));
        world(shared.join("saves/Removed"), Some("1.16.5"));
        world(shared.join("saves/Ancient"), None);
        write(shared.join("saves/Broken/level.dat"), "not gzip");
        world(shared.join("saves/Evil"), Some("../../out"));
        write(shared.join("mods/a.jar"), "mod");
        write(shared.join("options.txt"), "fov:1");

        let (recent, installed) = (ids(&["1.8", "1.21.4", "1.12.2"]), ids(&["1.12.2", "1.21.4"]));
        separate(&paths, &recent, &installed, no_trash).unwrap();
        assert_eq!(names(paths.instances()), ["1.12.2", "1.21.4"]);
        assert_eq!(names(paths.instance_dir("1.12.2").join("saves")), ["Middle"]);
        assert_eq!(names(paths.instance_dir("1.21.4").join("saves")), ["Ancient", "Broken", "Evil", "New", "Removed"]);
        assert_eq!(names(paths.instance_dir("1.21.4")), ["mods", "options.txt", "saves"]);
        separate(&paths, &recent, &installed, no_trash).unwrap();
        assert_eq!(names(paths.instances()), ["1.12.2", "1.21.4"], "the second start changes nothing");
    }

    #[test]
    fn separate_folders_move_whole_and_nothing_is_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let (shared, own) = (paths.instance_dir(SHARED), paths.games().join("1.21.4"));
        world(own.join("saves/World"), Some("1.21.4"));
        write(own.join("options.txt"), "own");
        write(own.join("mods/own.jar"), "own");
        world(shared.join("saves/World"), Some("1.21.4"));
        write(shared.join("options.txt"), "shared");
        write(shared.join("mods/shared.jar"), "shared");
        write(shared.join("servers.dat"), "servers");
        fs::create_dir_all(shared.join("resourcepacks")).unwrap();

        separate(&paths, &ids(&["1.21.4"]), &[], no_trash).unwrap();
        let target = paths.instance_dir("1.21.4");
        assert!(!paths.games().exists());
        assert_eq!(names(target.join("saves")), ["World", "World (2)"]);
        assert_eq!(names(target.join("mods")), ["own.jar"], "mods of two folders are not mixed");
        assert_eq!(fs::read_to_string(target.join("options.txt")).unwrap(), "own");
        assert!(target.join("servers.dat").is_file());
        assert_eq!(names(shared.clone()), ["mods", "options.txt"]);
        assert!(shared.join("mods/shared.jar").is_file());
    }

    #[test]
    fn shared_folder_with_service_files_only_goes_to_the_trash() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        for home in [paths.instance_dir(SHARED), paths.games().join("26.4.1")] {
            for empty in ["downloads", "resourcepacks", "saves"] {
                fs::create_dir_all(home.join(empty)).unwrap();
            }
            write(home.join("logs/latest.log"), "x");
            write(home.join("options.txt"), "x");
        }
        let bin = dir.path().join("bin");
        separate(&paths, &ids(&["26.4.1"]), &[], |dir| fs::rename(dir, &bin)).unwrap();
        assert_eq!(names(paths.instances()), ["26.4.1"]);
        assert_eq!(names(bin), ["logs", "options.txt"]);
    }

    #[test]
    fn builds_are_not_touched_and_unknown_owner_waits() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let build = instances::create(&paths, "25w03a", "1.21.4", None, None).unwrap();
        world(paths.instance_dir(SHARED).join("saves/Snapshot"), Some(&build.id));
        separate(&paths, &[], &[], no_trash).unwrap();
        assert!(paths.instance_dir(SHARED).join("saves/Snapshot").is_dir(), "no version to give it to yet");
        separate(&paths, &[], &ids(&["1.21.4"]), no_trash).unwrap();
        assert!(paths.instance_dir("1.21.4").join("saves/Snapshot").is_dir());
        assert_eq!(names(paths.instance_dir(&build.id)), ["asymptote-instance.json"]);
    }

    #[cfg(windows)]
    #[test]
    fn running_game_postpones_the_move() {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::new(dir.path());
        let shared = paths.instance_dir(SHARED);
        world(shared.join("saves/World"), Some("1.21.4"));
        let busy = fs::File::open(shared.join("saves/World/level.dat")).unwrap();
        assert!(separate(&paths, &ids(&["1.21.4"]), &[], no_trash).is_err());
        assert!(shared.join("saves/World/level.dat").is_file());
        drop(busy);
        separate(&paths, &ids(&["1.21.4"]), &[], no_trash).unwrap();
        assert!(paths.instance_dir("1.21.4").join("saves/World/level.dat").is_file());
    }
}
