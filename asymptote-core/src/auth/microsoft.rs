//! Вход через Microsoft. Два способа:
//!
//! * окно (authorization code + PKCE): приложение показывает страницу Microsoft в отдельном окне и ждёт, пока она
//!   перейдёт на `REDIRECT_URI`; в этом адресе лежит одноразовый код (`browser_login` → `finish_browser_login`);
//! * короткий код (device code): пользователь вводит его на странице Microsoft на любом устройстве (`start` → `wait`).
//!
//! Дальше у обоих одна цепочка обменов: токен Microsoft → Xbox Live → XSTS → сервисы Minecraft → профиль игрока.
//!
//! Нужен id приложения из портала Azure, причём одобренный Mojang (см. `docs/MICROSOFT.md` приложения).
//! Токены этот модуль никуда не сохраняет: хранение — дело приложения (системное хранилище паролей).

use std::fmt;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use reqwest::{Client, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::Account;
use crate::download::or_cancelled;
use crate::error::{AuthFailure, CoreError, Result};

const SCOPE: &str = "XboxLive.signin offline_access";

/// Куда Microsoft возвращает после входа. Стандартный адрес для программ: страница пустая, важен только сам переход.
/// Должен быть включён в портале Azure (Authentication → Mobile and desktop applications).
pub const REDIRECT_URI: &str = "https://login.microsoftonline.com/common/oauth2/nativeclient";

/// Начатый вход через окно. Секреты остаются в программе, на страницу уходит только `url`.
#[derive(Clone)]
pub struct BrowserLogin {
    pub url: Url,
    /// Ключ PKCE: без него перехваченный код бесполезен.
    verifier: String,
    /// Метка этого входа: ответ с чужой меткой не принимаем.
    state: String,
}

impl BrowserLogin {
    /// Вернула ли страница пользователя обратно (с кодом или с отказом).
    pub fn is_finished_by(&self, url: &Url) -> bool {
        url.as_str().split(['?', '#']).next() == Some(REDIRECT_URI)
    }

    fn code_from(&self, url: &Url) -> Result<String> {
        let value = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
        if !self.is_finished_by(url) || value("state").as_deref() != Some(self.state.as_str()) {
            return Err(CoreError::Auth(AuthFailure::Other("unexpected answer from the sign-in page".into())));
        }
        if let Some(error) = value("error") {
            return Err(match error.as_str() {
                "access_denied" => CoreError::Auth(AuthFailure::Declined),
                _ => OAuthError { error, error_description: value("error_description").unwrap_or_default() }.into_error(),
            });
        }
        value("code").ok_or_else(|| CoreError::Auth(AuthFailure::Other("the sign-in page returned no code".into())))
    }
}

fn random_text() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|err| CoreError::Io(std::io::Error::other(err.to_string())))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Адреса сервисов (в тестах подменяются локальным сервером).
#[derive(Debug, Clone)]
pub struct AuthEndpoints {
    pub oauth: String,
    pub xbox_live: String,
    pub xsts: String,
    pub minecraft: String,
}

impl Default for AuthEndpoints {
    fn default() -> Self {
        Self {
            oauth: "https://login.microsoftonline.com/consumers/oauth2/v2.0".into(),
            xbox_live: "https://user.auth.xboxlive.com/user/authenticate".into(),
            xsts: "https://xsts.auth.xboxlive.com/xsts/authorize".into(),
            minecraft: "https://api.minecraftservices.com".into(),
        }
    }
}

/// Код, который пользователь вводит на странице Microsoft.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    /// Через сколько секунд код перестанет действовать.
    pub expires_in: u64,
    #[serde(skip_serializing, default = "default_interval")]
    interval: u64,
    /// Секрет лаунчера, на фронтенд не уходит.
    #[serde(skip_serializing)]
    device_code: String,
}

fn default_interval() -> u64 {
    5
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerProfile {
    pub uuid: String,
    pub name: String,
}

/// Успешный вход. `refresh_token` надо сохранить: с ним следующий вход пройдёт без участия пользователя.
#[derive(Clone)]
pub struct MicrosoftSession {
    pub profile: PlayerProfile,
    pub refresh_token: String,
    access_token: String,
    expires_at: Instant,
}

impl MicrosoftSession {
    pub fn account(&self) -> Account {
        Account {
            username: self.profile.name.clone(),
            uuid: self.profile.uuid.clone(),
            access_token: self.access_token.clone(),
            user_type: "msa".into(),
            xuid: String::new(),
            client_id: String::new(),
        }
    }

    /// Хватит ли токена ещё хотя бы на 10 минут.
    pub fn is_fresh(&self) -> bool {
        self.expires_at > Instant::now() + Duration::from_secs(600)
    }
}

impl fmt::Debug for MicrosoftSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MicrosoftSession").field("profile", &self.profile).finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct MicrosoftAuth {
    http: Client,
    client_id: String,
    endpoints: AuthEndpoints,
}

