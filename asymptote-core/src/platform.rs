//! Описание платформы, на которой работает лаунчер, в терминах Mojang.
//!
//! Правила в манифестах говорят `os.name = windows | linux | osx` и `os.arch = x86 | arm64`,
//! а Rust даёт `macos`, `x86_64`, `aarch64`. Переводим один раз здесь, чтобы остальной код
//! об этом не думал.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    /// `windows`, `linux` или `osx`.
    pub os: String,
    /// `x86` (32 бита), `arm64`; для обычного 64-битного x86 это `x86_64` — оно не совпадает ни с одним правилом Mojang, и это правильно.
    pub arch: String,
    /// Версия ОС (нужна только для старых правил `os.version`, на Windows 10 и т.п.).
    pub os_version: Option<String>,
}

impl Platform {
    pub fn new(os: impl Into<String>, arch: impl Into<String>, os_version: Option<String>) -> Self {
        Self { os: os.into(), arch: arch.into(), os_version }
    }

    pub fn current() -> Self {
        let os = match std::env::consts::OS {
            "macos" => "osx",
            other => other,
        };
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            other => other,
        };
        Self::new(os, arch, detect_os_version())
    }

    pub fn classpath_separator(&self) -> &'static str {
        if self.os == "windows" {
            ";"
        } else {
            ":"
        }
    }

    /// Значение `${arch}` в названиях нативных классификаторов (`natives-windows-${arch}`).
    pub fn pointer_width(&self) -> &'static str {
        if cfg!(target_pointer_width = "64") {
            "64"
        } else {
            "32"
        }
    }
}

#[cfg(windows)]
fn detect_os_version() -> Option<String> {
    let mut cmd = std::process::Command::new("cmd");
    cmd.args(["/C", "ver"]);
    hide_console_std(&mut cmd);
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_windows_ver(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(not(windows))]
fn detect_os_version() -> Option<String> {
    None
}

/// Достаёт `10.0.19045.3693` из вывода `ver` (работает и с локализованным «Версия»).
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_windows_ver(text: &str) -> Option<String> {
    let start = text.find('[')?;
    let end = text[start + 1..].find(']')? + start + 1;
    text[start + 1..end]
        .split_whitespace()
        .find(|part| part.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_string)
}

/// Чтобы при запуске из GUI-приложения не мигало чёрное окно консоли (только Windows).
#[cfg(windows)]
pub(crate) fn hide_console_std(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}

#[cfg_attr(not(windows), allow(unused_variables))]
pub(crate) fn hide_console_tokio(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_ver_output() {
        let text = "\r\nMicrosoft Windows [Version 10.0.19045.3693]\r\n";
        assert_eq!(parse_windows_ver(text).as_deref(), Some("10.0.19045.3693"));
        let ru = "Microsoft Windows [Версия 10.0.22631.2861]";
        assert_eq!(parse_windows_ver(ru).as_deref(), Some("10.0.22631.2861"));
        assert_eq!(parse_windows_ver("nothing here"), None);
    }
}
