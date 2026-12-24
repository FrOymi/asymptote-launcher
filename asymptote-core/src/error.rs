//! Единый тип ошибок ядра.
//!
//! Раньше везде был `Box<dyn std::error::Error>`: он удобен в прототипе, но фронтенд не может
//! отличить «нет сети» от «не найдена Java». Здесь у каждой ситуации свой вариант, а
//! `Serialize` отдаёт на фронт пару `{ kind, message }` — `kind` стабильный (для логики и
//! локализации), `message` — текст для логов.

use std::path::{Path, PathBuf};

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

pub type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Ошибка ввода-вывода с указанием файла (создаётся через `.at(путь)`, см. `IoContext`).
    #[error("I/O error at {}: {source}", path.display())]
    IoAt { path: PathBuf, source: std::io::Error },

    #[error("network error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("could not determine the system data directory")]
    NoDataDir,

    #[error("version '{0}' was not found")]
    VersionNotFound(String),

    #[error("invalid version manifest: {0}")]
    InvalidManifest(String),

    #[error("not supported yet: {0}")]
    Unsupported(String),

    #[error("failed to download {name}: {reason}")]
    DownloadFailed { name: String, reason: String },

    #[error("integrity check failed: {0}")]
    Integrity(String),

    #[error("Java {required_major} was not found: install it or set the path in the settings")]
    JavaNotFound { required_major: u32 },

    #[error("Mojang does not provide Java runtime '{component}' for platform '{platform}'")]
    JavaRuntimeUnavailable { component: String, platform: String },

    /// Имя сборки, id версии и т.п. не годится (пустое, с `/`, с `..`).
    #[error("invalid name: '{0}'")]
    InvalidName(String),

    #[error("instance '{0}' was not found")]
    InstanceNotFound(String),

    /// Forge или NeoForge не смог собрать свои файлы.
    #[error("mod loader installation failed at {step}: {reason}")]
    LoaderFailed { step: String, reason: String },

    /// Файл не похож ни на мод, ни на ресурспак, ни на шейдеры.
    #[error("'{0}' is not a mod, a resource pack or a shader pack")]
    UnsupportedContent(String),

    #[error("mods need a build with a mod loader")]
    ModsNeedLoader,

    /// У проекта нет файла для этой версии игры и загрузчика.
    #[error("project '{0}' has no suitable file")]
    NothingSuitable(String),

    #[error("invalid modpack: {0}")]
    BrokenModpack(String),

    #[error("Microsoft sign-in failed: {0}")]
    Auth(AuthFailure),

    #[error("operation cancelled")]
    Cancelled,
}

/// Почему не удалось войти. Каждый случай требует от пользователя своего действия, поэтому у каждого свой `kind`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthFailure {
    #[error("the launcher has no Microsoft application id")]
    NotConfigured,
    #[error("the Microsoft application is not approved for Minecraft services")]
    AppNotApproved,
    /// В портале Azure не разрешён вход по коду («Allow public client flows») или id приложения неверный.
    #[error("Microsoft rejected the application settings: {0}")]
    AppMisconfigured(String),
    #[error("the user declined the request")]
    Declined,
    #[error("the sign-in code has expired")]
    CodeExpired,
    /// Refresh-токен отозван или устарел: нужен новый вход.
    #[error("the saved session is no longer valid")]
    SessionExpired,
    #[error("the account has no Xbox profile")]
    NoXboxProfile,
    #[error("Xbox Live is not available in the account's region")]
    RegionBlocked,
    #[error("the account belongs to a child and must be added to a family")]
    ChildAccount,
    #[error("the account needs age verification")]
    AgeVerification,
    #[error("the account does not own Minecraft: Java Edition")]
    NoMinecraft,
    #[error("{0}")]
    Other(String),
}

impl AuthFailure {
    fn kind(&self) -> &'static str {
        match self {
            AuthFailure::NotConfigured => "auth_not_configured",
            AuthFailure::AppNotApproved => "auth_app_not_approved",
            AuthFailure::AppMisconfigured(_) => "auth_app_misconfigured",
            AuthFailure::Declined => "auth_declined",
            AuthFailure::CodeExpired => "auth_code_expired",
            AuthFailure::SessionExpired => "auth_session_expired",
            AuthFailure::NoXboxProfile => "auth_no_xbox_profile",
            AuthFailure::RegionBlocked => "auth_region_blocked",
            AuthFailure::ChildAccount => "auth_child_account",
            AuthFailure::AgeVerification => "auth_age_verification",
            AuthFailure::NoMinecraft => "auth_no_minecraft",
            AuthFailure::Other(_) => "auth_failed",
        }
    }
}

impl CoreError {
    /// Стабильный машинный идентификатор ошибки для фронтенда.
    pub fn kind(&self) -> &'static str {
        match self {
            CoreError::Io(_) | CoreError::IoAt { .. } => "io",
            CoreError::Http(_) => "network",
            CoreError::Json(_) => "json",
            CoreError::Zip(_) => "archive",
            CoreError::NoDataDir => "no_data_dir",
            CoreError::VersionNotFound(_) => "version_not_found",
            CoreError::InvalidManifest(_) => "invalid_manifest",
            CoreError::Unsupported(_) => "unsupported",
            CoreError::DownloadFailed { .. } => "download_failed",
            CoreError::Integrity(_) => "integrity",
            CoreError::JavaNotFound { .. } => "java_not_found",
            CoreError::JavaRuntimeUnavailable { .. } => "java_runtime_unavailable",
            CoreError::InvalidName(_) => "invalid_name",
            CoreError::InstanceNotFound(_) => "instance_not_found",
            CoreError::LoaderFailed { .. } => "loader_failed",
            CoreError::UnsupportedContent(_) => "unsupported_content",
            CoreError::ModsNeedLoader => "mods_need_loader",
            CoreError::NothingSuitable(_) => "nothing_suitable",
            CoreError::BrokenModpack(_) => "broken_modpack",
            CoreError::Auth(failure) => failure.kind(),
            CoreError::Cancelled => "cancelled",
        }
    }
}

impl Serialize for CoreError {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("CoreError", 2)?;
        state.serialize_field("kind", self.kind())?;
        state.serialize_field("message", &self.to_string())?;
        state.end()
    }
}

/// Дописывает к ошибке ввода-вывода путь к файлу:
/// `std::fs::read(&p).at(&p)?` вместо голого `?`, который даёт «No such file or directory» без имени файла.
pub trait IoContext<T> {
    fn at(self, path: impl AsRef<Path>) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn at(self, path: impl AsRef<Path>) -> Result<T> {
        self.map_err(|source| CoreError::IoAt { path: path.as_ref().to_path_buf(), source })
    }
}
