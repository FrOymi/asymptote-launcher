//! # asymptote-core
//!
//! Ядро Asymptote Launcher: установка и запуск Minecraft. Не зависит от Tauri — фронтенд
//! получает прогресс, логи и события игры через колбэки, а ошибки ([`CoreError`]) сериализуются в JSON.
//!
//! Точка входа — [`Core`]. Типичный сценарий («кнопка Играть»):
//!
//! ```no_run
//! # use asymptote_core::*;
//! # async fn demo() -> Result<()> {
//! let core = Core::new(LauncherPaths::default_location()?)?;
//!
//! // Установлена — загрузится с диска без сети; нет — установится.
//! let version = core.ensure_installed("1.7.10", noop_progress(), CancellationToken::new()).await?;
//!
//! let account = Account::offline("Steve");
//! let game_dir = core.plain_game_dir("1.21.4")?;
//! let mut game = core
//!     .launch(&version, &account, &game_dir, &LaunchSettings::default(), std::sync::Arc::new(|line| println!("{}", line.line)))
//!     .await?;
//! game.wait().await?;
//! # Ok(()) }
//! ```
//!
//! Для UI удобнее [`GameManager`]: он ведёт список запущенных игр и сообщает о запуске, строках лога и выходе.
//! С чего начать чтение кода — в `docs/ARCHITECTURE.md`.

pub mod auth;
pub mod content;
pub mod download;
pub mod error;
pub mod games;
pub mod install;
pub mod instances;
pub mod java;
pub mod launch;
pub mod loaders;
pub mod mojang;
mod old_layout;
pub mod paths;
pub mod platform;
pub mod progress;
pub mod runtime;
pub mod store;
pub mod version;

use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::Client;
use serde::Serialize;

pub use auth::microsoft::{AuthEndpoints, BrowserLogin, DeviceCode, MicrosoftAuth, MicrosoftSession, PlayerProfile};
pub use auth::{is_valid_username, Account};
pub use content::modpack::{Modpack, PackVersion};
pub use content::modrinth::{Elsewhere, FoundProject, InstalledContent, SearchPage, ShaderMod};
pub use content::{ContentItem, ContentKind, ContentPlace};
pub use download::{DownloadTask, Downloader, VerifyMode};
pub use error::{AuthFailure, CoreError, IoContext, Result};
pub use games::{GameEvent, GameEventCallback, GameId, GameManager, RunningGameInfo};
pub use install::AssetLayout;
pub use instances::Instance;
pub use launch::{GameLogLine, GameProcess, LaunchCommand, LaunchSettings, LogCallback, LogStream, Resolution};
pub use loaders::catalog::LoaderChoice;
pub use loaders::{Loader, LoaderEndpoints, LoaderKind};
pub use mojang::manifest::{VersionEntry, VersionKind, VersionManifest};
pub use mojang::resolve::ResolvedVersion;
pub use paths::LauncherPaths;
pub use platform::Platform;
pub use progress::{noop_progress, InstallStage, ProgressCallback, ProgressEvent};
pub use tokio_util::sync::CancellationToken;

/// Фасад над всем ядром: то, что вызывают Tauri-команды.
///
/// `Core` можно положить в состояние Tauri (`.manage(core)`): он `Send + Sync`, а его методы
/// принимают `&self`, поэтому им можно пользоваться из нескольких команд одновременно.
pub struct Core {
    paths: LauncherPaths,
    platform: Platform,
    http: Client,
    downloader: Downloader,
    manifest_url: String,
    runtime_index_url: String,
    resources_url: String,
    auth_endpoints: AuthEndpoints,
    loader_endpoints: LoaderEndpoints,
    loader_catalog: loaders::catalog::Catalog,
    modrinth: content::modrinth::Modrinth,
    /// Установки идут по одной: две параллельные записали бы одни и те же файлы одновременно.
    install_lock: tokio::sync::Mutex<()>,
}

