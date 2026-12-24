//! Какие загрузчики модов есть для версии игры.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};

use super::{LoaderEndpoints, LoaderKind};
use crate::download::fetch_bytes_with_retry;
use crate::error::{CoreError, Result};

/// Ждать дольше незачем: один зависший сайт не должен прятать остальные загрузчики.
const TIMEOUT: Duration = Duration::from_secs(12);
/// Списки Forge и NeoForge одни на все версии игры, поэтому недавний ответ берём из памяти.
const FRESH: Duration = Duration::from_secs(600);
/// Начало номеров NeoForge для 1.20.1: дальше игру в номере стали записывать иначе.
const NEOFORGE_FIRST: &str = "1.20.1-";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoaderChoice {
    pub kind: LoaderKind,
    /// От новых к старым. Пусто, если сайт не ответил; загрузчики без единой версии в список не попадают.
    pub versions: Vec<String>,
    /// Какую версию предложить.
    pub recommended: Option<String>,
}

#[derive(Default)]
pub(crate) struct Catalog {
    cache: Mutex<HashMap<String, (Instant, LoaderList)>>,
}

type LoaderList = std::sync::Arc<Vec<u8>>;

/// Собирает адрес, экранируя части пути: в именах старых версий бывают пробелы (`1.14 Pre-Release 1`).
pub(crate) fn url(base: &str, parts: &[&str]) -> Result<String> {
    let mut url = Url::parse(base).map_err(|err| CoreError::InvalidManifest(format!("bad address {base}: {err}")))?;
    url.path_segments_mut()
        .map_err(|()| CoreError::InvalidManifest(format!("bad address {base}")))?
        .pop_if_empty()
        .extend(parts);
    Ok(url.into())
}

impl Catalog {
    pub async fn choices(&self, client: &Client, endpoints: &LoaderEndpoints, game_version: &str) -> Vec<LoaderChoice> {
        let jobs = LoaderKind::ALL.map(|kind| async move {
            let found = tokio::time::timeout(TIMEOUT, self.versions(client, endpoints, kind, game_version)).await;
            match found {
                Ok(Ok(list)) => list.map(|(versions, recommended)| LoaderChoice { kind, versions, recommended: Some(recommended) }),
                Ok(Err(err)) => {
                    tracing::warn!(?kind, %err, "cannot get the loader list");
                    Some(LoaderChoice { kind, versions: Vec::new(), recommended: None })
                }
                Err(_) => Some(LoaderChoice { kind, versions: Vec::new(), recommended: None }),
            }
        });
        futures::future::join_all(jobs).await.into_iter().flatten().collect()
    }

    /// `None` — для этой версии игры такого загрузчика нет.
    async fn versions(
        &self,
        client: &Client,
        endpoints: &LoaderEndpoints,
        kind: LoaderKind,
        game_version: &str,
    ) -> Result<Option<(Vec<String>, String)>> {
        let versions = match kind {
            LoaderKind::Fabric | LoaderKind::Quilt => {
                let base = if kind == LoaderKind::Fabric { &endpoints.fabric } else { &endpoints.quilt };
                match self.get(client, &url(base, &["versions", "loader", game_version])?).await {
                    Ok(bytes) => meta_versions(&bytes)?,
                    // Так оба сайта отвечают про версии, которых не знают.
                    Err(CoreError::Http(err)) if err.status().is_some_and(|s| matches!(s.as_u16(), 400 | 404)) => Vec::new(),
                    Err(err) => return Err(err),
                }
            }
            LoaderKind::Forge => {
                let list = self.get(client, &format!("{}/net/minecraftforge/forge/maven-metadata.xml", endpoints.forge)).await?;
                forge_versions(&String::from_utf8_lossy(&list), game_version)
            }
            LoaderKind::NeoForge => {
                // Для 1.20.1 NeoForge выходил под именем Forge.
                let name = if game_version == "1.20.1" { "forge" } else { "neoforge" };
                let list = self.get(client, &format!("{}/net/neoforged/{name}", endpoints.neoforge_versions)).await?;
                neoforge_versions(&list, game_version)?
            }
        };
        let Some(newest) = versions.first() else { return Ok(None) };

        let advised = if kind == LoaderKind::Forge {
            let promotions = self.get(client, &endpoints.forge_promotions).await.unwrap_or_default();
            advised_forge(&promotions, game_version).and_then(|v| versions.iter().find(|full| numbers(full) == numbers(&v)))
        } else {
            versions.iter().find(|v| is_stable(v))
        };
        let advised = advised.unwrap_or(newest).clone();
        Ok(Some((versions, advised)))
    }

