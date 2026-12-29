//! Поиск и установка с Modrinth (https://docs.modrinth.com). Ключ для этого не нужен.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::{file_name, files, fingerprint, needs, set_enabled, ContentKind, ContentPlace, Fingerprint, ToTrash, DISABLED};
use crate::download::{fetch_bytes_with_retry, or_cancelled, sha1_of_file, DownloadTask, Downloader};
use crate::error::{CoreError, IoContext, Result};
use crate::loaders::LoaderKind;
use crate::mojang::resolve::checked_file_name;
use crate::progress::{noop_progress, ProgressCallback, ProgressEvent};

pub const API: &str = "https://api.modrinth.com/v2";
/// Сколько находок отдаёт одна страница поиска.
pub const PAGE: u32 = 20;
/// Fabric API и её версия для Quilt: новая работает со всеми модами для той же игры, а старая не подойдёт модам поновее.
const ALWAYS_NEWEST: [&str; 2] = ["P7dR8mSH", "qvIfYCYJ"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoundProject {
    pub id: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub icon: Option<String>,
    pub downloads: u64,
    /// Сюда проект не поставить, но он есть для другой версии или другого загрузчика.
    pub elsewhere: Option<Elsewhere>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Elsewhere {
    pub game_version: String,
    pub loaders: Vec<LoaderKind>,
}

/// Мод, без которого шейдеры не работают. `id` пуст, если для этой версии игры его нет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShaderMod {
    pub id: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchPage {
    pub found: Vec<FoundProject>,
    pub total: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct InstalledContent {
    /// Что поставилось: сначала выбранное, затем нужное ему.
    pub names: Vec<String>,
    /// Нужное, чего для этой версии игры на сайте нет.
    pub missing: Vec<String>,
    /// Стоящие моды, с которыми новый не уживается.
    pub conflicts: Vec<String>,
    /// Из-за этого мод выключен: с ним игра не запустилась бы.
    pub disabled: bool,
}

#[derive(Deserialize)]
pub(super) struct Hits {
    pub hits: Vec<Hit>,
    pub total_hits: u64,
}

#[derive(Deserialize)]
pub(super) struct Hit {
    project_id: String,
    #[serde(default)]
    slug: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    author: String,
    icon_url: Option<String>,
    #[serde(default)]
    downloads: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Version {
    #[serde(default)]
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub version_number: String,
    #[serde(default)]
    pub version_type: String,
    #[serde(default)]
    pub date_published: String,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    pub game_versions: Vec<String>,
    #[serde(default)]
    pub files: Vec<VersionFile>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct VersionFile {
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub primary: bool,
    pub size: u64,
    pub hashes: Hashes,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Hashes {
    pub sha1: String,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Dependency {
    project_id: Option<String>,
    version_id: Option<String>,
    dependency_type: String,
}

pub(crate) struct Modrinth {
    pub api: String,
    hashes: Mutex<HashMap<PathBuf, (Fingerprint, String)>>,
    /// Ставим по одному: у двух модов может быть общая зависимость, и её файл скачивался бы дважды сразу.
    pub lock: tokio::sync::Mutex<()>,
}

impl Default for Modrinth {
    fn default() -> Self {
        Self { api: API.to_string(), hashes: Default::default(), lock: Default::default() }
    }
}

fn site_name(loader: LoaderKind) -> &'static str {
    match loader {
        LoaderKind::Fabric => "fabric",
        LoaderKind::Quilt => "quilt",
        LoaderKind::Forge => "forge",
        LoaderKind::NeoForge => "neoforge",
    }
}

/// Загрузчики, для которых нужен файл. У ресурспаков и шейдеров они ничего не решают.
fn site_loaders(place: &ContentPlace, kind: ContentKind) -> Vec<&'static str> {
    if kind == ContentKind::Mods { place.loaders().iter().map(|l| site_name(*l)).collect() } else { Vec::new() }
}

fn site_type(kind: ContentKind) -> &'static str {
    match kind {
        ContentKind::Mods => "mod",
        ContentKind::ResourcePacks => "resourcepack",
        ContentKind::Shaders => "shader",
    }
}

pub(super) fn checked_id(id: &str) -> Result<&str> {
    let good = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if good { Ok(id) } else { Err(CoreError::InvalidName(id.to_string())) }
}

/// Страница проекта для браузера.
pub fn project_page(kind: ContentKind, id: &str) -> Result<String> {
    Ok(format!("https://modrinth.com/{}/{}", site_type(kind), checked_id(id)?))
}

impl Modrinth {
    pub(super) fn url(&self, path: &str, query: &[(&str, String)]) -> Result<String> {
        let address = format!("{}{path}", self.api);
        Url::parse_with_params(&address, query).map(Into::into).map_err(|_| CoreError::InvalidManifest(format!("bad address {address}")))
    }

    pub(super) async fn get<T: serde::de::DeserializeOwned>(&self, client: &Client, url: String) -> Result<T> {
        Ok(serde_json::from_slice(&fetch_bytes_with_retry(client, &url, 3).await?)?)
    }

    pub async fn search(&self, client: &Client, place: &ContentPlace, kind: ContentKind, query: &str, offset: u32) -> Result<SearchPage> {
        place.need_loader(kind)?;
        let any = vec![vec![format!("project_type:{}", site_type(kind))]];
        let mut facets = any.clone();
        facets.push(vec![format!("versions:{}", place.game_version)]);
        let loaders = site_loaders(place, kind);
        if !loaders.is_empty() {
            facets.push(loaders.iter().map(|loader| format!("categories:{loader}")).collect());
        }
        let query = query.trim();
        if query.is_empty() || offset > 0 {
            let page = self.hits(client, query, &facets, offset, PAGE).await?;
            return Ok(SearchPage { found: page.hits.into_iter().map(FoundProject::from).collect(), total: page.total_hits });
        }

        // Проект могли искать по имени, а он не подходит сюда. Молча показать вместо него дополнения к нему — запутать.
        let (page, anywhere) = tokio::join!(self.hits(client, query, &facets, 0, PAGE), self.hits(client, query, &any, 0, 5));
        let mut page = page?;
        page.exact_first(query, offset);
        let unsuitable = match anywhere.map(|all| all.hits.into_iter().next()) {
            Ok(Some(top)) if top.is_about(query) && !page.hits.iter().any(|hit| hit.project_id == top.project_id || hit.is_named(query)) => {
                match self.elsewhere(client, place, kind, &top.project_id).await {
                    Ok(elsewhere) => elsewhere.map(|elsewhere| FoundProject { elsewhere: Some(elsewhere), ..top.into() }),
                    Err(err) => {
                        tracing::warn!(%err, "cannot find out where the project works");
                        None
                    }
                }
            }
            _ => None,
        };
        let total = page.total_hits;
        Ok(SearchPage { found: unsuitable.into_iter().chain(page.hits.into_iter().map(FoundProject::from)).collect(), total })
    }

    pub(super) async fn hits(&self, client: &Client, query: &str, facets: &[Vec<String>], offset: u32, limit: u32) -> Result<Hits> {
        let query = query.trim();
        let url = self.url("/search", &[
            ("query", query.to_string()),
            ("index", if query.is_empty() { "downloads" } else { "relevance" }.to_string()),
            ("offset", offset.to_string()),
            ("limit", limit.to_string()),
            ("facets", serde_json::to_string(facets)?),
        ])?;
        self.get(client, url).await
    }

    /// Куда проект всё-таки можно поставить. Ближе всего та же версия игры с другим загрузчиком, затем тот же загрузчик.
    async fn elsewhere(&self, client: &Client, place: &ContentPlace, kind: ContentKind, project: &str) -> Result<Option<Elsewhere>> {
        let url = self.url(&format!("/project/{}/version", checked_id(project)?), &[("include_changelog", "false".to_string())])?;
        let versions: Vec<Version> = self.get(client, url).await?;
        let loaders = site_loaders(place, kind);
        let same_loader = |version: &&Version| version.loaders.iter().any(|l| loaders.contains(&l.as_str()));
        let same_game: Vec<&Version> = versions.iter().filter(|version| version.game_versions.contains(&place.game_version)).collect();
        if versions.iter().any(|version| suits(version, place, kind)) {
            return Ok(None);
        }
        // Самая новая версия игры, а не последний выпуск: старые версии мода тоже обновляют.
        let newest = |versions: Vec<&Version>| versions.into_iter().flat_map(|v| v.game_versions.clone()).max_by_key(|v| release_number(v));
        let game_version = if same_game.is_empty() {
            newest(versions.iter().filter(same_loader).collect()).or_else(|| newest(versions.iter().collect()))
        } else {
            Some(place.game_version.clone())
        };
        Ok(game_version.map(|game_version| {
            let there = |name: &str| versions.iter().any(|v| v.game_versions.contains(&game_version) && v.loaders.iter().any(|l| l == name));
            let loaders = LoaderKind::ALL.into_iter().filter(|loader| kind == ContentKind::Mods && there(site_name(*loader))).collect();
            Elsewhere { game_version, loaders }
        }))
    }

    /// Какой мод поставить, чтобы заработали шейдеры. `None` — он уже есть.
    pub async fn shader_mod(&self, client: &Client, place: &ContentPlace) -> Result<Option<ShaderMod>> {
        let present = files(place, ContentKind::Mods)?;
        let optifine = present.iter().any(|path| file_name(path).to_lowercase().contains("optifine"));
        let ids = needs::provided(place, &present);
        if optifine || ids.contains("iris") || ids.contains("oculus") {
            return Ok(None);
        }
        let known: &[(&str, &str)] = match place.loader {
            Some(LoaderKind::Forge) => &[("oculus", "Oculus")],
            Some(LoaderKind::NeoForge) => &[("iris", "Iris"), ("oculus", "Oculus")],
            _ => &[("iris", "Iris")],
        };
        for (project, name) in known {
            if let Some(version) = self.newest(client, place, ContentKind::Mods, project).await? {
                return Ok(Some(ShaderMod { id: Some(version.project_id), name: name.to_string() }));
            }
        }
        Ok(Some(ShaderMod { id: None, name: known[0].1.to_string() }))
    }

    /// Проекты Modrinth, чьи файлы уже лежат в папке, пусть даже их положили руками.
    pub async fn installed(&self, client: &Client, place: &ContentPlace, kind: ContentKind) -> Result<Vec<String>> {
        let mut hashes = Vec::new();
        for path in files(place, kind)? {
            let Some(mark) = fingerprint(&path) else { continue };
            let known = self.known(&path, mark);
            let hash = match known {
                Some(hash) => hash,
                None => {
                    let hash = sha1_of_file(&path).await?;
                    self.hashes().insert(path, (mark, hash.clone()));
                    hash
                }
            };
            hashes.push(hash);
        }
        if hashes.is_empty() {
            return Ok(Vec::new());
        }
        let request = client.post(self.url("/version_files", &[])?).json(&json!({ "hashes": hashes, "algorithm": "sha1" }));
        let known: HashMap<String, Version> = request.timeout(Duration::from_secs(20)).send().await?.error_for_status()?.json().await?;
        let projects: HashSet<String> = known.into_values().map(|version| version.project_id).collect();
        Ok(projects.into_iter().collect())
    }

    fn known(&self, path: &PathBuf, mark: Fingerprint) -> Option<String> {
        self.hashes().get(path).filter(|(at, _)| *at == mark).map(|(_, hash)| hash.clone())
    }

    fn hashes(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, (Fingerprint, String)>> {
        self.hashes.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Самая новая подходящая версия; пробные берём, только если других нет.
    async fn newest(&self, client: &Client, place: &ContentPlace, kind: ContentKind, project: &str) -> Result<Option<Version>> {
        let loaders = site_loaders(place, kind);
        let mut query = vec![("game_versions", serde_json::to_string(&[&place.game_version])?)];
        if !loaders.is_empty() {
            query.push(("loaders", serde_json::to_string(&loaders)?));
        }
        let versions: Vec<Version> = match self.get(client, self.url(&format!("/project/{}/version", checked_id(project)?), &query)?).await {
            Err(CoreError::Http(err)) if err.status().is_some_and(|status| status.as_u16() == 404) => return Ok(None),
            other => other?,
        };
        Ok(best(versions, &loaders))
    }

    /// Версия, которую просит другой мод. Некоторые работают только с одной определённой (Iris и Sodium).
    async fn needed(&self, client: &Client, place: &ContentPlace, need: &Dependency) -> Result<Option<Version>> {
        if let Some(id) = need.version_id.as_deref().filter(|_| !need.project_id.as_deref().is_some_and(|id| ALWAYS_NEWEST.contains(&id))) {
            let version: Result<Version> = self.get(client, self.url(&format!("/version/{}", checked_id(id)?), &[])?).await;
            match version {
                Ok(version) if suits(&version, place, ContentKind::Mods) => return Ok(Some(version)),
                Ok(version) => return self.newest(client, place, ContentKind::Mods, &version.project_id).await,
                Err(err) if need.project_id.is_none() => return Err(err),
                Err(err) => tracing::warn!(%err, id, "cannot get the exact version of a dependency"),
            }
        }
        match &need.project_id {
            Some(project) => self.newest(client, place, ContentKind::Mods, project).await,
            None => Ok(None),
        }
    }

    /// Скачивает проект и всё, без чего он не работает. Уже поставленное не трогает.
    #[allow(clippy::too_many_arguments)]
    pub async fn install(
        &self,
        downloader: &Downloader,
        place: &ContentPlace,
        kind: ContentKind,
        project: &str,
        to_trash: ToTrash<'_>,
        progress: &ProgressCallback,
        cancel: &CancellationToken,
    ) -> Result<InstalledContent> {
        place.need_loader(kind)?;
        let _guard = or_cancelled(cancel, self.lock.lock()).await?;
        let client = downloader.client();
        // Пока очередь дошла до этого мода, он мог приехать вместе с другим. Второй такой же не дал бы игре запуститься.
        let have = match or_cancelled(cancel, self.installed(client, place, kind)).await? {
            Err(_) if kind != ContentKind::Mods => Vec::new(),
            have => have?,
        };
        if have.iter().any(|id| id == project) {
            return Ok(InstalledContent::default());
        }
        let (versions, missing) = or_cancelled(cancel, self.collect(client, place, kind, project, have)).await??;

        let dir = place.dir(kind);
        let mut tasks = Vec::new();
        for version in &versions {
            tasks.push(task(&dir, version)?);
        }
        for task in &tasks {
            clear_way(task, to_trash).await?;
        }
        // Нужное ставим раньше самого мода: если загрузка оборвётся, не останется мода, с которым игра падает.
        let (chosen, needed) = tasks.split_at(1);
        let paths: Vec<PathBuf> = tasks.iter().map(|task| task.dest.clone()).collect();
        let sum = |tasks: &[DownloadTask]| (tasks.len(), tasks.iter().filter_map(|task| task.size).sum::<u64>());
        downloader.download_all(needed.to_vec(), &part_of(progress, (0, 0), sum(&tasks)), cancel).await?;
        downloader.download_all(chosen.to_vec(), &part_of(progress, sum(needed), sum(&tasks)), cancel).await?;

        if kind != ContentKind::Mods {
            return Ok(InstalledContent { names: names(place, kind, &paths), missing, ..Default::default() });
        }
        let chosen = paths[0].clone();
        self.replace_unsuitable(downloader, place, &chosen, &versions[0].dependencies, to_trash, cancel).await?;
        let (files, not_found) = self.complete(downloader, place, paths, to_trash, cancel).await?;
        let missing = if needs::knows_needs(place, &chosen) { not_found } else { missing };
        let names = names(place, kind, &files);
        let conflicts = turn_off_broken(place, files)?;
        Ok(InstalledContent { names, missing, conflicts, disabled: !chosen.exists() })
    }

    /// Новому моду бывает нужна другая версия уже стоящего (Reese's Sodium Options просит точно одну версию Sodium).
    /// Меняем её, только если она устроит и все остальные моды; прежний файл уходит в корзину.
    async fn replace_unsuitable(
        &self,
        downloader: &Downloader,
        place: &ContentPlace,
        chosen: &Path,
        needs: &[Dependency],
        to_trash: ToTrash<'_>,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let client = downloader.client();
        for old in needs::Enabled::read(place, &super::files(place, ContentKind::Mods)?).against(chosen) {
            let known = self.url(&format!("/version_file/{}", sha1_of_file(&old).await?), &[("algorithm", "sha1".to_string())])?;
            let Ok(version) = or_cancelled(cancel, self.get::<Version>(client, known)).await? else { continue };
            let need = needs.iter().find(|need| need.dependency_type == "required" && need.project_id.as_ref() == Some(&version.project_id));
            let Some(need) = need else { continue };
            let Some(version) = or_cancelled(cancel, self.needed(client, place, need)).await?? else { continue };
            let task = task(&place.dir(ContentKind::Mods), &version)?;
            if task.dest.exists() {
                continue;
            }
            downloader.download_all(vec![task.clone()], &noop_progress(), cancel).await?;
            // Смотрим на папку так, как будто прежнего файла уже нет.
            let mut files = super::files(place, ContentKind::Mods)?;
            files.retain(|path| *path != old);
            let (ids, enabled) = (needs::provided(place, &files), needs::Enabled::read(place, &files));
            let lost = needs::missing_after(place, &files, &old, &ids);
            let suits = !lost && enabled.against(&task.dest).is_empty() && enabled.against(chosen).is_empty();
            if suits {
                to_trash(&old).at(&old)?;
            } else {
                std::fs::remove_file(&task.dest).at(&task.dest)?; // только что скачан, жалеть нечего
            }
        }
        Ok(())
    }

    /// Докачивает то, чего не хватает уже лежащему моду.
    pub async fn install_needed(
        &self,
        downloader: &Downloader,
        place: &ContentPlace,
        file: &str,
        to_trash: ToTrash<'_>,
        cancel: &CancellationToken,
    ) -> Result<InstalledContent> {
        let path = super::existing_file(place, ContentKind::Mods, file)?;
        let _guard = or_cancelled(cancel, self.lock.lock()).await?;
        // Сайт может знать этот файл и назвать нужное точнее, чем поиск по id.
        let client = downloader.client();
        let known = self.url(&format!("/version_file/{}", sha1_of_file(&path).await?), &[("algorithm", "sha1".to_string())])?;
        let mut files = vec![path];
        if let Ok(version) = or_cancelled(cancel, self.get::<Version>(client, known)).await? {
            let have = or_cancelled(cancel, self.installed(client, place, ContentKind::Mods)).await??;
            let (versions, _) = or_cancelled(cancel, self.with_dependencies(client, place, version, have)).await??;
            let dir = place.dir(ContentKind::Mods);
            let tasks = versions[1..].iter().map(|version| task(&dir, version)).collect::<Result<Vec<_>>>()?;
            for task in &tasks {
                clear_way(task, to_trash).await?;
            }
            files.extend(tasks.iter().map(|task| task.dest.clone()));
            downloader.download_all(tasks, &noop_progress(), cancel).await?;
        }
        let (files, missing) = self.complete(downloader, place, files, to_trash, cancel).await?;
        Ok(InstalledContent { names: names(place, ContentKind::Mods, &files), missing, ..Default::default() })
    }

    /// Ищет моды, которых просят сами файлы. Возвращает все файлы вместе с добавленными и id того, что не нашлось.
    async fn complete(
        &self,
        downloader: &Downloader,
        place: &ContentPlace,
        mut files: Vec<PathBuf>,
        to_trash: ToTrash<'_>,
        cancel: &CancellationToken,
    ) -> Result<(Vec<PathBuf>, Vec<String>)> {
        let mut not_found: Vec<String> = Vec::new();
        loop {
            let present = super::files(place, ContentKind::Mods)?;
            let ids = needs::provided(place, &present);
            let mut wanted: Vec<String> = files.iter().flat_map(|file| needs::missing(place, file, &ids)).collect();
            wanted.sort();
            wanted.dedup();
            wanted.retain(|id| !not_found.contains(id));
            // Каждый круг ставит один мод или вычёркивает один id, поэтому цикл конечен.
            let Some(id) = wanted.into_iter().next() else { return Ok((files, not_found)) };
            let off = present.iter().find(|path| file_name(path).ends_with(DISABLED) && needs::provides(place, path, &id));
            if let Some(path) = off {
                let name = file_name(path);
                set_enabled(place, &name, true)?;
                files.push(place.dir(ContentKind::Mods).join(name.trim_end_matches(DISABLED)));
                continue;
            }
            match self.fetch_by_id(downloader, place, &id, to_trash, cancel).await? {
                Some(path) => files.push(path),
                None => not_found.push(id),
            }
        }
    }

    async fn fetch_by_id(
        &self,
        downloader: &Downloader,
        place: &ContentPlace,
        id: &str,
        to_trash: ToTrash<'_>,
        cancel: &CancellationToken,
    ) -> Result<Option<PathBuf>> {
        for name in needs::site_names(id).iter().filter(|name| checked_id(name).is_ok()) {
            let found = or_cancelled(cancel, self.newest(downloader.client(), place, ContentKind::Mods, name)).await??;
            let Some(version) = found else { continue };
            let task = task(&place.dir(ContentKind::Mods), &version)?;
            if task.dest.exists() && Some(sha1_of_file(&task.dest).await?) == task.sha1 {
                continue; // уже стоит, но этого мода в нём нет
            }
            clear_way(&task, to_trash).await?;
            downloader.download_all(vec![task.clone()], &noop_progress(), cancel).await?;
            // Имя страницы могло совпасть случайно.
            if needs::provides(place, &task.dest, id) {
                return Ok(Some(task.dest));
            }
            std::fs::remove_file(&task.dest).at(&task.dest)?;
        }
        Ok(None)
    }

    async fn collect(&self, client: &Client, place: &ContentPlace, kind: ContentKind, project: &str, have: Vec<String>) -> Result<(Vec<Version>, Vec<String>)> {
        let first = self.newest(client, place, kind, project).await?.ok_or_else(|| CoreError::NothingSuitable(project.to_string()))?;
        if kind != ContentKind::Mods {
            return Ok((vec![first], Vec::new()));
        }
        self.with_dependencies(client, place, first, have).await
    }

    /// Версия и всё, что для неё указано на сайте, кроме уже поставленного (`have`). Второе — названия того, чего там нет.
    async fn with_dependencies(&self, client: &Client, place: &ContentPlace, first: Version, have: Vec<String>) -> Result<(Vec<Version>, Vec<String>)> {
        let mut have: HashSet<String> = have.into_iter().collect();
        have.insert(first.project_id.clone());
        let mut queue: VecDeque<Dependency> = first.dependencies.iter().cloned().collect();
        let (mut versions, mut missing) = (vec![first], Vec::new());
        while let Some(need) = queue.pop_front() {
            let known = need.project_id.as_ref().is_some_and(|id| have.contains(id));
            if need.dependency_type != "required" || known {
                continue;
            }
            match self.needed(client, place, &need).await? {
                Some(version) => {
                    if have.insert(version.project_id.clone()) {
                        queue.extend(version.dependencies.iter().cloned());
                        versions.push(version);
                    }
                }
                None => {
                    if let Some(id) = need.project_id {
                        missing.push(self.title(client, &id).await);
                        have.insert(id);
                    }
                }
            }
        }
        Ok((versions, missing))
    }

    async fn title(&self, client: &Client, project: &str) -> String {
        let about = async { self.get::<Value>(client, self.url(&format!("/project/{}", checked_id(project)?), &[])?).await };
        about.await.ok().and_then(|about| about["title"].as_str().map(str::to_string)).unwrap_or_else(|| project.to_string())
    }
}

/// Ход одной загрузки как часть общей: файлов и байтов до неё и всего.
fn part_of(progress: &ProgressCallback, before: (usize, u64), all: (usize, u64)) -> ProgressCallback {
    let progress = progress.clone();
    std::sync::Arc::new(move |event| {
        progress(match event {
            ProgressEvent::Download { done_files, done_bytes, .. } => ProgressEvent::Download {
                done_files: done_files + before.0,
                total_files: all.0,
                done_bytes: done_bytes + before.1,
                total_bytes: all.1,
            },
            other => other,
        });
    })
}

fn task(dir: &Path, version: &Version) -> Result<DownloadTask> {
    let file = version.files.iter().find(|file| file.primary).or(version.files.first());
    let file = file.ok_or_else(|| CoreError::NothingSuitable(version.project_id.clone()))?;
    Ok(DownloadTask {
        url: file.url.clone(),
        dest: dir.join(checked_file_name(file.filename.clone())?),
        sha1: Some(file.hashes.sha1.clone()),
        size: Some(file.size),
    })
}

/// Чужой файл с таким же именем загрузка затёрла бы.
async fn clear_way(task: &DownloadTask, to_trash: ToTrash<'_>) -> Result<()> {
    if task.dest.exists() && Some(sha1_of_file(&task.dest).await?) != task.sha1 {
        to_trash(&task.dest).at(&task.dest)?;
    }
    Ok(())
}

fn names(place: &ContentPlace, kind: ContentKind, files: &[PathBuf]) -> Vec<String> {
    files.iter().map(|path| super::item(place, kind, path).name).collect()
}

/// Выключает из только что поставленного то, с чем игра не запустится, и тех, кому оно нужно. Прежние моды не трогает:
/// с ними игра работала. Возвращает названия тех, с кем новое не ужилось.
fn turn_off_broken(place: &ContentPlace, mut files: Vec<PathBuf>) -> Result<Vec<String>> {
    let mut conflicts: Vec<String> = Vec::new();
    loop {
        let present = super::files(place, ContentKind::Mods)?;
        let (ids, enabled) = (needs::provided(place, &present), needs::Enabled::read(place, &present));
        let broken = files.iter().enumerate().find_map(|(at, file)| {
            let against = enabled.against(file);
            (!against.is_empty() || !needs::missing(place, file, &ids).is_empty()).then_some((at, against))
        });
        let Some((at, against)) = broken else { return Ok(conflicts) };
        for name in super::titles(place, &against) {
            if !conflicts.contains(&name) {
                conflicts.push(name);
            }
        }
        set_enabled(place, &file_name(&files.remove(at)), false)?;
    }
}

impl Hits {
    /// На первой странице точное название — первым, остальное в порядке сайта.
    pub fn exact_first(&mut self, query: &str, offset: u32) {
        if offset == 0 {
            self.hits.sort_by_key(|hit| !hit.is_named(query));
        }
    }
}

impl Version {
    pub fn made_for(&self, loader: LoaderKind) -> bool {
        self.loaders.iter().any(|name| name == site_name(loader))
    }
}

impl Hit {
    /// Название или адрес страницы совпали с запросом целиком.
    fn is_named(&self, query: &str) -> bool {
        let query = plain(query);
        !query.is_empty() && (plain(&self.title) == query || plain(&self.slug) == query)
    }

    fn is_about(&self, query: &str) -> bool {
        let query = plain(query);
        !query.is_empty() && (plain(&self.title).contains(&query) || plain(&self.slug) == query)
    }
}

/// «Xaero's Minimap» и «xaeros minimap» — одно и то же.
fn plain(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

impl From<Hit> for FoundProject {
    fn from(hit: Hit) -> Self {
        Self {
            id: hit.project_id,
            title: hit.title,
            description: hit.description,
            author: hit.author,
            icon: hit.icon_url.filter(|url| url.starts_with("https://")),
            downloads: hit.downloads,
            elsewhere: None,
        }
    }
}

/// `1.20.1` → `[1, 20, 1]`. Снапшоты и пробные версии меньше любого релиза.
fn release_number(version: &str) -> Vec<u32> {
    version.split('.').map(|part| part.parse().ok()).collect::<Option<_>>().unwrap_or_default()
}

fn suits(version: &Version, place: &ContentPlace, kind: ContentKind) -> bool {
    let loaders = site_loaders(place, kind);
    version.game_versions.contains(&place.game_version)
        && (loaders.is_empty() || loaders.iter().any(|loader| version.loaders.iter().any(|l| l == loader)))
}

/// `loaders` — от самого подходящего: на Quilt файл для Quilt лучше файла для Fabric.
fn best(versions: Vec<Version>, loaders: &[&str]) -> Option<Version> {
    versions.into_iter().filter(|version| !version.files.is_empty()).max_by_key(|version| {
        let place = loaders.iter().position(|loader| version.loaders.iter().any(|l| l == loader)).unwrap_or(loaders.len());
        let stable = match version.version_type.as_str() {
            "release" => 2,
            "beta" => 1,
            _ => 0,
        };
        (stable, std::cmp::Reverse(place), version.date_published.clone())
    })
}
