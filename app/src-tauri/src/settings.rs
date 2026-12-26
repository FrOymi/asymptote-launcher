//! Настройки лаунчера. Всегда лежат в папке лаунчера, даже если для игры выбрана другая: путь к ней — одна из настроек.
//!
//! Новое поле: добавить сюда, в `Default` и в `src/lib/types.ts`. Старые файлы настроек продолжат читаться
//! благодаря `#[serde(default)]`.

use std::collections::HashMap;
use std::path::PathBuf;

use asymptote_core::{LaunchSettings, Resolution};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Offline,
    Online,
}

/// Язык лаунчера. Тексты лежат в `src/lib/texts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    Ru,
    En,
}

impl Language {
    /// Язык системы, а если перевода на него нет — английский.
    pub fn system() -> Self {
        Self::from_locale(&sys_locale::get_locale().unwrap_or_default())
    }

    fn from_locale(locale: &str) -> Self {
        match locale.split(['-', '_']).next() {
            Some(language) if language.eq_ignore_ascii_case("ru") => Self::Ru,
            _ => Self::En,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AfterLaunch {
    Keep,
    Hide,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VersionFilter {
    pub release: bool,
    pub snapshot: bool,
    pub old_beta: bool,
    pub old_alpha: bool,
}

impl Default for VersionFilter {
    fn default() -> Self {
        Self { release: true, snapshot: false, old_beta: false, old_alpha: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Palette {
    pub bg: String,
    pub ink: String,
    pub accent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Theme {
    /// Готовая тема; `None` — цвета подобраны вручную.
    pub preset: Option<String>,
    pub offline: Palette,
    pub online: Palette,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// `None` — язык системы.
    pub language: Option<Language>,
    pub mode: Mode,
    pub nick: String,
    /// Что выбрано в списке слева: `v:<версия>` или `b:<сборка>`.
    pub last_target: Option<String>,
    /// Когда что запускали последний раз (секунды с 1970 года).
    pub last_played: HashMap<String, u64>,
    pub filter: VersionFilter,

    /// `None` — столько, сколько советует лаунчер.
    pub max_memory_mb: Option<u32>,
    pub resolution: Option<Resolution>,
    pub java_path: Option<PathBuf>,
    pub jvm_args: String,
    pub after_launch: AfterLaunch,

    /// Все анимации лаунчера; выключают на слабых компьютерах. Раньше поле называлось `liveBackground` и отвечало только за фон.
    #[serde(alias = "liveBackground")]
    pub animations: bool,
    /// Заставка при запуске, если анимации включены.
    pub intro_animation: bool,
    /// `None` — цвета по умолчанию (`src/design/themes.ts`).
    pub theme: Option<Theme>,

    /// Предлагать новую версию лаунчера при запуске. Кнопка в настройках появляется в любом случае.
    pub update_reminders: bool,

    /// `None` — папка по умолчанию.
    pub data_dir: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: None,
            mode: Mode::Offline,
            nick: String::new(),
            last_target: None,
            last_played: HashMap::new(),
            filter: VersionFilter::default(),
            max_memory_mb: None,
            resolution: None,
            java_path: None,
            jvm_args: String::new(),
            after_launch: AfterLaunch::Hide,
            animations: true,
            intro_animation: true,
            theme: None,
            update_reminders: true,
            data_dir: None,
        }
    }
}

impl Settings {
    pub fn language(&self) -> Language {
        self.language.unwrap_or_else(Language::system)
    }

    /// Обычные версии от недавно запущенных к давним.
    pub fn recent_versions(&self) -> Vec<String> {
        let mut played: Vec<_> = self.last_played.iter().filter_map(|(key, time)| Some((*time, key.strip_prefix("v:")?))).collect();
        played.sort_unstable_by(|a, b| b.cmp(a));
        played.into_iter().map(|(_, id)| id.to_string()).collect()
    }

    /// Настройки запуска для ядра. `build_memory` — память конкретной сборки, если она задана.
    pub fn launch_settings(&self, build_memory: Option<u32>, total_memory_mb: u32) -> LaunchSettings {
        LaunchSettings {
            java_path: self.java_path.clone(),
            max_memory_mb: Some(build_memory.or(self.max_memory_mb).unwrap_or_else(|| recommended_memory(total_memory_mb))),
            extra_jvm_args: split_args(&self.jvm_args),
            resolution: self.resolution,
            ..LaunchSettings::default()
        }
    }
}

/// Половина памяти компьютера, но от 1 до 4 ГБ: больше обычной игре не нужно, а системе память пригодится.
pub fn recommended_memory(total_mb: u32) -> u32 {
    (total_mb / 2 / 512 * 512).clamp(1024, 4096)
}

/// Делит строку аргументов по пробелам, учитывая двойные кавычки: `-Dа="б в" -Xss2M`.
fn split_args(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use asymptote_core::store::read_json;

    #[test]
    fn unknown_languages_fall_back_to_english() {
        assert_eq!(["ru-RU", "ru", "ru_UA.UTF-8"].map(Language::from_locale), [Language::Ru; 3]);
        assert_eq!(["en-US", "de-DE", "uk-UA", "run", ""].map(Language::from_locale), [Language::En; 5]);
        let chosen = Settings { language: Some(Language::Ru), ..Settings::default() };
        assert_eq!(chosen.language(), Language::Ru);
        assert_eq!(serde_json::to_value(chosen).unwrap()["language"], "ru");
    }

    #[test]
    fn arguments_respect_quotes() {
        assert_eq!(split_args("  -Xss2M  -Dpath=\"C:\\Program Files\\x\" "), ["-Xss2M", "-Dpath=C:\\Program Files\\x"]);
        assert!(split_args("").is_empty());
    }

    #[test]
    fn recent_versions_go_first_and_builds_do_not_count() {
        let last_played = [("v:1.8", 5), ("b:magic", 99), ("v:1.21.4", 10)].map(|(key, time)| (key.to_string(), time)).into();
        assert_eq!(Settings { last_played, ..Settings::default() }.recent_versions(), ["1.21.4", "1.8"]);
    }

    #[test]
    fn memory_priority_is_build_then_settings_then_recommended() {
        let mut settings = Settings::default();
        assert_eq!(settings.launch_settings(None, 16384).max_memory_mb, Some(4096));
        assert_eq!(settings.launch_settings(None, 4096).max_memory_mb, Some(2048));
        settings.max_memory_mb = Some(3000);
        assert_eq!(settings.launch_settings(None, 16384).max_memory_mb, Some(3000));
        assert_eq!(settings.launch_settings(Some(8000), 16384).max_memory_mb, Some(8000));
    }

    #[test]
    fn first_start_is_offline_and_old_files_are_readable() {
        assert_eq!(Settings::default().mode, Mode::Offline);
        let path = std::env::temp_dir().join(format!("asymptote-settings-{}.json", std::process::id()));
        std::fs::write(&path, r#"{ "nick": "Steve", "liveBackground": false, "removedField": 1 }"#).unwrap();
        let settings: Settings = read_json(&path).unwrap().unwrap();
        assert_eq!(settings.nick, "Steve");
        assert!(settings.intro_animation && settings.update_reminders && !settings.animations);
        assert_eq!(settings.after_launch, AfterLaunch::Hide);
        std::fs::remove_file(path).unwrap();
    }
}
