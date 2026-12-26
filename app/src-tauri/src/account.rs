//! Аккаунт Microsoft на этом компьютере.
//!
//! Имя и UUID лежат в `account.json` (это не секрет, они нужны, чтобы сразу показать игрока).
//! Refresh-токен даёт доступ к аккаунту, поэтому хранится только в системном хранилище паролей.

use std::path::PathBuf;

use asymptote_core::store::{read_json, write_json};
use asymptote_core::{Account, AuthFailure, CoreError, MicrosoftSession, PlayerProfile};

use crate::error::AppResult;

/// У проверочного лаунчера своя запись, чтобы поддельный вход не затёр настоящий.
fn service() -> &'static str {
    if crate::config::test_home().or_else(crate::config::test_old_home).is_some() {
        "AsymptoteLauncher-test"
    } else {
        "AsymptoteLauncher"
    }
}

/// Windows ограничивает одну запись 2560 байтами, а токен бывает длиннее, поэтому режем его на части.
const CHUNK: usize = 2000;
const MAX_CHUNKS: usize = 8;

pub struct AccountStore {
    path: PathBuf,
}

impl AccountStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn profile(&self) -> Option<PlayerProfile> {
        read_json(&self.path).ok().flatten()
    }

    /// Сохраняет вход. `false` — система не дала сохранить токен, и после перезапуска придётся войти снова.
    pub async fn save(&self, session: &MicrosoftSession) -> AppResult<bool> {
        write_json(&self.path, &session.profile)?;
        let token = session.refresh_token.clone();
        Ok(match blocking(move || write_secret(&token)).await {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!(%err, "the system keychain is unavailable");
                false
            }
        })
    }

    pub async fn refresh_token(&self) -> Result<String, CoreError> {
        blocking(read_secret).await.map_err(|err| {
            tracing::warn!(%err, "no saved token");
            CoreError::Auth(AuthFailure::SessionExpired)
        })
    }

    pub async fn clear(&self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = blocking(|| {
            clear_secret();
            Ok(())
        })
        .await;
    }
}

/// Игрок известен, но связи с Microsoft нет: одиночная игра и миры доступны, серверы с проверкой — нет.
pub fn disconnected(profile: PlayerProfile) -> Account {
    Account { uuid: profile.uuid, user_type: "msa".into(), ..Account::offline(profile.name) }
}

async fn blocking<T: Send + 'static>(job: impl FnOnce() -> keyring::Result<T> + Send + 'static) -> keyring::Result<T> {
    tokio::task::spawn_blocking(job).await.unwrap_or(Err(keyring::Error::NoEntry))
}

fn entry(index: usize) -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(service(), &format!("microsoft-refresh-{index}"))
}

fn write_secret(token: &str) -> keyring::Result<()> {
    clear_secret(); // новый токен может занять меньше частей, чем старый
    let chunks: Vec<&[u8]> = token.as_bytes().chunks(CHUNK).collect();
    if chunks.len() > MAX_CHUNKS {
        return Err(keyring::Error::TooLong("token".into(), (CHUNK * MAX_CHUNKS) as u32));
    }
    for (index, chunk) in chunks.into_iter().enumerate() {
        entry(index)?.set_secret(chunk)?;
    }
    Ok(())
}

fn read_secret() -> keyring::Result<String> {
    let mut bytes = Vec::new();
    for index in 0..MAX_CHUNKS {
        match entry(index)?.get_secret() {
            Ok(chunk) => bytes.extend(chunk),
            Err(keyring::Error::NoEntry) if index > 0 => break,
            Err(err) => return Err(err),
        }
    }
    String::from_utf8(bytes).map_err(|err| keyring::Error::BadEncoding(err.into_bytes()))
}

/// Проходит по всем частям: если одна не удалилась или пропала, остальные не должны остаться.
pub fn clear_secret() {
    for index in 0..MAX_CHUNKS {
        match entry(index).and_then(|entry| entry.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(err) => tracing::warn!(index, %err, "cannot remove the saved token"),
        }
    }
}
