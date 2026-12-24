//! Сборка команды запуска.
//!
//! `build_command` — чистая функция: на вход версия, аккаунт, настройки, на выход готовая
//! команда (`LaunchCommand`). Она ничего не скачивает и не запускает, поэтому её легко
//! тестировать и показывать в UI («вот что будет запущено»).
//!
//! Подстановка `${...}` делается ОДНОЙ функцией `substitute` по карте переменных — прототип
//! повторял цепочку `.replace(...)` в трёх местах.

pub(crate) mod legacy_home;
mod log4j;
mod process;
pub(crate) mod window;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::auth::Account;
use crate::error::Result;
use crate::install::AssetLayout;
use crate::mojang::raw::{Argument, ArgumentValue};
use crate::mojang::resolve::{LibraryKind, ResolvedVersion};
use crate::mojang::rules::{rules_allow, RuleContext};
use crate::paths::LauncherPaths;
use crate::platform::Platform;

pub use process::{spawn_game, GameLogLine, GameProcess, LogCallback, LogStream};

type Vars = HashMap<&'static str, String>;

/// Настройки запуска, которые пользователь меняет в UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LaunchSettings {
    /// `None` — подобрать Java автоматически под версию.
    pub java_path: Option<PathBuf>,
    pub min_memory_mb: Option<u32>,
    pub max_memory_mb: Option<u32>,
    pub extra_jvm_args: Vec<String>,
    pub extra_game_args: Vec<String>,
    /// `None` — размер окна по умолчанию.
    pub resolution: Option<Resolution>,
    pub launcher_name: String,
    pub launcher_version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

impl Default for LaunchSettings {
    fn default() -> Self {
        Self {
            java_path: None,
            min_memory_mb: None,
            max_memory_mb: None,
            extra_jvm_args: Vec::new(),
            extra_game_args: Vec::new(),
            resolution: None,
            launcher_name: "AsymptoteLauncher".to_string(),
            launcher_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }
}

/// Всё, что нужно для сборки команды.
#[derive(Clone, Copy)]
pub struct LaunchInputs<'a> {
    pub paths: &'a LauncherPaths,
    pub platform: &'a Platform,
    pub version: &'a ResolvedVersion,
    pub account: &'a Account,
    /// Игровая папка инстанса (`--gameDir` и рабочая директория процесса).
    pub game_dir: &'a Path,
    pub java_path: &'a Path,
    pub settings: &'a LaunchSettings,
    /// Как разложены ассеты версии (`install::asset_layout`); влияет на `${game_assets}` у старых версий.
    pub asset_layout: AssetLayout,
}

#[derive(Clone)]
pub struct LaunchCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    /// Дополнительные переменные окружения процесса игры.
    pub env: Vec<(String, PathBuf)>,
    /// Строки, которые нельзя показывать ни в логе лаунчера, ни в выводе игры (токен доступа).
    pub secrets: Vec<String>,
}

// Свой Debug, чтобы токен не попал в логи случайно.
impl std::fmt::Debug for LaunchCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("LaunchCommand").field(&self.display_masked()).finish()
    }
}

/// Вырезает секреты из строки. Старые версии сами печатают `Session ID is token:<токен>:<uuid>`,
/// а такие логи игроки выкладывают в открытый доступ.
pub(crate) fn redact(text: &str, secrets: &[String]) -> String {
    secrets.iter().fold(text.to_string(), |acc, secret| acc.replace(secret.as_str(), "<hidden>"))
}

impl LaunchCommand {
    /// Командная строка для логов и отладки; токен доступа скрыт.
    pub fn display_masked(&self) -> String {
        let mut parts = vec![self.program.display().to_string()];
        let mut hide_next = false;
        for arg in &self.args {
            if hide_next {
                parts.push("<hidden>".to_string());
                hide_next = false;
                continue;
            }
            hide_next = arg == "--accessToken";
            // у старых версий токен спрятан внутри другого аргумента: `token:<токен>:<uuid>`
            let arg = redact(arg, &self.secrets);
            parts.push(if arg.contains(' ') { format!("\"{arg}\"") } else { arg });
        }
        parts.join(" ")
    }
}