impl Core {
    pub fn new(paths: LauncherPaths) -> Result<Self> {
        let http = Client::builder()
            .user_agent(concat!("AsymptoteLauncher/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .build()?;
        let downloader = Downloader::new(http.clone());
        Ok(Self {
            paths,
            platform: Platform::current(),
            http,
            downloader,
            manifest_url: mojang::manifest::VERSION_MANIFEST_URL.to_string(),
            runtime_index_url: runtime::RUNTIME_INDEX_URL.to_string(),
            resources_url: install::RESOURCES_URL.to_string(),
            auth_endpoints: AuthEndpoints::default(),
            loader_endpoints: LoaderEndpoints::default(),
            loader_catalog: Default::default(),
            modrinth: Default::default(),
            install_lock: tokio::sync::Mutex::new(()),
        })
    }

    pub fn paths(&self) -> &LauncherPaths {
        &self.paths
    }

    pub fn platform(&self) -> &Platform {
        &self.platform
    }

    // ---- настройка адресов (зеркала, тесты) ----

    /// Заменить загрузчик (число потоков, число попыток).
    pub fn with_downloader(mut self, downloader: Downloader) -> Self {
        self.downloader = downloader;
        self
    }

    /// Другой адрес списка версий (зеркало или тестовый сервер).
    pub fn with_manifest_url(mut self, url: impl Into<String>) -> Self {
        self.manifest_url = url.into();
        self
    }

    /// Другой адрес индекса рантаймов Java.
    pub fn with_runtime_index_url(mut self, url: impl Into<String>) -> Self {
        self.runtime_index_url = url.into();
        self
    }

    /// Другой адрес объектов ассетов.
    pub fn with_resources_url(mut self, url: impl Into<String>) -> Self {
        self.resources_url = url.into();
        self
    }

    /// Другие адреса сервисов входа (тесты).
    pub fn with_auth_endpoints(mut self, endpoints: AuthEndpoints) -> Self {
        self.auth_endpoints = endpoints;
        self
    }

    /// Другие адреса загрузчиков модов.
    pub fn with_loader_endpoints(mut self, endpoints: LoaderEndpoints) -> Self {
        self.loader_endpoints = endpoints;
        self
    }

    /// Другой адрес Modrinth.
    pub fn with_modrinth_url(mut self, url: impl Into<String>) -> Self {
        self.modrinth.api = url.into();
        self
    }

    /// Вход через Microsoft. Ошибка `NotConfigured`, если id приложения пустой.
    pub fn microsoft_auth(&self, client_id: &str) -> Result<MicrosoftAuth> {
        MicrosoftAuth::new(self.http.clone(), client_id, self.auth_endpoints.clone())
    }

    // ---- версии ----

    /// Список всех версий Mojang (для выпадающего списка в UI). Нужна сеть; при успехе копия
    /// сохраняется на диск (см. `cached_version_list`).
    pub async fn fetch_version_list(&self) -> Result<VersionManifest> {
        let manifest = mojang::manifest::fetch_version_manifest_from(&self.http, &self.manifest_url).await?;
        let cache = self.paths.version_list_cache();
        let saved = async {
            if let Some(parent) = cache.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::write(&cache, serde_json::to_vec(&manifest)?).await?;
            Ok::<(), CoreError>(())
        };
        if let Err(err) = saved.await {
            tracing::warn!(%err, "could not cache the version list"); // кэш — удобство, а не обязательность
        }
        Ok(manifest)
    }

    /// Последний успешно скачанный список версий (работает без интернета). `None`, если списка ещё не было.
    pub fn cached_version_list(&self) -> Result<Option<VersionManifest>> {
        let path = self.paths.version_list_cache();
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err).at(&path),
        };
        match serde_json::from_slice(&bytes) {
            Ok(manifest) => Ok(Some(manifest)),
            Err(err) => {
                tracing::warn!(%err, "cached version list is corrupted, ignoring it");
                Ok(None)
            }
        }
    }

    /// Обычные версии, установленные ЦЕЛИКОМ (есть отметка о завершённой установке). Сеть не нужна.
    /// Версии с загрузчиками модов сюда не входят: они видны только как сборки.
    pub fn installed_versions(&self) -> Result<Vec<String>> {
        let mut ids = self.installed_ids()?;
        ids.retain(|id| loaders::describe(&self.paths, id).is_none());
        Ok(ids)
    }

    fn installed_ids(&self) -> Result<Vec<String>> {
        let dir = self.paths.versions();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut ids = Vec::new();
        for entry in std::fs::read_dir(&dir).at(&dir)? {
            let entry = entry.at(&dir)?;
            if !entry.file_type().at(entry.path())?.is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            if self.is_installed(&id) {
                ids.push(id);
            }
        }
        ids.sort();
        Ok(ids)
    }

    /// Установлена ли версия целиком (последняя установка дошла до конца).
    pub fn is_installed(&self, id: &str) -> bool {
        let here = self.paths.install_marker(id).is_file() && self.paths.version_json(id).is_file();
        // Версию игры, на которой стоит загрузчик, могли удалить отдельно.
        here && loaders::describe(&self.paths, id).is_none_or(|d| self.paths.version_json(&d.game_version).is_file())
    }

