//! Тексты окна на двух языках. Язык берём у Windows, а если перевода нет, показываем английский.
//! Окно удаления рисует NSIS, его тексты — в app/src-tauri/installer/*.nsh.

use std::sync::OnceLock;

use windows::Win32::Globalization::GetUserDefaultUILanguage;

use crate::install::Fault;

pub struct Texts {
    pub window: &'static str,
    pub pick_folder: &'static str,

    pub install: &'static str,
    pub update: &'static str,
    pub reinstall: &'static str,
    pub installing: &'static str,
    pub retry: &'static str,
    pub launch: &'static str,

    /// `{old}` и `{new}` — версии
    pub upgrade: &'static str,
    pub about: &'static str,
    pub installed: &'static str,
    pub done: &'static str,

    pub one_folder: &'static str,
    pub change: &'static str,
    pub desktop: &'static str,
    pub kept: &'static str,

    pub working: (&'static str, &'static str),
    pub webview: (&'static str, &'static str),
    pub ready: &'static str,
    pub both_shortcuts: &'static str,
    pub menu_shortcut: &'static str,

    running: (&'static str, &'static str),
    folder: (&'static str, &'static str),
    no_webview: (&'static str, &'static str),
    space: (&'static str, &'static str),
    broken: (&'static str, &'static str),
}

pub static RU: Texts = Texts {
    window: "Установка Asymptote",
    pick_folder: "Куда установить Asymptote",
    install: "Установить",
    update: "Обновить",
    reinstall: "Переустановить",
    installing: "Установка",
    retry: "Повторить",
    launch: "Запустить",
    upgrade: "Стоит версия {old}, поставим {new}",
    about: "Лаунчер Minecraft, версия {new}",
    installed: "Asymptote {new} на вашем компьютере",
    done: "Готово",
    one_folder: "Лаунчер и игра будут в одной папке",
    change: "Изменить",
    desktop: "Ярлык на рабочем столе",
    kept: "Миры, моды и настройки останутся",
    working: ("Ставим лаунчер", "Это займёт несколько секунд"),
    webview: ("Скачиваем WebView2", "Компонент Windows, нужен один раз"),
    ready: "Можно играть",
    both_shortcuts: "Ярлыки: рабочий стол и меню «Пуск»",
    menu_shortcut: "Ярлык в меню «Пуск»",
    running: ("Asymptote сейчас открыт", "Закройте лаунчер и нажмите «Повторить»."),
    folder: ("В эту папку нельзя записать", "Выберите другую папку."),
    no_webview: ("Не скачался компонент WebView2", "Проверьте интернет и нажмите «Повторить»."),
    space: ("На диске не хватает места", "Освободите место или смените папку."),
    broken: ("Установка не удалась", "Повторите или скачайте установщик заново."),
};

pub static EN: Texts = Texts {
    window: "Asymptote Setup",
    pick_folder: "Where to install Asymptote",
    install: "Install",
    update: "Update",
    reinstall: "Reinstall",
    installing: "Installing",
    retry: "Try again",
    launch: "Launch",
    upgrade: "You have version {old}, this will install {new}",
    about: "Minecraft launcher, version {new}",
    installed: "Asymptote {new} is on your computer",
    done: "Done",
    one_folder: "The launcher and the game share one folder",
    change: "Change",
    desktop: "Desktop shortcut",
    kept: "Your worlds, mods and settings will stay",
    working: ("Installing the launcher", "This takes a few seconds"),
    webview: ("Downloading WebView2", "A Windows component, needed only once"),
    ready: "Ready to play",
    both_shortcuts: "Shortcuts: desktop and Start menu",
    menu_shortcut: "Shortcut in the Start menu",
    running: ("Asymptote is open", "Close the launcher and press “Try again”."),
    folder: ("Cannot write to this folder", "Choose another folder."),
    no_webview: ("WebView2 did not download", "Check your internet and press “Try again”."),
    space: ("Not enough disk space", "Free up some space or change the folder."),
    broken: ("Installation failed", "Try again or download the installer anew."),
};

impl Texts {
    pub fn fault(&self, fault: Fault) -> (&'static str, &'static str) {
        match fault {
            Fault::Running => self.running,
            Fault::Folder => self.folder,
            Fault::WebView => self.no_webview,
            Fault::Space => self.space,
            Fault::Broken => self.broken,
        }
    }
}

/// Младшие десять бит кода — сам язык без страны, 0x19 — русский.
fn for_language(id: u16) -> &'static Texts {
    if id & 0x3ff == 0x19 { &RU } else { &EN }
}

static CHOSEN: OnceLock<&Texts> = OnceLock::new();

/// Язык, выбранный в лаунчере. Его передаёт обновление; если он не выбран, решает Windows.
pub fn choose(language: Option<&str>) {
    if let Some(texts) = language.and_then(|language| match language { "ru" => Some(&RU), "en" => Some(&EN), _ => None }) {
        let _ = CHOSEN.set(texts);
    }
}

pub fn texts() -> &'static Texts {
    CHOSEN.get_or_init(|| {
        // Только в отладочной сборке: посмотреть на окно на другом языке, например 0x409
        let asked = cfg!(debug_assertions).then(|| std::env::var("ASYMPTOTE_LANGUAGE").ok()).flatten();
        let asked = asked.and_then(|id| u16::from_str_radix(id.trim_start_matches("0x"), 16).ok());
        for_language(asked.unwrap_or_else(|| unsafe { GetUserDefaultUILanguage() }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_languages_fall_back_to_english() {
        for (id, russian) in [(0x419, true), (0x819, true), (0x409, false), (0x407, false), (0x422, false)] {
            assert_eq!(std::ptr::eq(for_language(id), &RU), russian, "{id:#x}");
        }
    }
}
