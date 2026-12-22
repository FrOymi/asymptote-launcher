//! Тесты публичного API: от манифеста до готовой командной строки.
//! Фикстуры в `tests/fixtures/` написаны вручную по структуре настоящих манифестов.

use asymptote_core::launch::{build_command, LaunchInputs};
use asymptote_core::mojang::raw::RawVersion;
use asymptote_core::{AssetLayout, Account, LaunchSettings, LauncherPaths, Platform, ResolvedVersion, Resolution};
use std::path::Path;

const LEGACY: &str = include_str!("fixtures/legacy_1_7_10.json");
const MODERN: &str = include_str!("fixtures/modern.json");

fn windows() -> Platform {
    Platform::new("windows", "x86_64", Some("10.0.19045".into()))
}

fn build(json: &str, platform: &Platform, settings: &LaunchSettings) -> Vec<String> {
    let raw: RawVersion = serde_json::from_str(json).unwrap();
    let version = ResolvedVersion::from_raw(raw, platform).unwrap();
    let paths = LauncherPaths::new("/launcher");
    let account = Account::offline("Notch");
    let command = build_command(&LaunchInputs {
        paths: &paths,
        platform,
        version: &version,
        account: &account,
        game_dir: Path::new("/launcher/instances/test"),
        java_path: Path::new("/jdk/bin/java"),
        settings,
        asset_layout: AssetLayout::Objects,
    })
    .unwrap();
    assert_eq!(command.program, Path::new("/jdk/bin/java"));
    command.args
}

fn value_after<'a>(args: &'a [String], flag: &str) -> &'a str {
    let i = args.iter().position(|a| a == flag).unwrap_or_else(|| panic!("{flag} not found in {args:?}"));
    &args[i + 1]
}

#[test]
fn legacy_1_7_10_command() {
    let args = build(LEGACY, &windows(), &LaunchSettings::default());

    // JVM-часть добавлена лаунчером, потому что в манифесте её нет
    let cp = value_after(&args, "-cp");
    assert!(cp.contains("authlib-1.5.21.jar") && cp.contains("lwjgl-2.9.1.jar"));
    assert!(cp.ends_with("1.7.10.jar"), "game jar must be last: {cp}");
    assert!(cp.contains(';'), "windows separator");
    // нативки не в classpath, мак-библиотеки тоже
    assert!(!cp.contains("natives") && !cp.contains("only-1.0"));
    assert!(args.iter().any(|a| a.starts_with("-Djava.library.path=") && a.contains("natives")));

    // порядок: JVM-аргументы → главный класс → аргументы игры
    let main = args.iter().position(|a| a == "net.minecraft.client.main.Main").unwrap();
    assert!(main > args.iter().position(|a| a == "-cp").unwrap());
    assert!(main < args.iter().position(|a| a == "--username").unwrap());

    assert_eq!(value_after(&args, "--username"), "Notch");
    assert_eq!(value_after(&args, "--version"), "1.7.10");
    assert_eq!(value_after(&args, "--assetIndex"), "1.7.10");
    assert_eq!(value_after(&args, "--uuid"), "b50ad385-829d-3141-a216-7e7d7539ba7f");
    assert_eq!(value_after(&args, "--userProperties"), "{}");
    assert_eq!(value_after(&args, "--userType"), "legacy");
    assert!(args.iter().all(|a| !a.contains("${")), "unresolved placeholders: {args:?}");
}

#[test]
fn legacy_gets_window_size_flags_when_requested() {
    let settings = LaunchSettings { resolution: Some(Resolution { width: 1280, height: 720 }), ..Default::default() };
    let args = build(LEGACY, &windows(), &settings);
    assert_eq!(value_after(&args, "--width"), "1280");
    assert_eq!(value_after(&args, "--height"), "720");
}

#[test]
fn modern_command_on_windows() {
    let args = build(MODERN, &windows(), &LaunchSettings::default());

    // условные аргументы по ОС
    assert!(args.contains(&"-Dos.name=Windows 10".to_string()));
    assert!(args.iter().any(|a| a.starts_with("-XX:HeapDumpPath=")));
    assert!(!args.contains(&"-XstartOnFirstThread".to_string()));
    assert!(!args.contains(&"-Xss1M".to_string()), "arch x86 rule must not match x86_64");
    // features выключены
    assert!(!args.contains(&"--demo".to_string()));
    assert!(!args.contains(&"--width".to_string()));

    // classpath: нативки lwjgl для Windows есть, для Linux нет
    let cp = value_after(&args, "-cp");
    assert!(cp.contains("natives-windows") && !cp.contains("natives-linux"));
    assert!(cp.ends_with("1.21.4.jar"));

    // логирование и аргументы игры
    assert!(args.iter().any(|a| a.starts_with("-Dlog4j.configurationFile=") && a.ends_with("client-1.12.xml")));
    assert_eq!(value_after(&args, "--assetIndex"), "19");
    assert_eq!(value_after(&args, "--versionType"), "release");
    assert!(args.iter().all(|a| !a.contains("${")), "unresolved placeholders: {args:?}");
}

#[test]
fn modern_command_respects_platform_and_settings() {
    let linux = Platform::new("linux", "x86_64", None);
    let settings = LaunchSettings {
        max_memory_mb: Some(4096),
        min_memory_mb: Some(512),
        extra_jvm_args: vec!["-Dfoo=bar".into()],
        resolution: Some(Resolution { width: 1920, height: 1080 }),
        ..Default::default()
    };
    let args = build(MODERN, &linux, &settings);

    assert!(!args.iter().any(|a| a.starts_with("-Dos.name")));
    let cp = value_after(&args, "-cp");
    assert!(cp.contains("natives-linux") && !cp.contains("natives-windows"));
    assert!(!cp.contains(';') && cp.contains(':'));

    // пользовательские флаги идут ПОСЛЕ дефолтных (-Xmx2G из default-user-jvm), значит побеждают
    let default_xmx = args.iter().position(|a| a == "-Xmx2G").unwrap();
    let user_xmx = args.iter().position(|a| a == "-Xmx4096M").unwrap();
    assert!(user_xmx > default_xmx);
    assert!(args.contains(&"-Xms512M".to_string()) && args.contains(&"-Dfoo=bar".to_string()));

    // feature has_custom_resolution включена настройкой
    assert_eq!(value_after(&args, "--width"), "1920");
    assert_eq!(value_after(&args, "--height"), "1080");
}

#[test]
fn macos_arm64_gets_its_own_flags_and_natives() {
    let mac = Platform::new("osx", "arm64", None);
    let args = build(MODERN, &mac, &LaunchSettings::default());
    assert!(args.contains(&"-XstartOnFirstThread".to_string()));
    assert!(value_after(&args, "-cp").contains("natives-macos-arm64"));
}
