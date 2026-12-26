//! Обновление самого лаунчера. Новую версию ищем в релизах GitHub: адрес и открытый ключ — в `tauri.conf.json`,
//! файлы релиза собирает `npm run setup`. Ставится только файл с подписью автора, сделанной для этой версии.

use std::path::Path;
use std::time::Duration;

use tauri::AppHandle;
use tauri_plugin_updater::{Error, Update, UpdaterExt};

use crate::error::{AppError, AppResult};
use crate::settings::Language;
use crate::{config, folders, uninstall};

/// Скачанный установщик живёт в папке лаунчера до следующего запуска.
pub const DIR: &str = "update";
const FILE: &str = "Asymptote-setup.exe";

fn failed(err: Error) -> AppError {
    let kind = match err {
        Error::Reqwest(_) | Error::Network(_) | Error::ReleaseNotFound => "network",
        _ => "integrity",
    };
    AppError::new(kind, err.to_string())
}

/// Есть ли версия новее. `None` и тогда, когда обновлять нечего: программа запущена без установки или ключа ещё нет.
pub async fn check(app: &AppHandle) -> AppResult<Option<Update>> {
    let mut builder = app.updater_builder();
    if let Some((server, key)) = config::update_server() {
        builder = builder.pubkey(key).endpoints(vec![server]).map_err(failed)?;
    } else {
        let key = app.config().plugins.0.get("updater").and_then(|updater| updater["pubkey"].as_str()).unwrap_or_default();
        if !cfg!(windows) || key.is_empty() || folders::installed_dir(std::env::current_exe().ok()).is_none() {
            return Ok(None);
        }
    }
    // Общий срок не ставим: он действовал бы и на саму загрузку.
    let updater = builder
        .configure_client(|client| client.connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30)))
        .build()
        .map_err(failed)?;
    updater.check().await.map_err(failed)
}

/// Скачивает установщик и сверяет подпись. `progress` получает, сколько байт уже есть и сколько всего.
pub async fn download(update: &Update, progress: impl Fn(u64, u64)) -> AppResult<Vec<u8>> {
    let mut done = 0;
    let chunk = |size: usize, total: Option<u64>| {
        done += size as u64;
        progress(done, total.unwrap_or(0));
    };
    update.download(chunk, || {}).await.map_err(failed)
}

/// Открывает наше окно установщика: оно дождётся закрытия лаунчера, поставит новую версию и откроет её.
/// Сразу после этого лаунчер должен закрыться.
pub fn launch(home: &Path, installer: &[u8], language: Language) -> AppResult<()> {
    let dir = home.join(DIR);
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(FILE);
    std::fs::write(&file, installer)?;
    std::process::Command::new(file).args(["--update", if language == Language::Ru { "ru" } else { "en" }]).spawn()?;
    Ok(())
}

/// Убирает установщик прошлого обновления. Он закрывается чуть позже, чем открывает лаунчер, поэтому ждём в стороне.
pub fn clean(home: &Path) {
    let dir = home.join(DIR);
    if dir.exists() {
        std::thread::spawn(move || uninstall::delete_dir(&dir));
    }
}
