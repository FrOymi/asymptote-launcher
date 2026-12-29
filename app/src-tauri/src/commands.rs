//! Команды, которые вызывает интерфейс (`src/lib/api.ts`). Логика — в ядре, здесь только связка.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use asymptote_core::content::{self, modpack};
use asymptote_core::{
    AuthFailure, CancellationToken, ContentItem, ContentKind, ContentPlace, CoreError, DeviceCode, GameEvent, GameEventCallback, GameId, Instance, Loader,
    LoaderChoice, MicrosoftSession, PlayerProfile,
    InstalledContent, PackVersion, ProgressCallback, ProgressEvent, RepairReport, SearchPage, ShaderMod, VersionManifest,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::config;
use crate::error::{AppError, AppResult};
use crate::folders;
use crate::login_window;
use crate::settings::{recommended_memory, AfterLaunch, Language, Mode, Settings};
use crate::state::{lock, AppState, PendingLogin, REPAIR_JOB, UPDATE_JOB};
use crate::update;

// ---- что можно запустить ----

/// Обычная версия (`v:1.21.4`) или сборка (`b:moya-sborka`). На фронтенде это просто строка-ключ.
enum Target {
    Version(String),
    Build(String),
}

impl Target {
    fn parse(key: &str) -> AppResult<Self> {
        match key.split_once(':') {
            Some(("v", id)) => Ok(Self::Version(id.to_string())),
            Some(("b", id)) => Ok(Self::Build(id.to_string())),
            _ => Err(AppError::new("invalid_name", key)),
        }
    }

    fn game_dir(&self, state: &AppState) -> AppResult<PathBuf> {
        let core = state.core();
        Ok(match self {
            Self::Version(id) => core.plain_game_dir(id)?,
            Self::Build(id) => core.paths().instance_dir(&core.instance(id)?.id),
        })
    }

    fn place(&self, state: &AppState) -> AppResult<ContentPlace> {
        let core = state.core();
        let (game_version, loader) = match self {
            Self::Version(id) => (id.clone(), None),
            Self::Build(id) => {
                let build = core.instance(id)?;
                (build.version_id, build.loader.map(|loader| loader.kind))
            }
        };
        Ok(ContentPlace { game_dir: self.game_dir(state)?, game_version, loader })
    }

    /// Докачивает содержимое готовой сборки, если его ещё нет: до этого неизвестно, какой загрузчик ставить.
    async fn complete(&self, state: &AppState, job: &Job<'_>, app: &AppHandle) -> AppResult<()> {
        if let Self::Build(id) = self {
            let core = state.core();
            core.install_pack(core.instance(id)?, job.progress(app), job.cancel.clone()).await?;
        }
        Ok(())
    }

    /// Id версии для установки и запуска (у сборки с модами он свой) и память, заданная сборке.
    fn version(&self, state: &AppState) -> AppResult<(String, Option<u32>)> {
        let core = state.core();
        Ok(match self {
            Self::Version(id) => (id.clone(), None),
            Self::Build(id) => {
                let build = core.instance(id)?;
                (core.prepare_build(&build)?, build.max_memory_mb)
            }
        })
    }
}

// ---- события ----

#[derive(Clone, Serialize)]
struct JobEvent {
    target: String,
    #[serde(flatten)]
    event: ProgressEvent,
}

#[derive(Clone, Serialize)]
struct TargetGameEvent {
    target: String,
    #[serde(flatten)]
    event: GameEvent,
}

/// Регистрирует загрузку, чтобы её можно было отменить; при выходе из команды убирает запись сама.
struct Job<'a> {
    state: &'a AppState,
    key: String,
    cancel: CancellationToken,
}

impl<'a> Job<'a> {
    fn start(state: &'a AppState, key: &str) -> AppResult<Self> {
        let cancel = CancellationToken::new();
        let mut jobs = lock(&state.jobs);
        if jobs.contains_key(key) {
            return Err(AppError::busy("already in progress"));
        }
        jobs.insert(key.to_string(), cancel.clone());
        Ok(Self { state, key: key.to_string(), cancel })
    }

