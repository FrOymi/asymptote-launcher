//! Поддельный Mojang (и Microsoft) для работы над интерфейсом без интернета и без скачивания игры.
//!
//! ```text
//! cargo run --example dev_server                       # в одном терминале (из папки asymptote-core)
//! ASYMPTOTE_DEV_SERVER=http://127.0.0.1:4780 npm run tauri dev   # в другом (из папки app)
//! ```
//!
//! Файлы отдаются нарочно медленно, чтобы было видно прогресс. «Игра» печатает лог, создаёт мир и ждёт. В Linux и macOS
//! это скрипт, в Windows — сама эта программа: лаунчер скачивает её под именем `java.exe`.
//!
//! `ASYMPTOTE_HOME=<папка>` (только в отладочной сборке) уводит все файлы лаунчера в сторону от настоящих.
#[path = "../tests/common/mod.rs"]
mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use asymptote_core::runtime::platform_key;
use asymptote_core::Platform;
use common::sha1_hex;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ADDRESS: &str = "127.0.0.1:4780";
const GAME: &str = r#"#!/bin/sh
echo '<log4j:Event logger="a" timestamp="1" level="INFO" thread="Render thread">'
echo '  <log4j:Message><![CDATA[Setting user: demo]]></log4j:Message>'
echo '</log4j:Event>'
echo "[dev] game folder: $PWD"
case "$*" in *1.7.10*) sleep 2; echo 'java.lang.IllegalStateException: demo crash' >&2; exit 1;; esac
mkdir -p "saves/World-$$"
exec sleep 600
"#;

/// Игра для Windows. Как и настоящие старые версии, при запуске через launchwrapper пишет мир не в рабочую папку,
/// а в `%APPDATA%\.minecraft`.
fn play() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = std::env::current_dir().unwrap_or_default();
    println!("Setting user: demo");
    println!("[dev] game folder: {}", folder.display());
    if args.iter().any(|arg| arg == "1.7.10") {
        std::thread::sleep(Duration::from_secs(2));
        eprintln!("java.lang.IllegalStateException: demo crash");
        std::process::exit(1);
    }
    let old = args.iter().any(|arg| arg.starts_with("net.minecraft.launchwrapper"));
    let home = match std::env::var_os("APPDATA") {
        Some(appdata) if old => std::path::PathBuf::from(appdata).join(".minecraft"),
        _ => folder,
    };
    let version = args.iter().skip_while(|arg| *arg != "--version").nth(1).cloned().unwrap_or_default();
    let world = home.join("saves").join(format!("World {version}"));
    match std::fs::create_dir_all(&world) {
        Ok(()) => println!("[dev] world: {}", world.display()),
        Err(err) => eprintln!("[dev] cannot create the world: {err}"),
    }
    std::thread::sleep(Duration::from_secs(4)); // настоящая игра тоже открывает окно не сразу
    show_window();
}