    /// Номер в том виде, в каком он записан в Maven: в готовых сборках у Forge и NeoForge нет версии игры.
    pub async fn full_version(&self, client: &Client, endpoints: &LoaderEndpoints, kind: LoaderKind, game_version: &str, version: &str) -> String {
        let same = |full: &&String| {
            let short = full.strip_suffix(&format!("-{game_version}")).or(full.strip_prefix(&format!("{game_version}-")));
            full.as_str() == version || short == Some(version)
        };
        let list = match kind {
            LoaderKind::Forge | LoaderKind::NeoForge => self.versions(client, endpoints, kind, game_version).await.ok().flatten(),
            _ => None,
        };
        list.and_then(|(versions, _)| versions.iter().find(same).cloned()).unwrap_or_else(|| version.to_string())
    }

    async fn get(&self, client: &Client, url: &str) -> Result<LoaderList> {
        if let Some((at, body)) = self.lock().get(url) {
            if at.elapsed() < FRESH {
                return Ok(body.clone());
            }
        }
        let body = LoaderList::new(fetch_bytes_with_retry(client, url, 2).await?);
        self.lock().insert(url.to_string(), (Instant::now(), body.clone()));
        Ok(body)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, (Instant, LoaderList)>> {
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Пробные выпуски: `0.27.0-beta.1`, `21.8.0-beta`. Хвост старого Forge (`10.13.4.1614-1.7.10`) к ним не относится.
fn is_stable(version: &str) -> bool {
    !["alpha", "beta", "rc", "pre"].iter().any(|word| version.contains(word))
}

/// Числа до первого дефиса: `10.13.4.1614-1.7.10` → `[10, 13, 4, 1614]`.
fn numbers(version: &str) -> Vec<u32> {
    let main = version.split(['-', '+']).next().unwrap_or_default();
    main.split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

/// Порядок версий: номер, затем готовая новее пробной, затем номер самой пробной (`beta.9` старше `beta.10`).
/// Ответам сайтов верить нельзя: Quilt отдаёт список вперемешку.
fn order(version: &str) -> (Vec<u32>, bool, Vec<u32>) {
    let version = version.strip_prefix(NEOFORGE_FIRST).unwrap_or(version);
    let tail = version.split_once(['-', '+']).map_or("", |(_, tail)| tail);
    let tail = tail.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    (numbers(version), is_stable(version), tail)
}

/// Ответ Fabric и Quilt.
fn meta_versions(json: &[u8]) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Entry {
        loader: Version,
    }
    #[derive(Deserialize)]
    struct Version {
        version: String,
    }
    let entries: Vec<Entry> = serde_json::from_slice(json)?;
    let mut found: Vec<String> = entries.into_iter().map(|e| e.loader.version).collect();
    found.sort_by_cached_key(|v| Reverse(order(v)));
    Ok(found)
}

/// Версии Forge в Maven записаны как `<игра>-<forge>`. До 1.6 у Forge не было установщика, который
/// можно разобрать, а для 1.7.2 он падает на Java 8 (`ConcurrentModificationException`), Java 7 же Mojang не выпускает.
fn forge_versions(xml: &str, game_version: &str) -> Vec<String> {
    let game = numbers(game_version);
    if game.first() == Some(&1) && game.get(1).is_none_or(|minor| *minor < 6) || game_version == "1.7.2" {
        return Vec::new();
    }
    let prefix = format!("{game_version}-");
    let mut found: Vec<String> = xml
        .split("<version>")
        .skip(1)
        .filter_map(|rest| rest.split("</version>").next()?.trim().strip_prefix(&prefix))
        .map(str::to_string)
        .collect();
    found.sort_by_cached_key(|v| Reverse(order(v)));
    found
}

fn advised_forge(json: &[u8], game_version: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Promotions {
        promos: HashMap<String, String>,
    }
    let mut promos = serde_json::from_slice::<Promotions>(json).ok()?.promos;
    promos.remove(&format!("{game_version}-recommended")).or_else(|| promos.remove(&format!("{game_version}-latest")))
}

fn neoforge_versions(json: &[u8], game_version: &str) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct List {
        versions: Vec<String>,
    }
    let list: List = serde_json::from_slice(json)?;
    let mut found: Vec<String> =
        list.versions.into_iter().filter(|v| neoforge_game_version(v).as_deref() == Some(game_version)).collect();
    found.sort_by_cached_key(|v| Reverse(order(v)));
    Ok(found)
}

/// Версия игры спрятана в номере NeoForge: `21.1.77` — это 1.21.1, `26.4.1.5-beta` — 26.4.1,
/// `26.1.0.0-alpha.1+snapshot-1` — 26.1-snapshot-1, а самый первый выпуск назывался `1.20.1-47.1.106`.
fn neoforge_game_version(version: &str) -> Option<String> {
    if version.starts_with(NEOFORGE_FIRST) {
        return Some("1.20.1".to_string());
    }
    let (main, tail) = version.split_once('+').map_or((version, None), |(main, tail)| (main, Some(tail)));
    let parts: Vec<&str> = main.split('-').next()?.split('.').collect();
    let major: u32 = parts.first()?.parse().ok()?;
    let mut game = match (major, parts.as_slice()) {
        (20..=25, [major, minor, _]) => format!("1.{major}.{minor}"),
        (26.., [major, minor, patch, _]) => format!("{major}.{minor}.{patch}"),
        _ => return None,
    };
    if let Some(short) = game.strip_suffix(".0") {
        game = short.to_string();
    }
    Some(tail.map_or(game.clone(), |tail| format!("{game}-{tail}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neoforge_numbers_name_the_game_version() {
        for (version, game) in [
            ("21.1.77", Some("1.21.1")),
            ("21.0.167", Some("1.21")),
            ("21.10.0-beta", Some("1.21.10")),
            ("26.4.1.5-beta", Some("26.4.1")),
            ("26.1.0.19-beta", Some("26.1")),
            ("26.1.0.0-alpha.1+snapshot-1", Some("26.1-snapshot-1")),
            ("1.20.1-47.1.106", Some("1.20.1")),
            ("0.25w14craftmine.3-beta", None),
            ("47.1.82", None),
        ] {
            assert_eq!(neoforge_game_version(version).as_deref(), game, "{version}");
        }
        let list = br#"{"versions":["21.1.9","21.1.100","21.1.101-beta","21.10.5"]}"#;
        assert_eq!(neoforge_versions(list, "1.21.1").unwrap(), ["21.1.101-beta", "21.1.100", "21.1.9"]);
    }

    #[test]
    fn forge_versions_belong_to_one_game_version_and_go_from_new_to_old() {
        let xml = "<versions><version>1.7.10-10.13.0.1150</version><version>1.7.10-10.13.4.1614-1.7.10</version>
            <version>1.7.10_pre4-10.12.2.1149-prerelease</version><version>1.7.1-1.1</version><version>1.5.2-7.8.1.738</version></versions>";
        assert_eq!(forge_versions(xml, "1.7.10"), ["10.13.4.1614-1.7.10", "10.13.0.1150"]);
        assert!(forge_versions(xml, "1.5.2").is_empty() && forge_versions(xml, "1.7.2").is_empty());
        let promos = br#"{"promos":{"1.7.10-latest":"10.13.4.1614","1.7.10-recommended":"10.13.0.1150","1.9-latest":"3"}}"#;
        assert_eq!(advised_forge(promos, "1.7.10").as_deref(), Some("10.13.0.1150"));
        assert_eq!(advised_forge(promos, "1.9").as_deref(), Some("3"));
    }

    #[test]
    fn shuffled_lists_are_put_in_order() {
        let quilt = br#"[{"loader":{"version":"0.20.0-beta.9"}},{"loader":{"version":"0.29.1"}},{"loader":{"version":"0.20.0-beta.10"}},
            {"loader":{"version":"0.20.0"}},{"loader":{"version":"0.30.0-beta.1"}}]"#;
        assert_eq!(meta_versions(quilt).unwrap(), ["0.30.0-beta.1", "0.29.1", "0.20.0", "0.20.0-beta.10", "0.20.0-beta.9"]);
        let neo = br#"{"versions":["1.20.1-47.1.5","1.20.1-47.1.106","47.1.82","1.20.1-47.1.99"]}"#;
        assert_eq!(neoforge_versions(neo, "1.20.1").unwrap(), ["1.20.1-47.1.106", "1.20.1-47.1.99", "1.20.1-47.1.5"]);
    }

    #[test]
    fn addresses_are_escaped() {
        assert_eq!(url("http://x/v2", &["a", "1.14 Pre-Release 1"]).unwrap(), "http://x/v2/a/1.14%20Pre-Release%201");
        assert_eq!(url("http://x/v2", &["../../b"]).unwrap(), "http://x/v2/..%2F..%2Fb");
    }
}
