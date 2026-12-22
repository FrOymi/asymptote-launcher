//! Аккаунт игрока.
//!
//! `Account::offline` — игра без входа; вход через Microsoft живёт в `microsoft.rs` и в итоге даёт
//! такой же `Account`, поэтому сборка команды запуска не знает, каким способом игрок вошёл.

pub mod microsoft;

use std::fmt;

#[derive(Clone)]
pub struct Account {
    pub username: String,
    pub uuid: String,
    pub access_token: String,
    /// `legacy` (офлайн), `msa` (Microsoft) или `mojang`.
    pub user_type: String,
    pub xuid: String,
    pub client_id: String,
}

impl Account {
    pub fn offline(username: impl Into<String>) -> Self {
        let username = username.into();
        Self {
            uuid: offline_uuid(&username),
            username,
            access_token: "0".into(),
            user_type: "legacy".into(),
            xuid: String::new(),
            client_id: String::new(),
        }
    }
}

// Свой Debug, чтобы токен не попал в логи случайно.
impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account")
            .field("username", &self.username)
            .field("uuid", &self.uuid)
            .field("access_token", &"<hidden>")
            .field("user_type", &self.user_type)
            .finish()
    }
}

/// Допустимый ник Minecraft: 3–16 символов, латиница, цифры и `_`. Офлайн-режим технически принимает любой ник,
/// но с другими символами не будут работать серверы и часть версий игры, поэтому интерфейсу стоит проверять ввод.
pub fn is_valid_username(name: &str) -> bool {
    (3..=16).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// UUID офлайн-игрока ровно так, как его считает сама игра и серверы:
/// `UUID.nameUUIDFromBytes("OfflinePlayer:<имя>")` — MD5 без пространства имён, версия 3.
/// Нулевой UUID из прототипа делал всех игроков «одним человеком» (общие данные и скин).
pub fn offline_uuid(username: &str) -> String {
    let mut bytes = md5::compute(format!("OfflinePlayer:{username}")).0;
    bytes[6] = (bytes[6] & 0x0f) | 0x30; // версия 3
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // вариант RFC 4122
    let h = hex::encode(bytes);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_matches_java_implementation() {
        // эталонные значения посчитаны независимо (Python: UUID(md5("OfflinePlayer:<name>"), version=3))
        assert_eq!(offline_uuid("Notch"), "b50ad385-829d-3141-a216-7e7d7539ba7f");
        assert_eq!(offline_uuid("Fr0ymi"), "d98cae8a-683f-3810-8f48-f17d9883eae0");
    }

    #[test]
    fn username_validation() {
        for ok in ["Steve", "Fr0ymi", "a_b", "Sixteen_chars_ok"] {
            assert!(is_valid_username(ok), "{ok}");
        }
        for bad in ["", "ab", "has space", "Иван", "seventeen_chars_xx", "dash-name", "dot.name"] {
            assert!(!is_valid_username(bad), "{bad}");
        }
    }

    #[test]
    fn debug_hides_token() {
        let account = Account::offline("Steve");
        let shown = format!("{account:?}");
        assert!(shown.contains("<hidden>"));
        assert!(!shown.contains("access_token: \"0\""));
    }
}
