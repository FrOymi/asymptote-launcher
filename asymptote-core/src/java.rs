//! Поиск установленной Java.
//!
//! Манифест говорит, какая Java нужна (`javaVersion.majorVersion`, а у старых версий её просто нет —
//! тогда это Java 8). Здесь мы ищем подходящую на компьютере. Следующий шаг развития ядра —
//! скачивать рантаймы Mojang в `LauncherPaths::runtimes()`; найдутся они тем же поиском.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use crate::error::{CoreError, Result};
use crate::platform::hide_console_tokio;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaInstall {
    pub path: PathBuf,
    pub major: u32,
}

/// Подходит ли найденная Java под требование.
/// Для Java 8 нужна именно 8 (старые версии игры и LWJGL 2 на новых Java ломаются),
/// для остальных — не ниже требуемой.
pub fn is_acceptable(found: u32, required: u32) -> bool {
    if required <= 8 {
        found == required
    } else {
        found >= required
    }
}

/// `java version "1.8.0_392"` → 8, `openjdk version "17.0.9" ...` → 17, `"25-ea"` → 25.
pub fn parse_java_major(output: &str) -> Option<u32> {
    let marker = "version \"";
    let start = output.find(marker)? + marker.len();
    let rest = &output[start..];
    let version = &rest[..rest.find('"')?];

    let mut parts = version.split(['.', '_', '-', '+']);
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok() // старая схема: 1.8.0 → 8
    } else {
        Some(first)
    }
}

/// Запускает `java -version` и определяет мажорную версию.
pub async fn probe(path: &Path) -> Option<JavaInstall> {
    let mut cmd = tokio::process::Command::new(path);
    cmd.arg("-version").kill_on_drop(true).stdin(Stdio::null());
    hide_console_tokio(&mut cmd);

    let output = tokio::time::timeout(Duration::from_secs(10), cmd.output()).await.ok()?.ok()?;
    // java печатает версию в stderr
    let text = format!("{}\n{}", String::from_utf8_lossy(&output.stderr), String::from_utf8_lossy(&output.stdout));
    let major = parse_java_major(&text)?;
    Some(JavaInstall { path: path.to_path_buf(), major })
}

/// Ищет подходящую Java: `extra_dirs` (например, наши `runtimes/`), JAVA_HOME, типичные папки, PATH.
pub async fn find_java(required_major: u32, extra_dirs: &[PathBuf]) -> Result<JavaInstall> {
    find_java_among(required_major, candidate_paths(extra_dirs)).await
}

pub async fn find_java_among(required_major: u32, candidates: Vec<PathBuf>) -> Result<JavaInstall> {
    let probes = candidates.iter().map(|path| probe(path));
    let mut found: Vec<JavaInstall> = futures::future::join_all(probes).await.into_iter().flatten().collect();

    found.retain(|java| is_acceptable(java.major, required_major));
    found.sort_by_key(|java| java.major); // берём самую «близкую» по версии
    found.into_iter().next().ok_or(CoreError::JavaNotFound { required_major })
}

fn java_binary() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

fn candidate_paths(extra_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();

    for dir in extra_dirs {
        scan_for_java(dir, 3, &mut out);
    }

    if let Some(home) = std::env::var_os("JAVA_HOME") {
        out.push(PathBuf::from(home).join("bin").join(java_binary()));
    }

    let mut roots: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
                for vendor in ["Java", "Eclipse Adoptium", "Microsoft", "Zulu", "BellSoft", "Amazon Corretto", "Semeru"] {
                    roots.push(base.join(vendor));
                }
            }
        }
    } else if cfg!(target_os = "macos") {
        roots.push(PathBuf::from("/Library/Java/JavaVirtualMachines"));
        if let Some(home) = dirs::home_dir() {
            roots.push(home.join("Library/Java/JavaVirtualMachines"));
        }
    } else {
        roots.push(PathBuf::from("/usr/lib/jvm"));
        roots.push(PathBuf::from("/usr/java"));
        if let Some(home) = dirs::home_dir() {
            roots.push(home.join(".jdks"));
            roots.push(home.join(".sdkman/candidates/java"));
        }
    }
    for root in roots {
        scan_for_java(&root, 1, &mut out);
    }

    // Java, уже скачанная официальным лаунчером Mojang: .minecraft/runtime/<component>/<platform>/<component>/bin/java
    if let Some(data) = dirs::data_dir() {
        scan_for_java(&data.join(".minecraft").join("runtime"), 3, &mut out);
    }

    out.push(PathBuf::from("java")); // что бы ни лежало в PATH
    out
}

/// Ищет `<dir>/*/bin/java` (и вариант macOS `*/Contents/Home/bin/java`) на `depth` уровней вглубь.
fn scan_for_java(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let bin = path.join("bin").join(java_binary());
        let mac_bin = path.join("Contents").join("Home").join("bin").join(java_binary());
        if bin.is_file() {
            out.push(bin);
        } else if mac_bin.is_file() {
            out.push(mac_bin);
        } else if depth > 1 {
            scan_for_java(&path, depth - 1, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_java_versions() {
        assert_eq!(parse_java_major("java version \"1.8.0_392\"\nJava(TM) SE Runtime Environment"), Some(8));
        assert_eq!(parse_java_major("openjdk version \"17.0.9\" 2023-10-17"), Some(17));
        assert_eq!(parse_java_major("openjdk version \"21\" 2023-09-19"), Some(21));
        assert_eq!(parse_java_major("openjdk version \"25-ea\" 2025-09-16"), Some(25));
        assert_eq!(parse_java_major("command not found"), None);
    }

    #[test]
    fn acceptance_policy() {
        assert!(is_acceptable(8, 8));
        assert!(!is_acceptable(17, 8)); // старым версиям нужна именно Java 8
        assert!(is_acceptable(21, 17));
        assert!(!is_acceptable(17, 21));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn picks_closest_acceptable_java() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let mut candidates = Vec::new();
        for (name, version) in [("jdk-8", "1.8.0_392"), ("jdk-17", "17.0.9"), ("jdk-25", "25.0.1")] {
            let bin_dir = dir.path().join(name).join("bin");
            std::fs::create_dir_all(&bin_dir).unwrap();
            let java = bin_dir.join("java");
            std::fs::write(&java, format!("#!/bin/sh\necho 'openjdk version \"{version}\"' >&2\n")).unwrap();
            std::fs::set_permissions(&java, std::fs::Permissions::from_mode(0o755)).unwrap();
            candidates.push(java);
        }

        assert_eq!(find_java_among(8, candidates.clone()).await.unwrap().major, 8);
        assert_eq!(find_java_among(11, candidates.clone()).await.unwrap().major, 17);
        assert_eq!(find_java_among(21, candidates.clone()).await.unwrap().major, 25);
        assert!(matches!(
            find_java_among(26, candidates).await,
            Err(CoreError::JavaNotFound { required_major: 26 })
        ));
    }

    #[test]
    fn scan_finds_nested_runtimes() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("java-runtime-delta").join("windows-x64").join("java-runtime-delta").join("bin");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join(java_binary()), b"").unwrap();
        let mut found = Vec::new();
        scan_for_java(dir.path(), 3, &mut found);
        assert_eq!(found.len(), 1);
    }
}