pub fn build_command(inputs: &LaunchInputs) -> Result<LaunchCommand> {
    let LaunchInputs { paths, platform, version, game_dir, java_path, settings, .. } = *inputs;

    version.validate()?;

    let features = enabled_features(settings);
    let ctx = RuleContext { platform, features: &features };
    let classpath = build_classpath(paths, platform, version);
    let vars = build_variables(inputs, &classpath);

    let legacy = version.arguments.jvm.is_empty(); // у версий до 1.13 JVM-аргументов в манифесте нет
    let mut args: Vec<String> = Vec::new();

    // 1. JVM-аргументы. Пользовательские идут ПОЗЖЕ дефолтных: JVM берёт последнее значение флага.
    args.extend(expand(&version.arguments.default_user_jvm, &ctx, &vars));
    if legacy {
        args.extend(expand(&legacy_jvm_arguments(), &ctx, &vars));
    } else {
        // Forge по этому имени прячет от модов файл самой игры. Он у нас общий и назван по версии игры, а не по Forge.
        let mut vars = vars.clone();
        vars.insert("version_name", version.jar_id().to_string());
        args.extend(expand(&version.arguments.jvm, &ctx, &vars));
    }
    if let Some(mb) = settings.min_memory_mb {
        args.push(format!("-Xms{mb}M"));
    }
    if let Some(mb) = settings.max_memory_mb {
        args.push(format!("-Xmx{mb}M"));
    }
    args.extend(settings.extra_jvm_args.iter().cloned());

    // 2. Конфиг логирования log4j.
    if let Some(logging) = &version.logging {
        let path = paths.log_config(&logging.id);
        args.push(logging.argument.replace("${path}", &path.to_string_lossy()));
    }

    // 3. Главный класс и аргументы игры.
    args.push(version.main_class.clone());
    args.extend(expand(&version.arguments.game, &ctx, &vars));
    if legacy {
        if let Some(res) = settings.resolution {
            // в старых манифестах нет условного блока для размера окна — добавляем сами
            args.extend(["--width".to_string(), res.width.to_string(), "--height".to_string(), res.height.to_string()]);
        }
    }
    args.extend(settings.extra_game_args.iter().cloned());

    if args.iter().any(|a| a.contains("${")) {
        tracing::warn!("launch command still contains unresolved ${{...}} placeholders");
    }

    // У офлайн-аккаунта токен — заглушка «0»: вырезать её из текста нельзя (и незачем).
    let token = &inputs.account.access_token;
    let secrets = if token.len() >= 16 { vec![token.clone()] } else { Vec::new() };

    Ok(LaunchCommand { program: java_path.to_path_buf(), args, working_dir: game_dir.to_path_buf(), env: Vec::new(), secrets })
}

/// JVM-аргументы, которые лаунчер добавляет сам для версий старого формата.
fn legacy_jvm_arguments() -> Vec<Argument> {
    [
        "-Djava.library.path=${natives_directory}",
        "-Dminecraft.launcher.brand=${launcher_name}",
        "-Dminecraft.launcher.version=${launcher_version}",
        "-cp",
        "${classpath}",
    ]
    .into_iter()
    .map(|s| Argument::Plain(s.to_string()))
    .collect()
}

/// Features, включённые настройками запуска (по ним срабатывают условные аргументы).
fn enabled_features(settings: &LaunchSettings) -> HashSet<String> {
    let mut features = HashSet::new();
    if settings.resolution.is_some() {
        features.insert("has_custom_resolution".to_string());
    }
    features
}

/// classpath: библиотеки (без нативок старого формата) и в конце jar игры.
fn build_classpath(paths: &LauncherPaths, platform: &Platform, version: &ResolvedVersion) -> String {
    let mut seen = HashSet::new();
    let mut entries: Vec<String> = Vec::new();

    for lib in version.libraries.iter().filter(|l| l.kind == LibraryKind::Classpath) {
        let path = paths.library_path(&lib.path);
        if seen.insert(path.clone()) {
            entries.push(path.to_string_lossy().into_owned());
        }
    }
    entries.push(paths.version_jar(version.jar_id()).to_string_lossy().into_owned());
    entries.join(platform.classpath_separator())
}