    // ---- моды, ресурспаки, шейдеры ----
    // Действия с файлами в папке — в модуле `content`, здесь только то, чему нужна сеть.

    /// Поиск на Modrinth: только то, что подходит версии игры и загрузчику.
    pub async fn search_content(&self, place: &ContentPlace, kind: ContentKind, query: &str, offset: u32) -> Result<SearchPage> {
        self.modrinth.search(&self.http, place, kind, query, offset).await
    }

    /// Id проектов Modrinth, которые уже стоят.
    pub async fn installed_projects(&self, place: &ContentPlace, kind: ContentKind) -> Result<Vec<String>> {
        self.modrinth.installed(&self.http, place, kind).await
    }

    /// Ставит проект с Modrinth вместе с тем, без чего он не работает.
    pub async fn install_content(
        &self,
        place: &ContentPlace,
        kind: ContentKind,
        project: &str,
        to_trash: content::ToTrash<'_>,
        progress: ProgressCallback,
        cancel: CancellationToken,
    ) -> Result<InstalledContent> {
        self.modrinth.install(&self.downloader, place, kind, project, to_trash, &progress, &cancel).await
    }

    /// Докачивает моды, которых не хватает уже лежащему.
    pub async fn install_needed(
        &self,
        place: &ContentPlace,
        file: &str,
        to_trash: content::ToTrash<'_>,
        cancel: CancellationToken,
    ) -> Result<InstalledContent> {
        self.modrinth.install_needed(&self.downloader, place, file, to_trash, &cancel).await
    }

    /// Чего не хватает, чтобы заработали шейдеры. `None` — всё есть.
    pub async fn shader_mod(&self, place: &ContentPlace) -> Result<Option<ShaderMod>> {
        self.modrinth.shader_mod(&self.http, place).await
    }

    // ---- готовые сборки ----

    /// `game_version` — только для этой версии игры.
    pub async fn search_packs(&self, query: &str, game_version: Option<&str>, offset: u32) -> Result<SearchPage> {
        self.modrinth.search_packs(&self.http, query, game_version, offset).await
    }

    /// Версии готовой сборки от новых к старым.
    pub async fn pack_versions(&self, project: &str) -> Result<Vec<PackVersion>> {
        self.modrinth.pack_versions(&self.http, project).await
    }

    /// Создаёт сборку по версии с сайта. Содержимое скачает `install_pack`.
    pub async fn create_pack(&self, version: &str, name: &str) -> Result<Instance> {
        self.modrinth.create_pack(&self.http, &self.paths, version, name).await
    }

    /// Скачивает содержимое готовой сборки, если его ещё нет. Возвращает её с уже известным загрузчиком.
    pub async fn install_pack(&self, build: Instance, progress: ProgressCallback, cancel: CancellationToken) -> Result<Instance> {
        let loaders = (&self.loader_catalog, &self.loader_endpoints);
        self.modrinth.install_pack(&self.downloader, &self.paths, loaders, build, &progress, &cancel).await
    }

    // ---- загрузчики модов ----

    /// Какие загрузчики модов есть для версии игры. Сайт, который не ответил, виден по пустому списку версий.
    pub async fn loader_choices(&self, game_version: &str) -> Vec<LoaderChoice> {
        self.loader_catalog.choices(&self.http, &self.loader_endpoints, game_version).await
    }

    /// Id версии, которую ставить и запускать для сборки. Дальше с ним работают как с обычной версией.
    pub fn prepare_build(&self, build: &Instance) -> Result<String> {
        if let Some(loader) = &build.loader {
            loaders::register(&self.paths, &build.version_id, loader)?;
        }
        Ok(build.launch_id())
    }

    /// Версия игры, на которой стоит версия с загрузчиком; для обычной — она сама.
    pub fn game_version(&self, id: &str) -> String {
        loaders::describe(&self.paths, id).map_or_else(|| id.to_string(), |d| d.game_version)
    }

