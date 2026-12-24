//! Общие помощники для интеграционных тестов: локальный HTTP-сервер и поддельный Mojang.
#![allow(dead_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use asymptote_core::runtime::platform_key;
use asymptote_core::{Core, LauncherPaths, Platform};
use sha1::{Digest, Sha1};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub struct TestServer {
    pub port: u16,
    pub hits: Arc<AtomicUsize>,
}

impl TestServer {
    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    pub fn hit_count(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

/// Порт занят заранее, чтобы манифесты могли ссылаться на адрес сервера, который ещё не запущен.
pub struct PendingServer {
    listener: TcpListener,
    pub port: u16,
}

pub async fn reserve_server() -> PendingServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    PendingServer { listener, port }
}

impl PendingServer {
    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// Отдаёт тела по путям из `routes`, на остальное отвечает 404. Считает запросы.
    pub fn serve(self, routes: HashMap<String, Vec<u8>>) -> TestServer {
        self.serve_flaky(routes, 0)
    }

    /// Как `serve`, но первые `fail_first` запросов получают ответ 503 (имитация сбоя сервера).
    pub fn serve_flaky(self, routes: HashMap<String, Vec<u8>>, fail_first: usize) -> TestServer {
        let PendingServer { listener, port } = self;
        let hits = Arc::new(AtomicUsize::new(0));
        let routes = Arc::new(routes);
        let hits_for_task = Arc::clone(&hits);

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                let routes = Arc::clone(&routes);
                let hits = Arc::clone(&hits_for_task);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let hit_index = hits.fetch_add(1, Ordering::SeqCst);

                    let response = if hit_index < fail_first {
                        b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
                    } else {
                        // Маршрут без параметров отвечает на запрос с любыми.
                        match routes.get(&path).or_else(|| routes.get(path.split('?').next().unwrap_or_default())) {
                        Some(body) => {
                            let mut out = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            )
                            .into_bytes();
                            out.extend_from_slice(body);
                            out
                        }
                        None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                        }
                    };
                    let _ = socket.write_all(&response).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        TestServer { port, hits }
    }
}

pub async fn start_server(routes: HashMap<String, Vec<u8>>) -> TestServer {
    reserve_server().await.serve(routes)
}

pub async fn start_flaky_server(routes: HashMap<String, Vec<u8>>, fail_first: usize) -> TestServer {
    reserve_server().await.serve_flaky(routes, fail_first)
}

pub fn sha1_hex(data: &[u8]) -> String {
    hex::encode(Sha1::digest(data))
}

pub fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

// =====================================================================================
// Поддельный Mojang
// =====================================================================================

pub const SOUND_ONE: &[u8] = b"SOUND-ONE";
pub const SOUND_TWO: &[u8] = b"SOUND-TWO";
pub const CLIENT_JAR: &[u8] = b"CLIENT-JAR";
pub const LIB_JAR: &[u8] = b"LIB-JAR";

/// «Java»: падает, если главный класс содержит Crash; иначе печатает строку и спит.
pub const FAKE_JAVA: &str = "#!/bin/sh\ncase \"$*\" in\n  *Crash*) echo 'Setting user: x'; echo 'fatal: boom' >&2; exit 3;;\nesac\necho 'Setting user: tester'\nexec sleep 30\n";

pub struct FakeMojang {
    pub server: TestServer,
}

impl FakeMojang {
    /// Версии: `modern-ok`, `legacy-ok`, `legacy-crash`, `legacy-virtual`, `pre16-resources`, `future-java`, `old-wrapper`.
    pub async fn start() -> Self {
        let pending = reserve_server().await;
        let routes = build_routes(&|path: &str| pending.url(path));
        Self { server: pending.serve(routes) }
    }

    pub fn core(&self, root: &Path) -> Core {
        Core::new(LauncherPaths::new(root))
            .unwrap()
            .with_manifest_url(self.server.url("/version_manifest_v2.json"))
            .with_runtime_index_url(self.server.url("/rt/all.json"))
            .with_resources_url(self.server.url("/res"))
    }
}

fn asset_hash(data: &[u8]) -> String {
    sha1_hex(data)
}