fn build_variables(inputs: &LaunchInputs, classpath: &str) -> Vars {
    let LaunchInputs { paths, platform, version, account, game_dir, settings, asset_layout, .. } = *inputs;
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let (width, height) = settings.resolution.map_or((854, 480), |r| (r.width, r.height));

    let mut vars: Vars = HashMap::new();
    // игрок
    vars.insert("auth_player_name", account.username.clone());
    vars.insert("auth_uuid", account.uuid.clone());
    vars.insert("auth_access_token", account.access_token.clone());
    vars.insert("auth_session", format!("token:{}:{}", account.access_token, account.uuid));
    vars.insert("user_type", account.user_type.clone());
    vars.insert("user_properties", "{}".to_string());
    vars.insert("auth_xuid", account.xuid.clone());
    vars.insert("clientid", account.client_id.clone());
    // версия и папки
    vars.insert("version_name", version.id.clone());
    vars.insert("version_type", version.kind.clone());
    vars.insert("game_directory", text(game_dir));
    vars.insert("assets_root", text(&paths.assets()));
    vars.insert(
        "game_assets",
        match asset_layout {
            AssetLayout::Objects => text(&paths.assets()),
            AssetLayout::Virtual => text(&paths.virtual_assets(version.asset_index_name())),
            AssetLayout::MapToResources => text(&game_dir.join("resources")),
        },
    );
    vars.insert("assets_index_name", version.asset_index_name().to_string());
    vars.insert("library_directory", text(&paths.libraries()));
    vars.insert("natives_directory", text(&paths.natives_dir(&version.id)));
    vars.insert("classpath", classpath.to_string());
    vars.insert("classpath_separator", platform.classpath_separator().to_string());
    // лаунчер и окно
    vars.insert("launcher_name", settings.launcher_name.clone());
    vars.insert("launcher_version", settings.launcher_version.clone());
    vars.insert("resolution_width", width.to_string());
    vars.insert("resolution_height", height.to_string());
    vars
}

/// Подставляет `${имя}` из карты. Неизвестные плейсхолдеры остаются как есть (с предупреждением в лог).
pub fn substitute(template: &str, vars: &Vars) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;

    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find('}') {
            Some(end) => {
                let key = &after[..end];
                match vars.get(key) {
                    Some(value) => out.push_str(value),
                    None => {
                        tracing::warn!(placeholder = key, "unknown placeholder in launch arguments");
                        out.push_str(&rest[start..start + 2 + end + 1]);
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                // незакрытая «${» — оставляем хвост как есть
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Вычисляет список аргументов: условные проверяются правилами, везде делается подстановка.
fn expand(arguments: &[Argument], ctx: &RuleContext, vars: &Vars) -> Vec<String> {
    let mut out = Vec::new();
    for argument in arguments {
        match argument {
            Argument::Plain(text) => out.push(substitute(text, vars)),
            Argument::Conditional { rules, value } => {
                if !rules_allow(rules, ctx) {
                    continue;
                }
                match value {
                    ArgumentValue::Single(text) => out.push(substitute(text, vars)),
                    ArgumentValue::Multiple(list) => out.extend(list.iter().map(|t| substitute(t, vars))),
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&'static str, &str)]) -> Vars {
        pairs.iter().map(|(k, v)| (*k, v.to_string())).collect()
    }

    #[test]
    fn substitutes_known_and_keeps_unknown() {
        let v = vars(&[("a", "1"), ("b", "two")]);
        assert_eq!(substitute("x${a}y${b}z", &v), "x1ytwoz");
        assert_eq!(substitute("${a}${a}", &v), "11");
        assert_eq!(substitute("${nope}", &v), "${nope}");
        assert_eq!(substitute("broken ${a", &v), "broken ${a");
        assert_eq!(substitute("no placeholders", &v), "no placeholders");
    }

    #[test]
    fn token_inside_a_legacy_session_argument_is_hidden() {
        let cmd = LaunchCommand {
            program: PathBuf::from("java"),
            args: vec!["Steve".into(), "token:SECRET-SECRET-SECRET:uuid".into()],
            working_dir: PathBuf::from("."),
            env: vec![],
            secrets: vec!["SECRET-SECRET-SECRET".into()],
        };
        assert!(cmd.display_masked().ends_with("token:<hidden>:uuid"));
        assert!(!format!("{cmd:?}").contains("SECRET"));
    }

    #[test]
    fn masked_command_hides_access_token() {
        let cmd = LaunchCommand {
            program: PathBuf::from("java"),
            args: vec!["--username".into(), "Steve".into(), "--accessToken".into(), "SECRET".into(), "--x".into()],
            working_dir: PathBuf::from("."),
            env: vec![],
            secrets: vec![],
        };
        let shown = cmd.display_masked();
        assert!(!shown.contains("SECRET"));
        assert!(shown.contains("--accessToken <hidden>"));
        assert!(shown.ends_with("--x"));
    }
}
