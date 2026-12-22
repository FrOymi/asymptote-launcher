//! Вход через Microsoft на поддельных сервисах: проверяем логику, но не реальные ответы Microsoft.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use asymptote_core::auth::microsoft::REDIRECT_URI;
use asymptote_core::{AuthEndpoints, AuthFailure, CancellationToken, Core, CoreError, LauncherPaths, MicrosoftAuth};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type Script = Vec<(&'static str, u16, Value)>;

/// Отвечает строго по сценарию: `(путь, код, тело)`. Возвращает принятые запросы.
async fn scripted(script: Script) -> (MicrosoftAuth, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        let mut script: VecDeque<_> = script.into();
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut raw = Vec::new();
            loop {
                let mut buf = [0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                let length = head
                    .lines()
                    .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                    .unwrap_or(0);
                if n == 0 || body.len() >= length {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&raw).to_string();
            let path = request.split_whitespace().nth(1).unwrap_or("").to_string();
            let (expected, status, body) = script.pop_front().unwrap_or(("(конец сценария)", 500, json!({})));
            assert_eq!(path, expected);
            log.lock().unwrap().push(request);
            let body = body.to_string();
            let answer = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = socket.write_all(answer.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    let endpoints = AuthEndpoints {
        oauth: format!("{base}/oauth"),
        xbox_live: format!("{base}/xbl"),
        xsts: format!("{base}/xsts"),
        minecraft: format!("{base}/mc"),
    };
    let core = Core::new(LauncherPaths::new("/unused")).unwrap().with_auth_endpoints(endpoints);
    (core.microsoft_auth("client").unwrap(), seen)
}

fn device_code() -> (&'static str, u16, Value) {
    ("/oauth/devicecode", 200, json!({ "user_code": "ABCD", "device_code": "DEV", "verification_uri": "https://microsoft.com/link", "expires_in": 60, "interval": 0 }))
}
fn tokens() -> (&'static str, u16, Value) {
    ("/oauth/token", 200, json!({ "access_token": "MS", "refresh_token": "REFRESH-2" }))
}
fn xbox(path: &'static str) -> (&'static str, u16, Value) {
    (path, 200, json!({ "Token": "XT", "DisplayClaims": { "xui": [{ "uhs": "HASH" }] } }))
}
fn minecraft() -> (&'static str, u16, Value) {
    ("/mc/authentication/login_with_xbox", 200, json!({ "access_token": "MC-ACCESS-TOKEN-1234", "expires_in": 86400 }))
}

fn failure<T>(result: Result<T, CoreError>) -> AuthFailure {
    match result {
        Err(CoreError::Auth(failure)) => failure,
        Err(other) => panic!("unexpected error: {other}"),
        Ok(_) => panic!("expected a failure"),
    }
}

#[tokio::test]
async fn full_login_after_the_user_confirms() {
    let (auth, seen) = scripted(vec![
        device_code(),
        ("/oauth/token", 400, json!({ "error": "authorization_pending" })),
        tokens(),
        xbox("/xbl"),
        xbox("/xsts"),
        minecraft(),
        ("/mc/minecraft/profile", 200, json!({ "id": "0123456789abcdef0123456789abcdef", "name": "Fr0ymi" })),
    ])
    .await;
    let code = auth.start().await.unwrap();
    assert!(!serde_json::to_string(&code).unwrap().contains("DEV"), "the device secret must not reach the UI");

    let session = auth.wait(&code, &CancellationToken::new()).await.unwrap();
    assert_eq!(session.profile.name, "Fr0ymi");
    assert_eq!(session.refresh_token, "REFRESH-2");
    assert!(session.is_fresh());
    assert!(!format!("{session:?}").contains("MC-ACCESS"));
    let account = session.account();
    assert_eq!((account.user_type.as_str(), account.access_token.as_str()), ("msa", "MC-ACCESS-TOKEN-1234"));

    let seen = seen.lock().unwrap();
    assert!(seen[3].contains("d=MS"));
    assert!(seen[5].contains("XBL3.0 x=HASH;XT"));
}

#[tokio::test]
async fn login_in_a_window_needs_no_code_from_the_user() {
    let profile = ("/mc/minecraft/profile", 200, json!({ "id": "0123456789abcdef0123456789abcdef", "name": "Fr0ymi" }));
    let (auth, seen) = scripted(vec![tokens(), xbox("/xbl"), xbox("/xsts"), minecraft(), profile]).await;
    let login = auth.browser_login().unwrap();
    let query: std::collections::HashMap<_, _> = login.url.query_pairs().into_owned().collect();
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(query["redirect_uri"], REDIRECT_URI);
    assert_ne!(query["state"], auth.browser_login().unwrap().url.query_pairs().find(|(k, _)| k == "state").unwrap().1);

    let back = |rest: &str| reqwest::Url::parse(&format!("{REDIRECT_URI}?{rest}")).unwrap();
    assert!(!login.is_finished_by(&login.url));
    assert!(!login.is_finished_by(&reqwest::Url::parse("https://evil.example/common/oauth2/nativeclient?code=1").unwrap()));

    // Отказ и чужие ответы не доходят до обмена кода.
    let state = &query["state"];
    let declined = back(&format!("error=access_denied&state={state}"));
    assert_eq!(failure(auth.finish_browser_login(&login, &declined).await), AuthFailure::Declined);
    for bad in ["code=C&state=other".to_string(), "code=C".to_string(), format!("state={state}")] {
        assert!(matches!(failure(auth.finish_browser_login(&login, &back(&bad)).await), AuthFailure::Other(_)), "{bad}");
    }
    assert!(seen.lock().unwrap().is_empty());

    let answer = back(&format!("code=ONE-TIME&state={state}"));
    assert!(login.is_finished_by(&answer));
    let session = auth.finish_browser_login(&login, &answer).await.unwrap();
    assert_eq!((session.profile.name.as_str(), session.refresh_token.as_str()), ("Fr0ymi", "REFRESH-2"));
    let request = seen.lock().unwrap()[0].clone();
    assert!(request.contains("grant_type=authorization_code") && request.contains("code=ONE-TIME") && request.contains("code_verifier="));
}

#[tokio::test]
async fn failures_have_their_own_reasons() {
    let (auth, _) = scripted(vec![device_code(), ("/oauth/token", 400, json!({ "error": "authorization_declined" }))]).await;
    let code = auth.start().await.unwrap();
    assert_eq!(failure(auth.wait(&code, &CancellationToken::new()).await), AuthFailure::Declined);

    let (auth, _) = scripted(vec![("/oauth/token", 400, json!({ "error": "invalid_grant" }))]).await;
    assert_eq!(failure(auth.refresh("OLD").await), AuthFailure::SessionExpired);

    let (auth, _) = scripted(vec![tokens(), xbox("/xbl"), ("/xsts", 401, json!({ "XErr": 2148916233u64 }))]).await;
    assert_eq!(failure(auth.refresh("OLD").await), AuthFailure::NoXboxProfile);

    let (auth, _) =
        scripted(vec![tokens(), xbox("/xbl"), xbox("/xsts"), ("/mc/authentication/login_with_xbox", 403, json!({}))]).await;
    assert_eq!(failure(auth.refresh("OLD").await), AuthFailure::AppNotApproved);

    let (auth, _) =
        scripted(vec![tokens(), xbox("/xbl"), xbox("/xsts"), minecraft(), ("/mc/minecraft/profile", 404, json!({}))]).await;
    assert_eq!(failure(auth.refresh("OLD").await), AuthFailure::NoMinecraft);

    // Настоящий ответ Microsoft, когда в портале не включён «Allow public client flows».
    let rejected = json!({ "error": "invalid_client", "error_description": "AADSTS70002: The client application must be marked as 'mobile.'" });
    let (auth, _) = scripted(vec![("/oauth/devicecode", 401, rejected)]).await;
    assert!(matches!(failure(auth.start().await), AuthFailure::AppMisconfigured(details) if details.contains("AADSTS70002")));

    let core = Core::new(LauncherPaths::new("/unused")).unwrap();
    assert_eq!(failure(core.microsoft_auth("  ")), AuthFailure::NotConfigured);
}