#[derive(Deserialize)]
struct OAuthTokens {
    access_token: String,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct OAuthError {
    error: String,
    #[serde(default)]
    error_description: String,
}

impl OAuthError {
    /// Описание Microsoft многострочное (id запроса, время); полезна только первая строка.
    fn into_error(self) -> CoreError {
        let details = format!("{}: {}", self.error, self.error_description.lines().next().unwrap_or_default());
        CoreError::Auth(match self.error.as_str() {
            "invalid_client" | "unauthorized_client" => AuthFailure::AppMisconfigured(details),
            _ => AuthFailure::Other(details),
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct XboxToken {
    token: String,
    display_claims: DisplayClaims,
}

#[derive(Deserialize)]
struct DisplayClaims {
    xui: Vec<XboxUser>,
}

#[derive(Deserialize)]
struct XboxUser {
    uhs: String,
}

#[derive(Deserialize)]
struct MinecraftToken {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
}

impl MicrosoftAuth {
    pub fn new(http: Client, client_id: impl Into<String>, endpoints: AuthEndpoints) -> Result<Self> {
        let client_id = client_id.into().trim().to_string();
        if client_id.is_empty() {
            return Err(CoreError::Auth(AuthFailure::NotConfigured));
        }
        Ok(Self { http, client_id, endpoints })
    }

    /// Вход через окно, шаг 1: адрес страницы.
    pub fn browser_login(&self) -> Result<BrowserLogin> {
        let (verifier, state) = (random_text()?, random_text()?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        let query = [
            ("client_id", self.client_id.as_str()),
            ("response_type", "code"),
            ("response_mode", "query"),
            ("redirect_uri", REDIRECT_URI),
            ("scope", SCOPE),
            ("prompt", "select_account"),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ];
        let url = Url::parse_with_params(&format!("{}/authorize", self.endpoints.oauth), query)
            .map_err(|err| CoreError::Auth(AuthFailure::Other(err.to_string())))?;
        Ok(BrowserLogin { url, verifier, state })
    }

    /// Вход через окно, шаг 2: `answer` — адрес, на который Microsoft вернула пользователя.
    pub async fn finish_browser_login(&self, login: &BrowserLogin, answer: &Url) -> Result<MicrosoftSession> {
        let code = login.code_from(answer)?;
        let form = [
            ("client_id", self.client_id.as_str()),
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", REDIRECT_URI),
            ("code_verifier", login.verifier.as_str()),
            ("scope", SCOPE),
        ];
        let response = self.http.post(format!("{}/token", self.endpoints.oauth)).form(&form).send().await?;
        match oauth_answer::<OAuthTokens>(response).await? {
            Ok(tokens) => self.finish(tokens, None).await,
            Err(err) => Err(err.into_error()),
        }
    }

    /// Вход по коду, шаг 1: получить код для пользователя.
    pub async fn start(&self) -> Result<DeviceCode> {
        let url = format!("{}/devicecode", self.endpoints.oauth);
        let form = [("client_id", self.client_id.as_str()), ("scope", SCOPE)];
        let response = self.http.post(url).form(&form).send().await?;
        match oauth_answer(response).await? {
            Ok(code) => Ok(code),
            Err(err) => Err(err.into_error()),
        }
    }

    /// Вход по коду, шаг 2: ждать, пока пользователь подтвердит вход в браузере.
    pub async fn wait(&self, code: &DeviceCode, cancel: &CancellationToken) -> Result<MicrosoftSession> {
        let deadline = Instant::now() + Duration::from_secs(code.expires_in);
        let mut interval = code.interval;
        let url = format!("{}/token", self.endpoints.oauth);
        let form = [
            ("client_id", self.client_id.as_str()),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("device_code", code.device_code.as_str()),
        ];
        loop {
            or_cancelled(cancel, tokio::time::sleep(Duration::from_secs(interval))).await?;
            if Instant::now() >= deadline {
                return Err(CoreError::Auth(AuthFailure::CodeExpired));
            }
            let response = match or_cancelled(cancel, self.http.post(&url).form(&form).send()).await? {
                Ok(response) => response,
                Err(err) => {
                    // Связь моргнула, пока человек был в браузере: код ещё действует, просто спросим снова.
                    tracing::warn!(%err, "polling for the sign-in failed, retrying");
                    continue;
                }
            };
            match oauth_answer::<OAuthTokens>(response).await? {
                Ok(tokens) => return or_cancelled(cancel, self.finish(tokens, None)).await?,
                Err(err) => match err.error.as_str() {
                    "authorization_pending" => {}
                    "slow_down" => interval += 5,
                    "authorization_declined" | "access_denied" => return Err(CoreError::Auth(AuthFailure::Declined)),
                    "expired_token" => return Err(CoreError::Auth(AuthFailure::CodeExpired)),
                    _ => return Err(err.into_error()),
                },
            }
        }
    }

    /// Вход без участия пользователя по сохранённому `refresh_token`.
    pub async fn refresh(&self, refresh_token: &str) -> Result<MicrosoftSession> {
        let form = [
            ("client_id", self.client_id.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("scope", SCOPE),
        ];
        let response = self.http.post(format!("{}/token", self.endpoints.oauth)).form(&form).send().await?;
        match oauth_answer::<OAuthTokens>(response).await? {
            Ok(tokens) => self.finish(tokens, Some(refresh_token)).await,
            Err(err) if matches!(err.error.as_str(), "invalid_grant" | "interaction_required") => {
                Err(CoreError::Auth(AuthFailure::SessionExpired))
            }
            Err(err) => Err(err.into_error()),
        }
    }

    /// Токен Microsoft → Xbox Live → XSTS → Minecraft → профиль.
    async fn finish(&self, tokens: OAuthTokens, previous_refresh: Option<&str>) -> Result<MicrosoftSession> {
        let refresh_token = tokens
            .refresh_token
            .or_else(|| previous_refresh.map(str::to_string))
            .ok_or_else(|| CoreError::Auth(AuthFailure::Other("Microsoft did not return a refresh token".into())))?;

        let xbox: XboxToken = self
            .post_json(
                &self.endpoints.xbox_live,
                json!({
                    "Properties": { "AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": format!("d={}", tokens.access_token) },
                    "RelyingParty": "http://auth.xboxlive.com", "TokenType": "JWT"
                }),
            )
            .await?;
        let xsts = self.xsts(&xbox.token).await?;
        let user_hash = xsts.display_claims.xui.first().map_or("", |u| u.uhs.as_str());

        let response = self
            .http
            .post(format!("{}/authentication/login_with_xbox", self.endpoints.minecraft))
            .json(&json!({ "identityToken": format!("XBL3.0 x={user_hash};{}", xsts.token) }))
            .send()
            .await?;
        if response.status() == StatusCode::FORBIDDEN {
            return Err(CoreError::Auth(AuthFailure::AppNotApproved));
        }
        let minecraft: MinecraftToken = response.error_for_status()?.json().await?;

        Ok(MicrosoftSession {
            profile: self.profile(&minecraft.access_token).await?,
            refresh_token,
            expires_at: Instant::now() + Duration::from_secs(minecraft.expires_in),
            access_token: minecraft.access_token,
        })
    }

    async fn xsts(&self, xbox_token: &str) -> Result<XboxToken> {
        let body = json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbox_token] },
            "RelyingParty": "rp://api.minecraftservices.com/", "TokenType": "JWT"
        });
        let response = self.http.post(&self.endpoints.xsts).json(&body).send().await?;
        if response.status() == StatusCode::UNAUTHORIZED {
            let answer: serde_json::Value = response.json().await.unwrap_or_default();
            return Err(CoreError::Auth(xsts_failure(answer["XErr"].as_u64().unwrap_or(0))));
        }
        Ok(response.error_for_status()?.json().await?)
    }

    async fn profile(&self, token: &str) -> Result<PlayerProfile> {
        #[derive(Deserialize)]
        struct Answer {
            id: String,
            name: String,
        }
        let url = format!("{}/minecraft/profile", self.endpoints.minecraft);
        let response = self.http.get(url).bearer_auth(token).send().await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Err(CoreError::Auth(AuthFailure::NoMinecraft));
        }
        let answer: Answer = response.error_for_status()?.json().await?;
        Ok(PlayerProfile { uuid: answer.id, name: answer.name })
    }

    async fn post_json<T: DeserializeOwned>(&self, url: &str, body: serde_json::Value) -> Result<T> {
        Ok(self.http.post(url).json(&body).send().await?.error_for_status()?.json().await?)
    }
}

/// OAuth сообщает об ошибках телом JSON с кодом 400: это нормальный ответ, а не сбой сети.
async fn oauth_answer<T: DeserializeOwned>(response: reqwest::Response) -> Result<std::result::Result<T, OAuthError>> {
    if response.status().is_success() {
        return Ok(Ok(response.json().await?));
    }
    if response.status().is_client_error() {
        return Ok(Err(response.json().await?));
    }
    Err(response.error_for_status().map(|_| CoreError::Cancelled).unwrap_or_else(CoreError::from))
}

fn xsts_failure(code: u64) -> AuthFailure {
    match code {
        2148916233 => AuthFailure::NoXboxProfile,
        2148916235 => AuthFailure::RegionBlocked,
        2148916236 | 2148916237 => AuthFailure::AgeVerification,
        2148916238 => AuthFailure::ChildAccount,
        other => AuthFailure::Other(format!("Xbox Live refused the sign-in (XErr {other})")),
    }
}
