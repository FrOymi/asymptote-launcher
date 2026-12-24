//! «Сырые» модели `<version>.json`.
//!
//! Главный принцип: терпимость. Манифест 1.7.10, манифест 26.1 и манифест Forge/Fabric — три
//! разных набора полей, поэтому почти всё здесь `Option` или `#[serde(default)]`. Строгость
//! наступает уже после нормализации в `resolve.rs`, там и решаем, чего не хватает.

use std::collections::HashMap;

use serde::Deserialize;

use crate::mojang::rules::Rule;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawVersion {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,

    /// Для Fabric/Quilt/NeoForge: «возьми всё у этой версии и поверх примени моё».
    pub inherits_from: Option<String>,
    /// Старый Forge: использовать jar другой версии (`"jar": "1.7.10"`).
    pub jar: Option<String>,

    pub main_class: Option<String>,

    /// Старый формат (≤1.12): одна строка с аргументами игры.
    pub minecraft_arguments: Option<String>,
    /// Новый формат (1.13+).
    pub arguments: Option<RawArguments>,

    #[serde(default)]
    pub libraries: Vec<RawLibrary>,
    pub downloads: Option<RawDownloads>,
    pub asset_index: Option<AssetIndexInfo>,
    pub logging: Option<RawLogging>,
    pub java_version: Option<JavaVersionInfo>,
}

// ---- аргументы ----

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawArguments {
    #[serde(default)]
    pub game: Vec<Argument>,
    #[serde(default)]
    pub jvm: Vec<Argument>,
    #[serde(default, rename = "default-user-jvm")]
    pub default_user_jvm: Vec<Argument>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Argument {
    Plain(String),
    Conditional {
        #[serde(default)]
        rules: Vec<Rule>,
        value: ArgumentValue,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ArgumentValue {
    Single(String),
    Multiple(Vec<String>),
}

// ---- загрузки ----

/// Файл для скачивания. `url` бывает пустым (Forge кладёт такие библиотеки сам).
#[derive(Debug, Clone, Deserialize)]
pub struct RawArtifact {
    pub path: Option<String>,
    #[serde(default)]
    pub url: String,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawDownloads {
    pub client: Option<RawArtifact>,
    /// Таблица имён Mojang: по ней Forge и NeoForge собирают свои файлы.
    pub client_mappings: Option<RawArtifact>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawLibrary {
    /// Maven-координаты: `group:artifact:version[:classifier][@ext]`.
    pub name: String,
    pub downloads: Option<RawLibraryDownloads>,
    /// База Maven-репозитория для библиотек без блока `downloads` (так делают Fabric и старый Forge).
    pub url: Option<String>,
    /// Проверка для библиотек без блока `downloads`.
    pub sha1: Option<String>,
    pub size: Option<u64>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// Старый формат нативок: `{"windows": "natives-windows"}`.
    pub natives: Option<HashMap<String, String>>,
    pub extract: Option<RawExtract>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawLibraryDownloads {
    pub artifact: Option<RawArtifact>,
    pub classifiers: Option<HashMap<String, RawArtifact>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawExtract {
    #[serde(default)]
    pub exclude: Vec<String>,
}

// ---- ассеты, логирование, Java ----

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetIndexInfo {
    pub id: String,
    pub sha1: String,
    pub size: u64,
    pub url: String,
    pub total_size: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawLogging {
    pub client: Option<RawLoggingClient>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawLoggingClient {
    pub argument: String,
    pub file: RawLoggingFile,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawLoggingFile {
    pub id: String,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaVersionInfo {
    #[serde(default)]
    pub component: String,
    pub major_version: u32,
}
