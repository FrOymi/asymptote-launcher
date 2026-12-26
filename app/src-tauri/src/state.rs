//! Состояние приложения: одно на всё время работы, команды получают его через `State<AppState>`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use asymptote_core::store::{read_json, write_json};
use asymptote_core::{
    Account, AuthEndpoints, CancellationToken, Core, CoreError, DeviceCode, GameId, GameManager, LauncherPaths, MicrosoftSession,
};

use crate::account::{disconnected, AccountStore};
use crate::config;
use crate::error::{AppError, AppResult};
use crate::settings::{Mode, Settings};

/// Ключ задачи «починить лаунчер» (остальные ключи — `v:<версия>` и `b:<сборка>`).
pub const REPAIR_JOB: &str = "launcher";
/// Ключ задачи «обновить лаунчер».
pub const UPDATE_JOB: &str = "update";

pub struct AppState {
    /// Меняется целиком, когда пользователь выбирает другую папку.
    core: RwLock<Arc<Core>>,
    settings: Mutex<Settings>,
    settings_path: PathBuf,
    default_data_dir: PathBuf,
    pub games: GameManager,
    /// Идущие загрузки: что ставится → как отменить.
    pub jobs: Mutex<HashMap<String, CancellationToken>>,
    /// Идущие игры и что в них запущено (ключ, как у загрузок).
    pub running: Mutex<HashMap<GameId, String>>,
    pub accounts: AccountStore,
    pub session: tokio::sync::Mutex<Option<MicrosoftSession>>,
    pub login: Mutex<Option<PendingLogin>>,
    /// Найденная новая версия лаунчера.
    pub update: Mutex<Option<tauri_plugin_updater::Update>>,
    pub total_memory_mb: u32,
}

/// Замок, который не ломается, если другой поток запаниковал.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Начатый вход. Новый вход отменяет прежний.
#[derive(Clone)]
pub struct PendingLogin {
    pub cancel: CancellationToken,
    /// `None`, если входят через окно.
    pub code: Option<DeviceCode>,
}

impl AppState {
    pub fn begin_login(&self, code: Option<DeviceCode>) -> CancellationToken {
        let cancel = CancellationToken::new();
        let previous = lock(&self.login).replace(PendingLogin { cancel: cancel.clone(), code });
        if let Some(previous) = previous {
            previous.cancel.cancel();
        }
        cancel
    }

    /// `home` — папка лаунчера: здесь настройки и, если не выбрана другая, сама игра.
    pub fn load(home: PathBuf) -> AppResult<Self> {
        let settings_path = home.join("settings.json");
        let mut settings: Settings = read_json(&settings_path)?.unwrap_or_default();
        let accounts = AccountStore::new(home.join("account.json"));
        // Кто вошёл в аккаунт, начинает в онлайне, даже если в прошлый раз закончил в офлайне. Остальные — в офлайне.
        settings.mode = if accounts.profile().is_some() { Mode::Online } else { Mode::Offline };
        let data_dir = settings.data_dir.clone().unwrap_or_else(|| home.clone());

        let mut system = sysinfo::System::new();
        system.refresh_memory();
        Ok(Self {
            core: RwLock::new(Arc::new(make_core(data_dir, &settings)?)),
            settings: Mutex::new(settings),
            settings_path,
            accounts,
            default_data_dir: home,
            games: GameManager::new(),
            jobs: Mutex::default(),
            running: Mutex::default(),
            session: tokio::sync::Mutex::new(None),
            login: Mutex::default(),
            update: Mutex::default(),
            total_memory_mb: (system.total_memory() / 1024 / 1024) as u32,
        })
    }

    /// Папка лаунчера: здесь настройки и кэш окна, даже если игра лежит в другой.
    pub fn home(&self) -> &Path {
        &self.default_data_dir
    }

