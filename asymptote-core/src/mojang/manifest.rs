//! Список всех версий (`version_manifest_v2.json`).

use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::download::{fetch_bytes_with_retry, SERVICE_RETRIES};
use crate::error::Result;

pub const VERSION_MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionManifest {
    pub latest: LatestVersions,
    pub versions: Vec<VersionEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LatestVersions {
    pub release: String,
    pub snapshot: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: VersionKind,
    pub url: String,
    /// В `v2` манифесте sha1 есть у каждой версии — по нему проверяем `<version>.json`.
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub release_time: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionKind {
    Release,
    Snapshot,
    OldBeta,
    OldAlpha,
    #[serde(other)]
    Other,
}

impl VersionManifest {
    pub fn find(&self, id: &str) -> Option<&VersionEntry> {
        self.versions.iter().find(|v| v.id == id)
    }

    pub fn latest_release(&self) -> Option<&VersionEntry> {
        self.find(&self.latest.release)
    }
}

pub async fn fetch_version_manifest(client: &Client) -> Result<VersionManifest> {
    fetch_version_manifest_from(client, VERSION_MANIFEST_URL).await
}

/// То же с произвольным адресом (зеркало или тестовый сервер).
pub async fn fetch_version_manifest_from(client: &Client, url: &str) -> Result<VersionManifest> {
    let bytes = fetch_bytes_with_retry(client, url, SERVICE_RETRIES).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest_and_unknown_kinds() {
        let json = r#"{
            "latest": {"release": "1.21.4", "snapshot": "25w01a"},
            "versions": [
                {"id": "1.21.4", "type": "release", "url": "https://x/1.json", "sha1": "ab", "releaseTime": "2024-12-03T10:12:57+00:00", "complianceLevel": 1},
                {"id": "b1.7.3", "type": "old_beta", "url": "https://x/2.json"},
                {"id": "weird", "type": "something_new", "url": "https://x/3.json"}
            ]
        }"#;
        let m: VersionManifest = serde_json::from_str(json).unwrap();
        assert_eq!(m.latest_release().unwrap().id, "1.21.4");
        assert_eq!(m.find("b1.7.3").unwrap().kind, VersionKind::OldBeta);
        assert_eq!(m.find("weird").unwrap().kind, VersionKind::Other);
        assert!(m.find("nope").is_none());
    }
}
