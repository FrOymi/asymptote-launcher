//! Структура папок лаунчера.
//!
//! Общие данные (библиотеки, ассеты, версии, Java) лежат в одном месте и переиспользуются
//! всеми сборками, а у каждой сборки (инстанса) своя игровая папка: сохранения, моды, настройки.
//!
//! ```text
//! <root>/
//!   libraries/  assets/{indexes,objects,log-configs}/  versions/<id>/  runtimes/
//!   instances/<name>/        <- game_directory сборки (`default` — общая папка обычных версий)
//!   games/<version>/         <- game_directory версии, если включены отдельные папки
//! ```
//!
//! Это НЕ `.minecraft`: у официального лаунчера та же папка, и мы бы мешали друг другу.

use std::path::{Path, PathBuf};

use crate::error::{CoreError, Result};

#[derive(Debug, Clone)]
pub struct LauncherPaths {
    root: PathBuf,
}

impl LauncherPaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `%LOCALAPPDATA%\AsymptoteLauncher` на Windows, `~/.local/share/AsymptoteLauncher` на Linux и т.д.
    /// Не Roaming: в рабочих сетях Windows копирует его на сервер при каждом входе, а игра занимает гигабайты.
    /// Одна папка на всё: ею пользуются и приложение, и консольный пример `launch`.
    pub fn default_location() -> Result<Self> {
        let base = dirs::data_local_dir().ok_or(CoreError::NoDataDir)?;
        Ok(Self::new(base.join("AsymptoteLauncher")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Есть ли в пути к данным лаунчера не-ASCII символы (например, кириллица в имени пользователя Windows).
    /// Старые версии игры на Java 8 нередко не могут загрузить нативные библиотеки из такой папки;
    /// интерфейсу стоит предупредить пользователя или предложить другую папку (`LauncherPaths::new`).
    pub fn has_non_ascii(&self) -> bool {
        !self.root.to_string_lossy().is_ascii()
    }

    // ---- общие данные ----

    /// Копия последнего скачанного списка версий — чтобы интерфейс мог показать его без интернета.
    pub fn version_list_cache(&self) -> PathBuf {
        self.root.join("version_manifest_v2.json")
    }

    pub fn libraries(&self) -> PathBuf {
        self.root.join("libraries")
    }

    /// Путь библиотеки по относительному пути из манифеста (`org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar`).
    pub fn library_path(&self, relative: &str) -> PathBuf {
        join_relative(&self.libraries(), relative)
    }

    pub fn assets(&self) -> PathBuf {
        self.root.join("assets")
    }

    pub fn asset_indexes(&self) -> PathBuf {
        self.assets().join("indexes")
    }

    pub fn asset_index(&self, id: &str) -> PathBuf {
        self.asset_indexes().join(format!("{id}.json"))
    }

    pub fn asset_objects(&self) -> PathBuf {
        self.assets().join("objects")
    }

    /// `assets/objects/ab/abcdef...` — первые два символа хеша это имя подпапки.
    pub fn asset_object(&self, hash: &str) -> PathBuf {
        let (prefix, _) = hash.split_at(hash.len().min(2));
        self.asset_objects().join(prefix).join(hash)
    }

    /// Для старых индексов (`virtual: true`, Minecraft до 1.7.2): файлы ассетов под «человеческими» именами.
    pub fn virtual_assets(&self, index_id: &str) -> PathBuf {
        self.assets().join("virtual").join(index_id)
    }

    pub fn log_configs(&self) -> PathBuf {
        self.assets().join("log-configs")
    }

    pub fn log_config(&self, id: &str) -> PathBuf {
        self.log_configs().join(id)
    }

    pub fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }

    pub fn version_dir(&self, id: &str) -> PathBuf {
        self.versions().join(id)
    }

    pub fn version_json(&self, id: &str) -> PathBuf {
        self.version_dir(id).join(format!("{id}.json"))
    }

    pub fn version_jar(&self, id: &str) -> PathBuf {
        self.version_dir(id).join(format!("{id}.jar"))
    }

    /// Отметка «версия установлена целиком»: ставится в конце `install_version`.
    pub fn install_marker(&self, id: &str) -> PathBuf {
        self.version_dir(id).join(".asymptote-installed")
    }

    pub fn natives_dir(&self, id: &str) -> PathBuf {
        self.version_dir(id).join("natives")
    }

    /// Рантаймы Java от Mojang: `runtimes/<component>/bin/java`.
    pub fn runtimes(&self) -> PathBuf {
        self.root.join("runtimes")
    }

    /// Папка конкретного рантайма Mojang (`runtimes/java-runtime-delta`).
    pub fn runtime_dir(&self, component: &str) -> PathBuf {
        self.runtimes().join(component)
    }

    // ---- инстансы ----

    pub fn instances(&self) -> PathBuf {
        self.root.join("instances")
    }

    /// Игровые папки обычных версий, если у каждой своя.
    pub fn games(&self) -> PathBuf {
        self.root.join("games")
    }

    /// Отдельная игровая папка обычной версии (настройка «своя папка для каждой версии»).
    pub fn version_game_dir(&self, version_id: &str) -> PathBuf {
        self.games().join(version_id)
    }

    /// Где играет обычная версия: в своей папке или в общей для всех.
    pub fn plain_game_dir(&self, version_id: &str, separate: bool) -> PathBuf {
        if separate {
            self.version_game_dir(version_id)
        } else {
            self.instance_dir("default")
        }
    }

    /// Имя инстанса должно быть безопасным именем папки (см. `Core::create_instance`).
    pub fn instance_dir(&self, name: &str) -> PathBuf {
        self.instances().join(name)
    }
}

/// Склеивает базовый путь с относительным путём из манифеста (там всегда `/`),
/// чтобы на Windows не получались пути со смешанными разделителями.
pub(crate) fn join_relative(base: &Path, relative: &str) -> PathBuf {
    let mut path = base.to_path_buf();
    for part in relative.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".") {
        path.push(part);
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_path_uses_native_separators() {
        let paths = LauncherPaths::new("/data");
        let p = paths.library_path("org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar");
        assert!(p.ends_with(Path::new("org").join("lwjgl").join("lwjgl").join("3.3.3").join("lwjgl-3.3.3.jar")));
    }

    #[test]
    fn non_ascii_root_is_detected() {
        assert!(!LauncherPaths::new("C:\\Users\\Ivan\\AppData").has_non_ascii());
        assert!(LauncherPaths::new("C:\\Users\\Иван\\AppData").has_non_ascii());
    }

    #[test]
    fn asset_object_is_sharded_by_hash_prefix() {
        let paths = LauncherPaths::new("/data");
        let p = paths.asset_object("abcdef0123");
        assert!(p.ends_with(Path::new("objects").join("ab").join("abcdef0123")));
    }
}
