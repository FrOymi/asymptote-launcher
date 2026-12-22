//! Версии до 1.6 хранят миры в `%APPDATA%\.minecraft`, даже если им передать `--gameDir` (так ведёт себя 1.5.2).
//! Чтобы они не заводили чужую папку и видели миры своей сборки, при запуске подменяем `APPDATA` на служебную папку,
//! где `.minecraft` — ссылка на настоящую игровую папку. Нужно только на Windows.

use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};

use crate::error::{IoContext, Result};
use crate::mojang::resolve::ResolvedVersion;
use crate::paths::LauncherPaths;

/// Переменные окружения для запуска. Для современных версий и других систем список пуст.
pub fn environment(paths: &LauncherPaths, version: &ResolvedVersion, game_dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    if !cfg!(windows) || !version.main_class.starts_with("net.minecraft.launchwrapper.") {
        return Ok(Vec::new());
    }
    // Одна версия может идти сразу в двух сборках, поэтому у каждой игровой папки своя ссылка.
    let key = hex::encode(Sha1::digest(game_dir.to_string_lossy().as_bytes()));
    let home = paths.version_dir(&version.id).join("home").join(&key[..12]);
    std::fs::create_dir_all(&home).at(&home)?;
    let home = match link(&home.join(".minecraft"), game_dir) {
        Ok(()) => home,
        Err(err) => {
            // На FAT32 и exFAT ссылок нет: тогда `.minecraft` окажется внутри игровой папки, но не в AppData.
            tracing::warn!(%err, "cannot link the game folder");
            game_dir.to_path_buf()
        }
    };
    Ok(vec![("APPDATA".to_string(), home)])
}

#[cfg(windows)]
fn link(link: &Path, target: &Path) -> std::io::Result<()> {
    if link.symlink_metadata().is_ok() {
        if junction::get_target(link).is_ok_and(|current| current == target) {
            return Ok(());
        }
        // Удаляет только саму ссылку; обычную непустую папку этот вызов не тронет.
        std::fs::remove_dir(link)?;
    }
    junction::create(target, link)
}

#[cfg(not(windows))]
fn link(_link: &Path, _target: &Path) -> std::io::Result<()> {
    Ok(())
}
