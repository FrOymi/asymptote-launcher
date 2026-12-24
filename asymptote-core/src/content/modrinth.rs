//! Поиск и установка с Modrinth (https://docs.modrinth.com). Ключ для этого не нужен.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::{files, fingerprint, ContentKind, ContentPlace, Fingerprint, ToTrash};
use crate::download::{fetch_bytes_with_retry, or_cancelled, sha1_of_file, DownloadTask, Downloader};
use crate::error::{CoreError, IoContext, Result};
use crate::loaders::LoaderKind;
use crate::mojang::resolve::checked_file_name;
use crate::progress::{ProgressCallback, ProgressEvent};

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
}

#[derive(Deserialize)]
struct Hits {
    hits: Vec<Hit>,
    total_hits: u64,
}

#[derive(Deserialize)]
struct Hit {
    project_id: String,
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
struct Version {
    project_id: String,
    #[serde(default)]
    version_type: String,
    #[serde(default)]
    date_published: String,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    files: Vec<VersionFile>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}

#[derive(Debug, Clone, Deserialize)]
struct VersionFile {
    url: String,
    filename: String,
    #[serde(default)]
    primary: bool,
    size: u64,
    hashes: Hashes,
}

#[derive(Debug, Clone, Deserialize)]
struct Hashes {
    sha1: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Dependency {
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

fn checked_id(id: &str) -> Result<&str> {
    let good = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if good { Ok(id) } else { Err(CoreError::InvalidName(id.to_string())) }
}

/// Страница проекта для браузера.
pub fn project_page(kind: ContentKind, id: &str) -> Result<String> {
    Ok(format!("https://modrinth.com/{}/{}", site_type(kind), checked_id(id)?))
}

impl Modrinth {
    fn url(&self, path: &str, query: &[(&str, String)]) -> Result<String> {
        let address = format!("{}{path}", self.api);
        Url::parse_with_params(&address, query).map(Into::into).map_err(|_| CoreError::InvalidManifest(format!("bad address {address}")))
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, client: &Client, url: String) -> Result<T> {
        Ok(serde_json::from_slice(&fetch_bytes_with_retry(client, &url, 3).await?)?)
    }

    pub async fn search(&self, client: &Client, place: &ContentPlace, kind: ContentKind, query: &str, offset: u32) -> Result<SearchPage> {
        place.need_loader(kind)?;
        let mut facets = vec![vec![format!("project_type:{}", site_type(kind))], vec![format!("versions:{}", place.game_version)]];
        let loaders = site_loaders(place, kind);
        if !loaders.is_empty() {
            facets.push(loaders.iter().map(|loader| format!("categories:{loader}")).collect());
        }
        let query = query.trim();
        let url = self.url("/search", &[
            ("query", query.to_string()),
            ("index", if query.is_empty() { "downloads" } else { "relevance" }.to_string()),
            ("offset", offset.to_string()),
            ("limit", PAGE.to_string()),
            ("facets", serde_json::to_string(&facets)?),
        ])?;
        let page: Hits = self.get(client, url).await?;
        let found = page.hits.into_iter().map(|hit| FoundProject {
            id: hit.project_id,
            title: hit.title,
            description: hit.description,
            author: hit.author,
            icon: hit.icon_url.filter(|url| url.starts_with("https://")),
            downloads: hit.downloads,
        });
        Ok(SearchPage { found: found.collect(), total: page.total_hits })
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
                Ok(version) if suits(&version, place) => return Ok(Some(version)),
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
        let (versions, missing) = or_cancelled(cancel, self.collect(client, place, kind, project)).await??;

        let dir = place.dir(kind);
        let mut tasks = Vec::new();
        for version in versions {
            let file = version.files.iter().find(|file| file.primary).or(version.files.first());
            let file = file.ok_or_else(|| CoreError::NothingSuitable(project.to_string()))?;
            tasks.push(DownloadTask {
                url: file.url.clone(),
                dest: dir.join(checked_file_name(file.filename.clone())?),
                sha1: Some(file.hashes.sha1.clone()),
                size: Some(file.size),
            });
        }
        // Чужой файл с таким же именем загрузка затёрла бы.
        for task in &tasks {
            if task.dest.exists() && Some(sha1_of_file(&task.dest).await?) != task.sha1 {
                to_trash(&task.dest).at(&task.dest)?;
            }
        }
        // Нужное ставим раньше самого мода: если загрузка оборвётся, не останется мода, с которым игра падает.
        let (chosen, needed) = tasks.split_at(1);
        let paths: Vec<PathBuf> = tasks.iter().map(|task| task.dest.clone()).collect();
        let sum = |tasks: &[DownloadTask]| (tasks.len(), tasks.iter().filter_map(|task| task.size).sum::<u64>());
        downloader.download_all(needed.to_vec(), &part_of(progress, (0, 0), sum(&tasks)), cancel).await?;
        downloader.download_all(chosen.to_vec(), &part_of(progress, sum(needed), sum(&tasks)), cancel).await?;

        let place = place.clone();
        let names = tokio::task::spawn_blocking(move || paths.iter().map(|path| super::item(&place, kind, path).name).collect());
        Ok(InstalledContent { names: names.await.map_err(|e| CoreError::Io(std::io::Error::other(e)))?, missing })
    }

    async fn collect(&self, client: &Client, place: &ContentPlace, kind: ContentKind, project: &str) -> Result<(Vec<Version>, Vec<String>)> {
        let first = self.newest(client, place, kind, project).await?.ok_or_else(|| CoreError::NothingSuitable(project.to_string()))?;
        if kind != ContentKind::Mods {
            return Ok((vec![first], Vec::new()));
        }
        let mut have: HashSet<String> = self.installed(client, place, kind).await?.into_iter().collect();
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

fn suits(version: &Version, place: &ContentPlace) -> bool {
    version.game_versions.contains(&place.game_version)
        && site_loaders(place, ContentKind::Mods).iter().any(|loader| version.loaders.iter().any(|l| l == loader))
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
