//! То, что задаётся при сборке программы.

/// Id приложения из портала Azure. Как получить — `docs/MICROSOFT.md`. Это не секрет: он виден всем,
/// кто входит через лаунчер. Можно вписать сюда или передать при сборке переменной окружения.
const MS_CLIENT_ID: &str = "";

pub fn ms_client_id() -> &'static str {
    match option_env!("ASYMPTOTE_MS_CLIENT_ID") {
        Some(id) if !id.is_empty() => id,
        _ if dev_server().is_some() => "dev",
        _ => MS_CLIENT_ID,
    }
}

/// Адрес поддельного Mojang для разработки (`cargo run --example dev_server`). В готовой программе всегда `None`.
pub fn dev_server() -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var("ASYMPTOTE_DEV_SERVER").ok().filter(|url| !url.is_empty())
    } else {
        None
    }
}