    fn progress(&self, app: &AppHandle) -> ProgressCallback {
        let (app, target) = (app.clone(), self.key.clone());
        Arc::new(move |event| {
            let _ = app.emit("job", JobEvent { target: target.clone(), event });
        })
    }
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        lock(&self.state.jobs).remove(&self.key);
    }
}

// ---- запуск интерфейса ----
//
// Обычные команды Tauri выполняет в главном потоке: одна зависшая остановила бы и окно, и все остальные. Поэтому всё,
// что трогает диск или другие программы, помечено `async`.

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    installed: Vec<String>,
    builds: Vec<LibraryBuild>,
}

#[derive(Serialize)]
pub struct LibraryBuild {
    #[serde(flatten)]
    build: Instance,
    /// Всё скачано: можно играть без интернета.
    installed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningGame {
    game_id: GameId,
    target: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    settings: Settings,
    library: Library,
    manifest: Option<VersionManifest>,
    account: Option<PlayerProfile>,
    running: Vec<RunningGame>,
    data_dir: String,
    /// В пути есть кириллица: старые версии игры могут не запуститься.
    non_ascii_path: bool,
    microsoft_ready: bool,
    total_memory_mb: u32,
    recommended_memory_mb: u32,
    /// `windows`, `osx` или `linux`.
    os: String,
    system_language: Language,
    app_version: &'static str,
}

fn read_library(state: &AppState) -> AppResult<Library> {
    let core = state.core();
    let builds = core.instances()?.into_iter().map(|build| LibraryBuild { installed: !build.is_pending() && core.is_installed(&build.launch_id()), build }).collect();
    Ok(Library { installed: core.installed_versions()?, builds })
}

/// Всё, что нужно первому экрану, одним запросом и без сети.
#[tauri::command(async)]
pub fn bootstrap(state: State<'_, AppState>) -> AppResult<Bootstrap> {
    let core = state.core();
    let running = lock(&state.running).iter().map(|(id, target)| RunningGame { game_id: *id, target: target.clone() }).collect();
    Ok(Bootstrap {
        settings: state.settings(),
        library: read_library(&state)?,
        manifest: core.cached_version_list()?,
        account: state.accounts.profile(),
        running,
        data_dir: core.paths().root().display().to_string(),
        non_ascii_path: core.paths().has_non_ascii(),
        microsoft_ready: !config::ms_client_id().is_empty(),
        total_memory_mb: state.total_memory_mb,
        recommended_memory_mb: recommended_memory(state.total_memory_mb),
        os: core.platform().os.clone(),
        system_language: Language::system(),
        app_version: env!("CARGO_PKG_VERSION"),
    })
}

/// Номер новой версии лаунчера, если она вышла.
#[tauri::command]
pub async fn check_update(app: AppHandle, state: State<'_, AppState>) -> AppResult<Option<String>> {
    let found = update::check(&app).await?;
    let version = found.as_ref().map(|update| update.version.clone());
    *lock(&state.update) = found;
    Ok(version)
}

/// Скачивает найденную версию, запускает её установку и закрывает лаунчер.
#[tauri::command]
pub async fn install_update(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    let found = lock(&state.update).clone().ok_or_else(|| AppError::new("network", "no update was found"))?;
    let job = Job::start(&state, UPDATE_JOB)?;
    // Установщик закроет лаунчер, а с ним оборвались бы загрузки и связь с игрой.
    let idle = || {
        let free = lock(&state.jobs).len() == 1 && lock(&state.running).is_empty();
        if free { Ok(()) } else { Err(AppError::busy("a download or a game is in progress")) }
    };
    idle()?;
    let progress = job.progress(&app);
    let show = |done_bytes, total_bytes| progress(ProgressEvent::Download { done_files: 0, total_files: 1, done_bytes, total_bytes });
    let installer = tokio::select! {
        installer = update::download(&found, show) => installer?,
        () = job.cancel.cancelled() => return Err(CoreError::Cancelled.into()),
    };
    idle()?;
    update::launch(state.home(), &installer, state.settings().language())?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub async fn refresh_versions(state: State<'_, AppState>) -> AppResult<VersionManifest> {
    Ok(state.core().fetch_version_list().await?)
}

/// Какие загрузчики модов можно поставить на эту версию игры.
#[tauri::command]
pub async fn loader_choices(state: State<'_, AppState>, version_id: String) -> AppResult<Vec<LoaderChoice>> {
    Ok(state.core().loader_choices(&version_id).await)
}

#[tauri::command(async)]
pub fn library(state: State<'_, AppState>) -> AppResult<Library> {
    read_library(&state)
}

/// Папка данных здесь не меняется (для неё `pick_data_dir`), а онлайн-режим требует аккаунта.
#[tauri::command(async)]
pub fn save_settings(state: State<'_, AppState>, settings: Settings) -> AppResult<()> {
    let has_account = state.accounts.profile().is_some();
    state.update_settings(|current| {
        let (data_dir, last_played) = (current.data_dir.take(), std::mem::take(&mut current.last_played));
        *current = Settings { data_dir, last_played, ..settings };
        if !has_account {
            current.mode = Mode::Offline;
        }
    })?;
    Ok(())
}

// ---- игра ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayResult {
    game_id: GameId,
    /// Microsoft недоступен: игра запущена без доступа к серверам с проверкой аккаунта.
    disconnected: bool,
}

#[tauri::command]
pub async fn play(app: AppHandle, state: State<'_, AppState>, target: String) -> AppResult<PlayResult> {
    let what = Target::parse(&target)?;
    let job = Job::start(&state, &target)?;
    let game_dir = what.game_dir(&state)?;
    if lock(&state.running).values().any(|running| *running == target) {
        return Err(AppError::busy("already running"));
    }
    content_ready(&state, &target, &job.cancel).await?;
    what.complete(&state, &job, &app).await?;
    let (version_id, build_memory) = what.version(&state)?;
    let core = state.core();
    let (account, disconnected) = state.account().await?;
    let version = core.ensure_installed(&version_id, job.progress(&app), job.cancel.clone()).await?;
    content_ready(&state, &target, &job.cancel).await?; // пока ставилась игра, могли выбрать ещё моды

    let settings = state.settings();
    let launch = settings.launch_settings(build_memory, state.total_memory_mb);
    let on_event: GameEventCallback = {
        let (app, target) = (app.clone(), target.clone());
        Arc::new(move |event| on_game_event(&app, &target, event))
    };
    let game_id = state.games.start(&core, &version, &account, &game_dir, &launch, on_event).await?;

    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    state.update_settings(|s| {
        s.last_played.insert(target, now);
    })?;
    Ok(PlayResult { game_id, disconnected })
}

fn on_game_event(app: &AppHandle, target: &str, event: GameEvent) {
    let state = app.state::<AppState>();
    let hide = state.settings().after_launch == AfterLaunch::Hide;
    let window = app.get_webview_window("main");
    match &event {
        GameEvent::Started { game_id, .. } => {
            lock(&state.running).insert(*game_id, target.to_string());
        }
        // Прячемся, только когда игру уже видно: до этого лаунчер показывает, что запуск идёт.
        GameEvent::WindowShown { .. } => {
            if let Some(window) = window.filter(|_| hide) {
                let _ = window.hide();
            }
        }
        GameEvent::Exited { game_id, .. } => {
            let last = {
                let mut running = lock(&state.running);
                running.remove(game_id);
                running.is_empty()
            };
            // Настройку могли сменить, пока игра шла, поэтому возвращаем окно в любом случае.
            if let Some(window) = window.filter(|_| last) {
                let _ = window.show();
            }
        }
        GameEvent::Log { .. } => {}
    }
    let _ = app.emit("game", TargetGameEvent { target: target.to_string(), event });
}

/// Поставить, ничего не запуская; `repair` — проверить каждый файл.
#[tauri::command]
pub async fn install(app: AppHandle, state: State<'_, AppState>, target: String, repair: bool) -> AppResult<()> {
    let what = Target::parse(&target)?;
    let job = Job::start(&state, &target)?;
    what.complete(&state, &job, &app).await?;
    let (version_id, _) = what.version(&state)?;
    if repair && version_is_running(&state, &version_id)? {
        return Err(AppError::busy("the version is running"));
    }
    let core = state.core();
    if repair {
        core.repair_version(&version_id, job.progress(&app), job.cancel.clone()).await?;
    } else {
        core.ensure_installed(&version_id, job.progress(&app), job.cancel.clone()).await?;
    }
    Ok(())
}

#[tauri::command]
pub fn cancel_job(state: State<'_, AppState>, target: String) {
    if let Some(cancel) = lock(&state.jobs).get(&target) {
        cancel.cancel();
    }
}

#[tauri::command]
pub fn kill_game(state: State<'_, AppState>, game_id: GameId) -> bool {
    state.games.kill(game_id)
}

/// Запущена ли версия — сама по себе или внутри сборки, пусть даже с модами: её файлы сейчас нельзя трогать.
fn version_is_running(state: &AppState, version_id: &str) -> AppResult<bool> {
    let core = state.core();
    let wanted = core.game_version(version_id);
    Ok(state.games.running().iter().any(|game| core.game_version(&game.version) == wanted))
}

/// Ждёт, пока докачаются моды этой сборки: с модом, которому ещё не скачали нужное, игра не запустится.
async fn content_ready(state: &AppState, target: &str, cancel: &CancellationToken) -> AppResult<()> {
    let content = format!("{target}/");
    loop {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled.into());
        }
        if !lock(&state.jobs).keys().any(|key| key.starts_with(&content)) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn target_is_busy(state: &AppState, target: &str) -> bool {
    let content = format!("{target}/"); // так начинаются ключи установки модов
    lock(&state.jobs).keys().any(|key| key == target || key.starts_with(&content)) || lock(&state.running).values().any(|running| running == target)
}

// ---- удаление и сборки ----

/// `with_worlds` — вместе с игровой папкой (миры, моды, настройки): она уходит в корзину.
#[tauri::command]
pub async fn delete_version(state: State<'_, AppState>, id: String, with_worlds: bool) -> AppResult<()> {
    if version_is_running(&state, &id)? || !lock(&state.jobs).is_empty() {
        return Err(AppError::busy("the version is in use"));
    }
    let core = state.core();
    core.delete_version(&id).await?;
    if with_worlds {
        move_to_trash(core.plain_game_dir(&id)?).await?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn create_build(state: State<'_, AppState>, name: String, version_id: String, loader: Option<Loader>) -> AppResult<Instance> {
    Ok(state.core().create_instance(&name, &version_id, loader)?)
}

#[tauri::command(async)]
pub fn update_build(state: State<'_, AppState>, id: String, name: String, max_memory_mb: Option<u32>) -> AppResult<Instance> {
    Ok(state.core().update_instance(&id, &name, max_memory_mb)?)
}

/// Папка сборки с мирами и модами уходит в корзину системы: случайное удаление можно отменить.
#[tauri::command]
pub async fn delete_build(state: State<'_, AppState>, id: String) -> AppResult<()> {
    if target_is_busy(&state, &format!("b:{id}")) {
        return Err(AppError::busy("the build is in use"));
    }
    let core = state.core();
    let build = core.instance(&id)?;
    move_to_trash(core.paths().instance_dir(&build.id)).await?;
    // Другая загрузка может идти долго, ждать её незачем: лишнее уберёт «Починить лаунчер».
    if build.loader.is_some() && lock(&state.jobs).is_empty() {
        if let Err(err) = core.remove_unused_loaders().await {
            tracing::warn!(%err, "cannot remove the unused loader");
        }
    }
    Ok(())
}

async fn move_to_trash(dir: PathBuf) -> AppResult<()> {
    if !dir.exists() {
        return Ok(());
    }
    let result = tokio::task::spawn_blocking(move || trash::delete(dir)).await;
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(AppError::new("trash", err.to_string())),
        Err(err) => Err(AppError::new("trash", err.to_string())),
    }
}

// ---- моды, ресурспаки, шейдеры ----

#[tauri::command(async)]
pub fn content(state: State<'_, AppState>, target: String, kind: ContentKind) -> AppResult<Vec<ContentItem>> {
    Ok(content::list(&Target::parse(&target)?.place(&state)?, kind)?)
}

#[derive(Serialize)]
pub struct AddedContent {
    /// Куда попали файлы, по одному на файл.
    added: Vec<ContentKind>,
    /// Почему не вышло с остальными (первая причина).
    error: Option<AppError>,
}

/// Копирует перетащенные в окно файлы, каждый в свою папку.
#[tauri::command(async)]
pub fn add_content(state: State<'_, AppState>, target: String, paths: Vec<PathBuf>) -> AppResult<AddedContent> {
    let place = Target::parse(&target)?.place(&state)?;
    let mut result = AddedContent { added: Vec::new(), error: None };
    for path in paths {
        match content::add(&place, &path, &trash_file) {
            Ok(kind) => result.added.push(kind),
            Err(err) => result.error = result.error.or(Some(err.into())),
        }
    }
    Ok(result)
}

fn trash_file(path: &Path) -> std::io::Result<()> {
    trash::delete(path).map_err(std::io::Error::other)
}

/// Файлы идущей игры не трогаем: Java держит их открытыми.
fn check_not_running(state: &AppState, target: &str) -> AppResult<()> {
    if lock(&state.running).values().any(|running| running == target) {
        return Err(AppError::busy("the game is running"));
    }
    Ok(())
}

#[tauri::command(async)]
pub fn enable_mod(state: State<'_, AppState>, target: String, file: String, enabled: bool) -> AppResult<()> {
    check_not_running(&state, &target)?;
    Ok(content::set_enabled(&Target::parse(&target)?.place(&state)?, &file, enabled)?)
}

/// Файл уходит в корзину.
#[tauri::command]
pub async fn remove_content(state: State<'_, AppState>, target: String, kind: ContentKind, file: String) -> AppResult<()> {
    check_not_running(&state, &target)?;
    move_to_trash(content::existing_file(&Target::parse(&target)?.place(&state)?, kind, &file)?).await
}

#[tauri::command]
pub async fn search_content(state: State<'_, AppState>, target: String, kind: ContentKind, query: String, offset: u32) -> AppResult<SearchPage> {
    let place = Target::parse(&target)?.place(&state)?;
    Ok(state.core().search_content(&place, kind, &query, offset).await?)
}

/// Id проектов с сайта, которые уже стоят.
#[tauri::command]
pub async fn installed_projects(state: State<'_, AppState>, target: String, kind: ContentKind) -> AppResult<Vec<String>> {
    let place = Target::parse(&target)?.place(&state)?;
    Ok(state.core().installed_projects(&place, kind).await?)
}

/// Ход загрузки приходит событием `job` с ключом `<target>/<project>`, по нему же её отменяют.
#[tauri::command]
pub async fn install_content(app: AppHandle, state: State<'_, AppState>, target: String, kind: ContentKind, project: String) -> AppResult<InstalledContent> {
    let place = Target::parse(&target)?.place(&state)?;
    let job = Job::start(&state, &format!("{target}/{project}"))?;
    Ok(state.core().install_content(&place, kind, &project, &trash_file, job.progress(&app), job.cancel.clone()).await?)
}

/// Докачивает моды, без которых не работает этот. Ключ загрузки — `<target>/<file>`.
#[tauri::command]
pub async fn install_needed(state: State<'_, AppState>, target: String, file: String) -> AppResult<InstalledContent> {
    check_not_running(&state, &target)?;
    let place = Target::parse(&target)?.place(&state)?;
    let job = Job::start(&state, &format!("{target}/{file}"))?;
    Ok(state.core().install_needed(&place, &file, &trash_file, job.cancel.clone()).await?)
}

/// Мод, которого не хватает для шейдеров.
#[tauri::command]
pub async fn shader_mod(state: State<'_, AppState>, target: String) -> AppResult<Option<ShaderMod>> {
    let place = Target::parse(&target)?.place(&state)?;
    Ok(state.core().shader_mod(&place).await?)
}

/// Страница проекта в браузере. Адрес собирает ядро, чтобы команда не могла открыть что угодно.
#[tauri::command(async)]
pub fn open_project(app: AppHandle, kind: ContentKind, project: String) -> AppResult<()> {
    let url = content::modrinth::project_page(kind, &project)?;
    app.opener().open_url(url, None::<&str>).map_err(|err| AppError::new("io", err.to_string()))
}

// ---- готовые сборки ----

#[tauri::command]
pub async fn search_packs(state: State<'_, AppState>, query: String, game_version: Option<String>, offset: u32) -> AppResult<SearchPage> {
    Ok(state.core().search_packs(&query, game_version.as_deref(), offset).await?)
}

#[tauri::command]
pub async fn pack_versions(state: State<'_, AppState>, project: String) -> AppResult<Vec<PackVersion>> {
    Ok(state.core().pack_versions(&project).await?)
}

/// Создаёт сборку без содержимого: его скачает `install` или `play`.
#[tauri::command]
pub async fn create_pack(state: State<'_, AppState>, version: String, name: String) -> AppResult<Instance> {
    Ok(state.core().create_pack(&version, &name).await?)
}

/// Страница готовой сборки в браузере.
#[tauri::command(async)]
pub fn open_pack(app: AppHandle, project: String) -> AppResult<()> {
    let url = modpack::pack_page(&project)?;
    app.opener().open_url(url, None::<&str>).map_err(|err| AppError::new("io", err.to_string()))
}

// ---- обслуживание и папки ----

#[tauri::command]
pub async fn repair_launcher(app: AppHandle, state: State<'_, AppState>) -> AppResult<RepairReport> {
    if !lock(&state.running).is_empty() || !lock(&state.jobs).is_empty() {
        return Err(AppError::busy("a download or a game is in progress"));
    }
    let job = Job::start(&state, REPAIR_JOB)?;
    Ok(state.core().repair_launcher(job.progress(&app), job.cancel.clone()).await?)
}

/// Открывает игровую папку (миры, моды), одну из папок внутри неё (`kind`) или, без `target`, папку лаунчера. Проводник может ответить не сразу
/// (например, показать своё сообщение), поэтому команда не должна выполняться в главном потоке.
#[tauri::command(async)]
pub fn open_folder(app: AppHandle, state: State<'_, AppState>, target: Option<String>, kind: Option<ContentKind>) -> AppResult<()> {
    let dir = match target {
        Some(target) => {
            let place = Target::parse(&target)?.place(&state)?;
            kind.map_or_else(|| place.game_dir.clone(), |kind| place.dir(kind))
        }
        None => state.core().paths().root().to_path_buf(),
    };
    std::fs::create_dir_all(&dir)?;
    app.opener().open_path(folders::real_path(&dir).to_string_lossy(), None::<&str>).map_err(|err| AppError::new("io", err.to_string()))
}

/// Спрашивает новую папку. `false` — пользователь передумал. После `true` интерфейс перечитывает `bootstrap`.
#[tauri::command]
pub async fn pick_data_dir(app: AppHandle, state: State<'_, AppState>) -> AppResult<bool> {
    let Some(dir) = app.dialog().file().blocking_pick_folder().and_then(|path| path.into_path().ok()) else {
        return Ok(false);
    };
    state.set_data_dir(Some(folders::inside_chosen(dir)))?;
    Ok(true)
}

#[tauri::command(async)]
pub fn reset_data_dir(state: State<'_, AppState>) -> AppResult<()> {
    state.set_data_dir(None).map(|_| ())
}

#[derive(Serialize, Deserialize)]
pub struct JavaChoice {
    path: PathBuf,
    major: u32,
}

/// Выбор своей Java. Файл сразу проверяется запуском `java -version`.
#[tauri::command]
pub async fn pick_java(app: AppHandle) -> AppResult<Option<JavaChoice>> {
    let mut dialog = app.dialog().file();
    if cfg!(windows) {
        dialog = dialog.add_filter("java.exe", &["exe"]);
    }
    let Some(path) = dialog.blocking_pick_file().and_then(|path| path.into_path().ok()) else {
        return Ok(None);
    };
    match asymptote_core::java::probe(&path).await {
        Some(java) => Ok(Some(JavaChoice { path: java.path, major: java.major })),
        None => Err(AppError::new("not_java", path.display().to_string())),
    }
}

// ---- вход через Microsoft ----

/// Обновляет вход заранее, при запуске лаунчера: «Играть» не ждёт Microsoft, а об устаревшем входе узнаём сразу.
/// Возвращает профиль: ник могли сменить. Нет связи — не ошибка, останется сохранённый профиль.
#[tauri::command]
pub async fn check_session(state: State<'_, AppState>) -> AppResult<Option<PlayerProfile>> {
    if state.settings().mode == Mode::Online {
        state.account().await?;
    }
    Ok(state.accounts.profile())
}

#[tauri::command]
pub async fn login_start(state: State<'_, AppState>) -> AppResult<DeviceCode> {
    let code = state.core().microsoft_auth(config::ms_client_id())?.start().await?;
    state.begin_login(Some(code.clone()));
    Ok(code)
}

/// Адрес берём из ответа Microsoft, а не от интерфейса, чтобы команда не могла открыть что угодно.
#[tauri::command(async)]
pub fn login_open_page(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    let url = lock(&state.login).as_ref().and_then(|login| login.code.as_ref()).map(|code| code.verification_uri.clone());
    match url.filter(|url| url.starts_with("https://")) {
        Some(url) => app.opener().open_url(url, None::<&str>).map_err(|err| AppError::new("io", err.to_string())),
        None => Err(CoreError::Auth(AuthFailure::CodeExpired).into()),
    }
}

#[derive(Serialize)]
pub struct LoginResult {
    profile: PlayerProfile,
    /// `false` — хранилище паролей недоступно, после перезапуска придётся войти снова.
    remembered: bool,
}

/// Ждёт подтверждения в браузере. Прежний аккаунт заменяется. Режим не меняет: это решает интерфейс, потому что
/// вход из настроек оставляет игрока в офлайне, а вход через переключатель включает онлайн.
#[tauri::command]
pub async fn login_wait(state: State<'_, AppState>) -> AppResult<LoginResult> {
    let Some(PendingLogin { cancel, code: Some(code) }) = lock(&state.login).clone() else {
        return Err(CoreError::Auth(AuthFailure::CodeExpired).into());
    };
    let session = state.core().microsoft_auth(config::ms_client_id())?.wait(&code, &cancel).await?;
    remember_login(&state, session).await
}

/// Вход через отдельное окно со страницей Microsoft. Окно закрывается само при любом исходе; если его закрыл
/// пользователь, вход считается отменённым.
#[tauri::command]
pub async fn login_window(app: AppHandle, state: State<'_, AppState>) -> AppResult<LoginResult> {
    let auth = state.core().microsoft_auth(config::ms_client_id())?;
    let cancel = state.begin_login(None);
    let login = auth.browser_login()?;
    let answer = login_window::ask(&app, &login, &cancel).await?;
    let session = tokio::select! {
        session = auth.finish_browser_login(&login, &answer) => session?,
        _ = cancel.cancelled() => return Err(CoreError::Cancelled.into()),
    };
    remember_login(&state, session).await
}

async fn remember_login(state: &AppState, session: MicrosoftSession) -> AppResult<LoginResult> {
    // Замок до сохранения: иначе обновление прежнего аккаунта, идущее в это время, записалось бы поверх нового.
    let mut current = state.session.lock().await;
    let remembered = state.accounts.save(&session).await?;
    let profile = session.profile.clone();
    *current = Some(session);
    Ok(LoginResult { profile, remembered })
}

#[tauri::command]
pub fn login_cancel(state: State<'_, AppState>) {
    if let Some(login) = lock(&state.login).take() {
        login.cancel.cancel();
    }
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> AppResult<()> {
    let mut session = state.session.lock().await;
    *session = None;
    state.accounts.clear().await;
    state.update_settings(|s| s.mode = Mode::Offline)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn game_waits_for_its_own_mods() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::load(dir.path().to_path_buf()).unwrap();
        let ready = |cancel: CancellationToken| {
            let state = &state;
            async move { tokio::time::timeout(Duration::from_millis(250), content_ready(state, "b:one", &cancel)).await }
        };
        let _other = Job::start(&state, "b:one-2/mod").unwrap();
        assert!(ready(CancellationToken::new()).await.unwrap().is_ok(), "mods of another build do not matter");

        let own = Job::start(&state, "b:one/mod").unwrap();
        assert!(ready(CancellationToken::new()).await.is_err(), "still waiting");
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(ready(cancel).await.unwrap().is_err());
        drop(own);
        assert!(ready(CancellationToken::new()).await.unwrap().is_ok());
    }
}