/// Пустое окно вместо игры. Работает, пока игру не остановят.
#[cfg(windows)]
fn show_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let text = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (class, title) = (text("STATIC"), text("Dev Minecraft"));
    // SAFETY: строки живут дольше вызова, сообщения разбирает тот же поток, что создал окно.
    unsafe {
        let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        CreateWindowExW(0, class.as_ptr(), title.as_ptr(), style, 100, 100, 640, 400, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

#[cfg(not(windows))]
fn show_window() {}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    if cfg!(windows) && std::env::current_exe()?.file_stem().is_some_and(|name| name == "java") {
        play();
        return Ok(());
    }
    let routes = Arc::new(routes());
    let polls = Arc::new(AtomicUsize::new(0));
    let listener = tokio::net::TcpListener::bind(ADDRESS).await?;
    println!("dev server: http://{ADDRESS}");
    loop {
        let (mut socket, _) = listener.accept().await?;
        let (routes, polls) = (Arc::clone(&routes), Arc::clone(&polls));
        tokio::spawn(async move {
            let mut buf = vec![0u8; 16384];
            let n = socket.read(&mut buf).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (status, body) = match path.as_str() {
                page if page.starts_with("/oauth/authorize?") => (200, sign_in_page(page).into_bytes()),
                // Первые два опроса — «ещё не подтвердил», третий — вход выполнен.
                "/oauth/token" if request.contains("device_code") && polls.fetch_add(1, Ordering::SeqCst) % 3 != 2 => {
                    (400, json!({ "error": "authorization_pending" }).to_string().into_bytes())
                }
                _ => match routes.get(&path) {
                    Some(body) => (200, body.clone()),
                    None => (404, b"{}".to_vec()),
                },
            };
            let head = format!("HTTP/1.1 {status} X\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                if path.starts_with("/oauth/authorize?") { "text/html; charset=utf-8" } else { "application/json" }, body.len());
            let _ = socket.write_all(head.as_bytes()).await;
            for chunk in body.chunks(128 * 1024) {
                if socket.write_all(chunk).await.is_err() {
                    return;
                }
                if body.len() > 256 * 1024 {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
            let _ = socket.shutdown().await;
        });
    }
}

/// Поддельная страница Microsoft: две кнопки вместо логина и пароля.
fn sign_in_page(path: &str) -> String {
    let state = path.split(['?', '&']).find_map(|part| part.strip_prefix("state=")).unwrap_or_default();
    let back = asymptote_core::auth::microsoft::REDIRECT_URI;
    format!(
        "<title>Dev sign-in</title><body style='font:18px sans-serif;padding:40px'><h1>Поддельный Microsoft</h1>\
         <p><a id=ok href='{back}?code=dev&state={state}'>Войти как DemoPlayer</a></p>\
         <p><a id=no href='{back}?error=access_denied&state={state}'>Отказаться</a></p>"
    )
}

fn this_program() -> Vec<u8> {
    std::env::current_exe().and_then(std::fs::read).expect("the dev server can read itself")
}

fn routes() -> HashMap<String, Vec<u8>> {
    let url = |path: &str| format!("http://{ADDRESS}{path}");
    let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
    let mut put = |path: &str, body: Vec<u8>| {
        routes.insert(path.to_string(), body.clone());
        body
    };
    let file = |path: &str, body: &[u8]| json!({ "sha1": sha1_hex(body), "size": body.len(), "url": url(path) });

    let jar = put("/files/client.jar", vec![7u8; 14 * 1024 * 1024]);
    let mut objects = serde_json::Map::new();
    for i in 0..60u32 {
        let body: Vec<u8> = i.to_le_bytes().repeat(40_000);
        let hash = sha1_hex(&body);
        objects.insert(format!("minecraft/sounds/{i}.ogg"), json!({ "hash": hash, "size": body.len() }));
        put(&format!("/res/{}/{hash}", &hash[..2]), body);
    }
    let index = put("/index.json", json!({ "objects": objects }).to_string().into_bytes());

    let versions = [
        ("26.1", "release", "2026-03-24"), ("26w10a", "snapshot", "2026-03-03"), ("1.21.11", "release", "2025-12-09"),
        ("1.21.4", "release", "2024-12-03"), ("1.20.1", "release", "2023-06-12"), ("1.16.5", "release", "2021-01-15"),
        ("1.12.2", "release", "2017-09-18"), ("1.7.10", "release", "2014-06-26"), ("b1.7.3", "old_beta", "2011-07-08"),
        ("a1.2.6", "old_alpha", "2010-12-03"),
    ];
    let mut entries: Vec<Value> = Vec::new();
    for (id, kind, date) in versions {
        let mut asset_index = file("/index.json", &index);
        asset_index["id"] = json!("dev");
        let body = json!({
            "id": id, "type": kind,
            "mainClass": if kind.starts_with("old") { "net.minecraft.launchwrapper.Launch" } else { "net.minecraft.client.main.Main" },
            "minecraftArguments": "--username ${auth_player_name} --version ${version_name} --gameDir ${game_directory} --accessToken ${auth_access_token}",
            "assetIndex": asset_index, "downloads": { "client": file("/files/client.jar", &jar) }, "libraries": []
        });
        let body = put(&format!("/v/{id}.json"), body.to_string().into_bytes());
        entries.push(json!({
            "id": id, "type": kind, "url": url(&format!("/v/{id}.json")), "sha1": sha1_hex(&body),
            "releaseTime": format!("{date}T12:00:00+00:00")
        }));
    }
    put("/version_manifest_v2.json", json!({ "latest": { "release": "26.1", "snapshot": "26w10a" }, "versions": entries }).to_string().into_bytes());

    let java = put("/rt/java", if cfg!(windows) { this_program() } else { GAME.as_bytes().to_vec() });
    let binary = if cfg!(windows) { "bin/java.exe" } else { "bin/java" };
    let component = put(
        "/rt/component.json",
        json!({ "files": { "bin": { "type": "directory" }, binary: { "type": "file", "executable": true, "downloads": { "raw": file("/rt/java", &java) } } } }).to_string().into_bytes(),
    );
    let key = platform_key(&Platform::current()).unwrap_or("linux");
    put("/rt/all.json", json!({ key: { "jre-legacy": [{ "manifest": file("/rt/component.json", &component), "version": { "name": "dev" } }] } }).to_string().into_bytes());

    // ---- вход Microsoft ----
    put("/oauth/devicecode", json!({ "user_code": "ASMP-2612", "device_code": "dev", "verification_uri": "https://www.microsoft.com/link", "expires_in": 900, "interval": 1 }).to_string().into_bytes());
    put("/oauth/token", json!({ "access_token": "dev-ms-token", "refresh_token": "dev-refresh-token" }).to_string().into_bytes());
    let xbox = json!({ "Token": "dev", "DisplayClaims": { "xui": [{ "uhs": "0" }] } }).to_string().into_bytes();
    put("/xbl", xbox.clone());
    put("/xsts", xbox);
    put("/mc/authentication/login_with_xbox", json!({ "access_token": "dev-minecraft-token", "expires_in": 86400 }).to_string().into_bytes());
    put("/mc/minecraft/profile", json!({ "id": "069a79f444e94726a5befca90e38aaf5", "name": "DemoPlayer" }).to_string().into_bytes());
    routes
}
