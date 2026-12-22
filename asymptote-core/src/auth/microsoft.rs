//! Вход через Microsoft (device code flow).
//!
//! Пользователь открывает страницу Microsoft в своём браузере и вводит короткий код: пароль лаунчер не видит.
//! Дальше цепочка обменов: токен Microsoft → Xbox Live → XSTS → сервисы Minecraft → профиль игрока.
//!
//! Нужен id приложения из портала Azure, причём одобренный Mojang (см. `docs/MICROSOFT.md` приложения).
//! Токены этот модуль никуда не сохраняет: хранение — дело приложения (системное хранилище паролей).

use std::fmt;
use std::time::{Duration, Instant};

use reqwest::{Client, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::Account;
use crate::download::or_cancelled;
use crate::error::{AuthFailure, CoreError, Result};

const SCOPE: &str = "XboxLive.signin offline_access";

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
        let details = self.error_description.lines().next().unwrap_or_default();
        CoreError::Auth(AuthFailure::Other(format!("{}: {details}", self.error)))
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

    /// Шаг 1: получить код для пользователя.
    pub async fn start(&self) -> Result<DeviceCode> {
        let url = format!("{}/devicecode", self.endpoints.oauth);
        let form = [("client_id", self.client_id.as_str()), ("scope", SCOPE)];
        let response = self.http.post(url).form(&form).send().await?;
        match oauth_answer(response).await? {
            Ok(code) => Ok(code),
            Err(err) => Err(err.into_error()),
        }
    }

    /// Шаг 2: ждать, пока пользователь подтвердит вход в браузере.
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