    pub fn core(&self) -> Arc<Core> {
        Arc::clone(&self.core.read().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    pub fn update_settings(&self, change: impl FnOnce(&mut Settings)) -> AppResult<Settings> {
        let mut settings = lock(&self.settings);
        change(&mut settings);
        write_json(&self.settings_path, &*settings)?;
        Ok(settings.clone())
    }

    /// Переключает папку данных. Файлы не переносятся: старая папка остаётся как была.
    pub fn set_data_dir(&self, dir: Option<PathBuf>) -> AppResult<Settings> {
        // Замок держим до конца: загрузка не должна начаться в старой папке, пока меняется ядро.
        let jobs = lock(&self.jobs);
        if !jobs.is_empty() || !lock(&self.running).is_empty() {
            return Err(AppError::busy("a download or a game is in progress"));
        }
        let target = dir.clone().unwrap_or_else(|| self.default_data_dir.clone());
        // Проверяем, что туда можно писать, до переключения, а не при первой загрузке.
        std::fs::create_dir_all(&target)?;
        let probe = target.join(".asymptote-write-test");
        std::fs::write(&probe, b"")?;
        let _ = std::fs::remove_file(probe);

        *self.core.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(make_core(target, &self.settings())?);
        self.update_settings(|s| s.data_dir = dir)
    }

    /// Аккаунт для запуска в текущем режиме. Второе значение — `true`, если Microsoft недоступен
    /// и игра запустится без доступа к серверам с проверкой.
    pub async fn account(&self) -> AppResult<(Account, bool)> {
        let settings = self.settings();
        if settings.mode == Mode::Offline {
            if !asymptote_core::is_valid_username(&settings.nick) {
                return Err(AppError::new("invalid_nick", settings.nick));
            }
            return Ok((Account::offline(settings.nick), false));
        }

        let mut session = self.session.lock().await;
        if let Some(session) = session.as_ref().filter(|s| s.is_fresh()) {
            return Ok((session.account(), false));
        }
        let profile = self.accounts.profile().ok_or_else(|| AppError::new("auth_session_expired", "no account"))?;
        // Токен в памяти новее сохранённого, если система не дала его сохранить.
        let token = match session.as_ref() {
            Some(session) => session.refresh_token.clone(),
            None => self.accounts.refresh_token().await?,
        };
        match self.core().microsoft_auth(config::ms_client_id())?.refresh(&token).await {
            Ok(fresh) => {
                self.accounts.save(&fresh).await?;
                let account = fresh.account();
                *session = Some(fresh);
                Ok((account, false))
            }
            Err(CoreError::Http(err)) => {
                tracing::warn!(%err, "Microsoft is unreachable, starting without a token");
                Ok((disconnected(profile), true))
            }
            Err(err) => Err(err.into()),
        }
    }
}

fn make_core(data_dir: PathBuf, settings: &Settings) -> AppResult<Core> {
    let core = Core::new(LauncherPaths::new(data_dir))?;
    // Не вышло (например, игра ещё идёт) — попробуем при следующем запуске, а лаунчер должен открыться.
    if let Err(err) = core.separate_folders(&settings.recent_versions(), |dir| trash::delete(dir).map_err(std::io::Error::other)) {
        tracing::warn!(%err, "cannot give every version its own folder yet");
    }
    Ok(match config::dev_server() {
        Some(base) => core
            .with_manifest_url(format!("{base}/version_manifest_v2.json"))
            .with_runtime_index_url(format!("{base}/rt/all.json"))
            .with_resources_url(format!("{base}/res"))
            .with_auth_endpoints(AuthEndpoints {
                oauth: format!("{base}/oauth"),
                xbox_live: format!("{base}/xbl"),
                xsts: format!("{base}/xsts"),
                minecraft: format!("{base}/mc"),
            }),
        None => core,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_in_player_starts_online_and_others_offline() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        let mode = || AppState::load(home.clone()).unwrap().settings().mode;
        assert_eq!(mode(), Mode::Offline, "the first start");

        // Вошёл, а потом вернулся в офлайн: следующий запуск всё равно онлайн.
        std::fs::write(home.join("account.json"), r#"{ "uuid": "0", "name": "Steve" }"#).unwrap();
        std::fs::write(home.join("settings.json"), r#"{ "mode": "offline" }"#).unwrap();
        assert_eq!(mode(), Mode::Online);

        // Аккаунта больше нет, а в настройках остался онлайн.
        std::fs::remove_file(home.join("account.json")).unwrap();
        std::fs::write(home.join("settings.json"), r#"{ "mode": "online" }"#).unwrap();
        assert_eq!(mode(), Mode::Offline);
    }
}