fn build_routes(url: &dyn Fn(&str) -> String) -> HashMap<String, Vec<u8>> {
    let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
    let mut put = |path: &str, body: Vec<u8>| {
        routes.insert(path.to_string(), body.clone());
        body
    };

    put("/files/client.jar", CLIENT_JAR.to_vec());
    put("/files/lib.jar", LIB_JAR.to_vec());

    // объекты ассетов
    let (one, two) = (asset_hash(SOUND_ONE), asset_hash(SOUND_TWO));
    put(&format!("/res/{}/{one}", &one[..2]), SOUND_ONE.to_vec());
    put(&format!("/res/{}/{two}", &two[..2]), SOUND_TWO.to_vec());
    let objects = serde_json::json!({
        "sound/one.ogg": { "hash": one, "size": SOUND_ONE.len() },
        "music/two.ogg": { "hash": two, "size": SOUND_TWO.len() }
    });

    // индексы ассетов трёх раскладок
    let index_objects = put("/idx/objects.json", serde_json::json!({ "objects": {} }).to_string().into_bytes());
    let index_legacy =
        put("/idx/legacy.json", serde_json::json!({ "objects": objects, "virtual": true }).to_string().into_bytes());
    let index_pre16 = put(
        "/idx/pre-1.6.json",
        serde_json::json!({ "objects": { "sound/one.ogg": objects["sound/one.ogg"] }, "map_to_resources": true })
            .to_string()
            .into_bytes(),
    );
    let index_info = |id: &str, body: &[u8], file: &str| {
        serde_json::json!({ "id": id, "sha1": sha1_hex(body), "size": body.len(), "url": url(&format!("/idx/{file}")) })
    };

    let library = serde_json::json!({
        "name": "a.b:lib:1.0",
        "downloads": { "artifact": {
            "path": "a/b/lib/1.0/lib-1.0.jar", "sha1": sha1_hex(LIB_JAR), "size": LIB_JAR.len(), "url": url("/files/lib.jar") } }
    });
    let client = serde_json::json!({ "sha1": sha1_hex(CLIENT_JAR), "size": CLIENT_JAR.len(), "url": url("/files/client.jar") });

    let legacy_args = "--username ${auth_player_name} --gameDir ${game_directory}";
    let old_args = "${auth_player_name} ${auth_session} --assetsDir ${game_assets}";
    let versions: Vec<(&str, serde_json::Value)> = vec![
        ("modern-ok", serde_json::json!({
            "id": "modern-ok", "type": "release", "mainClass": "net.test.Main",
            "arguments": { "game": ["--username", "${auth_player_name}", "--assetsDir", "${assets_root}"], "jvm": ["-cp", "${classpath}"] },
            "javaVersion": { "component": "test-runtime", "majorVersion": 21 },
            "assetIndex": index_info("objects", &index_objects, "objects.json"),
            "downloads": { "client": client }, "libraries": [library]
        })),
        // Такой Java нет ни на одном компьютере: системная не подойдёт, нужен только рантайм Mojang.
        ("future-java", serde_json::json!({
            "id": "future-java", "type": "release", "mainClass": "net.test.Main", "minecraftArguments": legacy_args,
            "javaVersion": { "component": "test-runtime", "majorVersion": 999 },
            "assetIndex": index_info("objects", &index_objects, "objects.json"),
            "downloads": { "client": client }, "libraries": [library]
        })),
        ("legacy-ok", serde_json::json!({
            "id": "legacy-ok", "type": "release", "mainClass": "net.test.Main", "minecraftArguments": legacy_args,
            "assetIndex": index_info("objects", &index_objects, "objects.json"),
            "downloads": { "client": client }, "libraries": [library]
        })),
        ("legacy-crash", serde_json::json!({
            "id": "legacy-crash", "type": "release", "mainClass": "net.test.Crash", "minecraftArguments": legacy_args,
            "assetIndex": index_info("objects", &index_objects, "objects.json"),
            "downloads": { "client": client }, "libraries": [library]
        })),
        // Как 1.5.2: `--gameDir` есть, но миры всё равно пишутся в `%APPDATA%\.minecraft`.
        ("old-wrapper", serde_json::json!({
            "id": "old-wrapper", "type": "release", "mainClass": "net.minecraft.launchwrapper.Launch", "minecraftArguments": legacy_args,
            "assetIndex": index_info("objects", &index_objects, "objects.json"),
            "downloads": { "client": client }, "libraries": [library]
        })),
        ("legacy-virtual", serde_json::json!({
            "id": "legacy-virtual", "type": "release", "mainClass": "net.test.Main", "minecraftArguments": old_args,
            "assetIndex": index_info("legacy", &index_legacy, "legacy.json"),
            "downloads": { "client": client }, "libraries": [library]
        })),
        ("pre16-resources", serde_json::json!({
            "id": "pre16-resources", "type": "release", "mainClass": "net.test.Main", "minecraftArguments": old_args,
            "assetIndex": index_info("pre-1.6", &index_pre16, "pre-1.6.json"),
            "downloads": { "client": client }, "libraries": [library]
        })),
    ];

    let mut entries = Vec::new();
    for (id, json) in &versions {
        let body = put(&format!("/versions/{id}.json"), json.to_string().into_bytes());
        entries.push(serde_json::json!({
            "id": id, "type": "release", "url": url(&format!("/versions/{id}.json")),
            "sha1": sha1_hex(&body), "releaseTime": "2020-01-01T00:00:00+00:00"
        }));
    }
    put(
        "/version_manifest_v2.json",
        serde_json::json!({ "latest": { "release": "modern-ok", "snapshot": "modern-ok" }, "versions": entries })
            .to_string()
            .into_bytes(),
    );

    // рантаймы Java: компоненты jre-legacy (для версий без javaVersion) и test-runtime
    let java = put("/rt/java", FAKE_JAVA.as_bytes().to_vec());
    let java_name = if cfg!(windows) { "bin/java.exe" } else { "bin/java" };
    let component_manifest = put(
        "/rt/component.json",
        serde_json::json!({ "files": {
            "bin": { "type": "directory" },
            java_name: { "type": "file", "executable": true,
                "downloads": { "raw": { "sha1": sha1_hex(&java), "size": java.len(), "url": url("/rt/java") } } }
        }})
        .to_string()
        .into_bytes(),
    );
    let entry = serde_json::json!([{
        "availability": { "group": 1, "progress": 100 },
        "manifest": { "sha1": sha1_hex(&component_manifest), "size": component_manifest.len(), "url": url("/rt/component.json") },
        "version": { "name": "fake" }
    }]);
    let key = platform_key(&Platform::current()).expect("supported test platform");
    put(
        "/rt/all.json",
        serde_json::json!({ key: { "jre-legacy": entry, "test-runtime": entry } }).to_string().into_bytes(),
    );

    routes
}