    /// Убирает версии с загрузчиками, на которых не осталось сборок. Миров и модов в них нет.
    pub async fn remove_unused_loaders(&self) -> Result<()> {
        let used: Vec<String> = self.instances()?.iter().map(Instance::launch_id).collect();
        let dir = self.paths.versions();
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            if !used.contains(&id) && loaders::describe(&self.paths, &id).is_some() {
                self.delete_version(&id).await?;
            }
        }
        Ok(())
    }

    /// Читает версию с диска (без сети). Подходит и для версий, добавленных не лаунчером.
    pub fn load_version(&self, id: &str) -> Result<ResolvedVersion> {
        version::load_resolved(&self.paths, &self.platform, id)
    }

    /// «Кнопка Играть»: если версия установлена, мгновенно загружает её с диска (работает без интернета),
    /// иначе устанавливает.
    pub async fn ensure_installed(
        &self,
        id: &str,
        progress: ProgressCallback,
        cancel: CancellationToken,
    ) -> Result<ResolvedVersion> {
        // Отметка об установке могла пережить сами файлы (чистка диска, антивирус, удаление папок руками).
        if self.is_installed(id) {
            let version = self.load_version(id)?;
            if install::files_present(&self.paths, &version).await && self.local_files_present(id, &version) {
                if self.resolve_java(&version).await.is_err() {
                    // Папку Java удалили. Не вышло вернуть (нет сети, нет рантайма для этой системы) — не беда:
                    // в настройках может быть указана своя Java, а если нет, запуск сам сообщит об этом.
                    if let Err(err) = self.ensure_java(&version, &progress, &cancel).await {
                        tracing::warn!(%err, "java runtime could not be restored");
                    }
                }
                return Ok(version);
            }
            tracing::warn!(%id, "some files are gone since the installation, restoring them");
        }
        self.install_version(id, progress, cancel).await
    }

    /// Файлы Forge, которых нет в сети: их собирает или приносит установщик.
    fn local_files_present(&self, id: &str, version: &ResolvedVersion) -> bool {
        let mut local = version.libraries.iter().filter(|lib| lib.file.is_none());
        loaders::describe(&self.paths, id).is_none() || local.all(|lib| self.paths.library_path(&lib.path).is_file())
    }

    /// Скачивает манифест (и манифесты родителей), затем все файлы версии и Java. Безопасно повторять:
    /// целые файлы пропускаются (проверка по размеру).
    pub async fn install_version(
        &self,
        id: &str,
        progress: ProgressCallback,
        cancel: CancellationToken,
    ) -> Result<ResolvedVersion> {
        self.install_inner(id, &self.downloader, false, progress, cancel).await
    }

    /// «Проверить файлы игры»: как установка, но у каждого файла проверяется SHA1, а не только размер;
    /// рантайм Java тоже перепроверяется. Битые файлы скачиваются заново.
    pub async fn repair_version(
        &self,
        id: &str,
        progress: ProgressCallback,
        cancel: CancellationToken,
    ) -> Result<ResolvedVersion> {
        let strict = self.downloader.clone().with_verify(VerifyMode::Full);
        self.install_inner(id, &strict, true, progress, cancel).await
    }

    async fn install_inner(
        &self,
        id: &str,
        downloader: &Downloader,
        repair: bool,
        progress: ProgressCallback,
        cancel: CancellationToken,
    ) -> Result<ResolvedVersion> {
        let _guard = tokio::select! {
            guard = self.install_lock.lock() => guard,
            _ = cancel.cancelled() => return Err(CoreError::Cancelled),
        };

        checked_id(id)?;
        progress(ProgressEvent::Stage { stage: InstallStage::ResolvingVersion });
        let manifest = match download::or_cancelled(&cancel, self.fetch_version_list()).await? {
            Ok(manifest) => manifest,
            // Список версий недоступен, но есть вчерашний: адреса в нём те же, для установки его хватает.
            Err(err) => match self.cached_version_list()? {
                Some(cached) => cached,
                None => return Err(err),
            },
        };

        let installer = match loaders::describe(&self.paths, id) {
            Some(loader) => {
                loaders::prepare(&self.loader_endpoints, &self.paths, downloader, id, &loader, &cancel).await?
            }
            None => None,
        };

        // Цепочка манифестов: сама версия → inheritsFrom (или jar) → ...
        let mut next = Some(id.to_string());
        let mut steps = 0;
        while let Some(current) = next.take() {
            steps += 1;
            if steps > 8 {
                return Err(CoreError::InvalidManifest(format!("inheritance chain of '{id}' is too deep")));
            }
            checked_id(&current)?; // `inheritsFrom` приходит из файла и становится частью пути
            self.ensure_version_json(&current, &manifest, downloader, &cancel).await?;
            let raw = version::read_raw(&self.paths.version_json(&current))?;
            next = raw.inherits_from.or(raw.jar.filter(|jar| *jar != current));
        }

        let resolved = self.load_version(id)?;
        install::install_files_with(&self.resources_url, &self.paths, downloader, &resolved, &progress, &cancel).await?;

        // Java нужной версии. Если Mojang не выпускает рантайм для этой платформы, это не ошибка
        // установки: при запуске ядро поищет Java, установленную в системе.
        if repair {
            runtime::invalidate(&self.paths, &resolved.java_requirement().component);
        }
        match self.ensure_java_with(downloader, &resolved, &progress, &cancel).await {
            Ok(java) => tracing::info!(java = %java.display(), "java runtime is ready"),
            Err(err @ CoreError::JavaRuntimeUnavailable { .. }) => {
                tracing::warn!(%err, "falling back to system Java at launch time");
            }
            Err(err) => return Err(err),
        }

        if let Some(installer) = installer {
            let java = self.resolve_java(&resolved).await?;
            let java = (java.as_path(), resolved.java_requirement().major_version);
            installer.run(&self.paths, &self.platform, downloader, java, &progress, &cancel).await?;
            loaders::clean(&self.paths, id)?;
        }

        let marker = self.paths.install_marker(id);
        tokio::fs::write(&marker, format!("{}\n", env!("CARGO_PKG_VERSION"))).await.at(&marker)?;
        progress(ProgressEvent::Stage { stage: InstallStage::Done });
        Ok(resolved)
    }

    async fn ensure_version_json(
        &self,
        id: &str,
        manifest: &VersionManifest,
        downloader: &Downloader,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let dest = self.paths.version_json(id);
        match manifest.find(id) {
            // Ванильная версия: скачиваем/проверяем по sha1 из манифеста.
            Some(entry) => {
                let task = DownloadTask { url: entry.url.clone(), dest, sha1: entry.sha1.clone(), size: None };
                downloader.download_all(vec![task], &noop_progress(), cancel).await
            }
            // Не из Mojang (Fabric, Forge...): манифест должен уже лежать на диске.
            None if dest.exists() => Ok(()),
            None => Err(CoreError::VersionNotFound(id.to_string())),
        }
    }

    // ---- удаление и обслуживание ----

    /// Удаляет файлы версии. Библиотеки, ассеты и Java общие для всех версий и остаются.
    /// Миры и настройки игрока не трогает: они лежат в игровых папках.
    pub async fn delete_version(&self, id: &str) -> Result<()> {
        checked_id(id)?;
        let _guard = self.install_lock.lock().await;
        let dir = self.paths.version_dir(id);
        if !dir.exists() {
            return Ok(());
        }
        // Сначала отметка: если удаление прервётся, версия не будет считаться установленной.
        let _ = tokio::fs::remove_file(self.paths.install_marker(id)).await;
        tokio::fs::remove_dir_all(&dir).await.at(&dir)
    }

    pub fn instances(&self) -> Result<Vec<Instance>> {
        instances::list(&self.paths)
    }

    pub fn instance(&self, id: &str) -> Result<Instance> {
        instances::get(&self.paths, id)
    }

    /// Игровая папка обычной версии.
    pub fn plain_game_dir(&self, version_id: &str) -> Result<PathBuf> {
        checked_id(version_id)?;
        Ok(self.paths.instance_dir(version_id))
    }

    /// Раскладывает файлы прежних версий лаунчера по папкам версий. Нужно один раз, повторный вызов ничего не меняет.
    /// `recent` — обычные версии от недавно запущенных к давним, `to_trash` убирает папку в корзину.
    pub fn separate_folders(&self, recent: &[String], to_trash: impl Fn(&Path) -> std::io::Result<()>) -> Result<()> {
        old_layout::separate(&self.paths, recent, &self.installed_versions()?, to_trash)
    }

    /// Новая сборка со своей папкой. Сама игра ставится отдельно (`ensure_installed`).
    pub fn create_instance(&self, name: &str, version_id: &str, loader: Option<Loader>) -> Result<Instance> {
        instances::create(&self.paths, name, version_id, loader, None)
    }

    pub fn update_instance(&self, id: &str, name: &str, max_memory_mb: Option<u32>) -> Result<Instance> {
        instances::update(&self.paths, id, name, max_memory_mb)
    }

    /// «Починить лаунчер»: убирает обрывки загрузок и устаревший кэш, затем полностью проверяет каждую
    /// установленную версию вместе с её Java. Миры, сборки и настройки не трогает.
    pub async fn repair_launcher(&self, progress: ProgressCallback, cancel: CancellationToken) -> Result<RepairReport> {
        self.remove_unused_loaders().await?;
        let versions = self.installed_ids()?;
        let removed_leftovers = {
            let _guard = download::or_cancelled(&cancel, self.install_lock.lock()).await?;
            let roots = [self.paths.libraries(), self.paths.assets(), self.paths.versions(), self.paths.runtimes()];
            tokio::task::spawn_blocking(move || roots.iter().map(|root| remove_leftovers(root)).sum())
                .await
                .map_err(|e| CoreError::Io(std::io::Error::other(e)))?
        };
        for id in &versions {
            self.repair_version(id, progress.clone(), cancel.clone()).await?;
        }
        Ok(RepairReport { checked_versions: versions.len(), removed_leftovers })
    }

    // ---- Java ----

    /// Устанавливает рантайм Java, нужный версии (если его ещё нет), и возвращает путь к `java`.
    pub async fn ensure_java(
        &self,
        version: &ResolvedVersion,
        progress: &ProgressCallback,
        cancel: &CancellationToken,
    ) -> Result<PathBuf> {
        self.ensure_java_with(&self.downloader, version, progress, cancel).await
    }

    async fn ensure_java_with(
        &self,
        downloader: &Downloader,
        version: &ResolvedVersion,
        progress: &ProgressCallback,
        cancel: &CancellationToken,
    ) -> Result<PathBuf> {
        let component = version.java_requirement().component;
        runtime::ensure_runtime_from(
            &self.runtime_index_url,
            &self.paths,
            downloader,
            &self.platform,
            &component,
            progress,
            cancel,
        )
        .await
    }

    /// Какую Java использовать: рантайм Mojang (если установлен), иначе подходящая из системы.
    async fn resolve_java(&self, version: &ResolvedVersion) -> Result<PathBuf> {
        let requirement = version.java_requirement();
        if let Some(path) = runtime::installed_runtime(&self.paths, &requirement.component) {
            return Ok(path);
        }
        Ok(java::find_java(requirement.major_version, &[self.paths.runtimes()]).await?.path)
    }

    // ---- запуск ----

    /// Находит Java, готовит игровую папку и собирает команду запуска, но не запускает её
    /// (удобно для предпросмотра и отладки).
    pub async fn prepare_launch(
        &self,
        version: &ResolvedVersion,
        account: &Account,
        game_dir: &Path,
        settings: &LaunchSettings,
    ) -> Result<LaunchCommand> {
        // Приоритет: путь из настроек → рантайм Mojang → Java из системы.
        let java_path = match &settings.java_path {
            Some(path) => path.clone(),
            None => self.resolve_java(version).await?,
        };
        tokio::fs::create_dir_all(game_dir).await.at(game_dir)?;

        let asset_layout = install::asset_layout(&self.paths, version).await?;
        install::materialize_game_resources(&self.paths, version, game_dir).await?;

        let mut command = launch::build_command(&launch::LaunchInputs {
            paths: &self.paths,
            platform: &self.platform,
            version,
            account,
            game_dir,
            java_path: &java_path,
            settings,
            asset_layout,
        })?;
        command.env = launch::legacy_home::environment(&self.paths, version, game_dir)?;
        Ok(command)
    }

    /// Собирает команду и запускает игру. Строки вывода игры приходят в `on_log`.
    /// Для приложения с окном удобнее [`GameManager::start`].
    pub async fn launch(
        &self,
        version: &ResolvedVersion,
        account: &Account,
        game_dir: &Path,
        settings: &LaunchSettings,
        on_log: LogCallback,
    ) -> Result<GameProcess> {
        let command = self.prepare_launch(version, account, game_dir, settings).await?;
        launch::spawn_game(&command, on_log)
    }
}

/// Итог «починки лаунчера».
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairReport {
    pub checked_versions: usize,
    pub removed_leftovers: usize,
}

/// Id версии становится именем папки, а приходит он от интерфейса или из чужого файла.
fn checked_id(id: &str) -> Result<()> {
    mojang::resolve::checked_file_name(id.to_string()).map(|_| ()).map_err(|_| CoreError::InvalidName(id.to_string()))
}

/// Удаляет недокачанные `*.part`, оставшиеся после обрыва или закрытия лаунчера.
fn remove_leftovers(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut removed = 0;
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() {
            removed += remove_leftovers(&path);
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "part") && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}
