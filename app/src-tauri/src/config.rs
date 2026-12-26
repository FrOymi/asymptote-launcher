//! То, что задаётся при сборке программы.

use std::path::PathBuf;

/// Id приложения из портала Azure. Для своего лаунчера зарегистрируйте своё приложение. Это не секрет: он виден всем,
/// кто входит через лаунчер. Можно вписать сюда или передать при сборке переменной окружения.
const MS_CLIENT_ID: &str = "c94121d5-29b6-482d-b08d-d01e49f03d82";

pub fn ms_client_id() -> &'static str {
    match option_env!("ASYMPTOTE_MS_CLIENT_ID") {
        Some(id) if !id.is_empty() => id,
        _ if dev_server().is_some() => "dev",
        _ => MS_CLIENT_ID,
    }
}

/// Адрес поддельного Mojang для разработки (`cargo run --example dev_server`). В готовой программе всегда `None`.
pub fn dev_server() -> Option<String> {
    debug_variable("ASYMPTOTE_DEV_SERVER")
}

/// Проверочный сервер обновлений и открытый ключ к нему. В готовой программе всегда `None`.
pub fn update_server() -> Option<(tauri::Url, String)> {
    Some((debug_variable("ASYMPTOTE_UPDATE_SERVER")?.parse().ok()?, debug_variable("ASYMPTOTE_UPDATE_KEY")?))
}

/// Папка лаунчера для проверок вместо настоящей, чтобы не трогать свои миры. В готовой программе всегда `None`.
pub fn test_home() -> Option<PathBuf> {
    debug_variable("ASYMPTOTE_HOME").map(PathBuf::from)
}

/// Прежняя папка лаунчера для проверки переезда. В готовой программе всегда `None`.
pub fn test_old_home() -> Option<PathBuf> {
    debug_variable("ASYMPTOTE_OLD_HOME").map(PathBuf::from)
}

fn debug_variable(name: &str) -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var(name).ok().filter(|value| !value.is_empty())
    } else {
        None
    }
}
