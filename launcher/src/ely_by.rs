//! Ely.By authentication (Yggdrasil-compatible): username/password auth, token refresh,
//! profile fetching, and ownership check. Compatible with Ely.By and other Yggdrasil auth servers.

use gpui::{div, px, rgb, Div, FontWeight, Styled, ParentElement, IntoElement};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::error::Error;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{account::store, proxy};

/// The configured Ely.By auth server URL, from build-time or run-time env.
pub fn auth_server_url() -> Option<String> {
    std::env::var("HORIZON_ELY_BY_AUTH_URL")
        .ok()
        .or_else(|| option_env!("HORIZON_ELY_BY_AUTH_URL").map(str::to_owned))
        .map(|u| u.trim_end_matches('/').to_owned())
        .filter(|u| !u.is_empty())
}

/// The configured Ely.By session server URL, from build-time or run-time env.
pub fn session_server_url() -> Option<String> {
    std::env::var("HORIZON_ELY_BY_SESSION_URL")
        .ok()
        .or_else(|| option_env!("HORIZON_ELY_BY_SESSION_URL").map(str::to_owned))
        .map(|u| u.trim_end_matches('/').to_owned())
        .filter(|u| !u.is_empty())
}

/// Default Ely.By endpoints (can be overridden by env vars).
///
/// Ely.By serves both the Yggdrasil auth routes and the authlib session routes from the
/// same host: `authserver.ely.by`. The session routes live under `/session/...` on that
/// host too, so both defaults point at it.
pub const DEFAULT_AUTH_URL: &str = "https://authserver.ely.by";
pub const DEFAULT_SESSION_URL: &str = "https://authserver.ely.by";

/// Ely.By's skin/cape service, used when the account's textures aren't in the auth response.
pub const DEFAULT_SKINS_URL: &str = "https://skinsystem.ely.by";

/// Resolved endpoints for the current configuration.
#[derive(Clone, Debug)]
pub struct ElyByEndpoints {
    pub auth: String,
    pub session: String,
}

impl ElyByEndpoints {
    pub fn live() -> Self {
        Self {
            auth: auth_server_url().unwrap_or_else(|| DEFAULT_AUTH_URL.into()),
            session: session_server_url().unwrap_or_else(|| DEFAULT_SESSION_URL.into()),
        }
    }
}

/// Request builder with launcher user agent, timeouts, and proxy support.
fn builder() -> ureq::AgentBuilder {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .timeout_connect(Duration::from_secs(10))
        .user_agent(&format!("horizon-launcher/{}", crate::backend::VERSION))
}

/// Make a request through the player's proxy.
fn request(method: &str, url: &str) -> ureq::Request {
    builder().build().request(method, url)
}

/// Send a request with JSON body, return status and parsed JSON.
/// Unlike ureq::Request::send_json, this captures the response body even on non-2xx.
fn send_json(
    request: ureq::Request,
    body: Value,
    service: &str,
) -> Result<(u16, Value), String> {
    let response = request
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .send_json(body);
    let (status, text) = match response {
        Ok(resp) => (resp.status(), resp.into_string().unwrap_or_default()),
        Err(ureq::Error::Status(status, resp)) => (
            status,
            resp.into_string().unwrap_or_default(),
        ),
        Err(ureq::Error::Transport(e)) => return Err(transport_failure(service, &e)),
    };
    Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

/// Send a request with form body.
fn send_form(
    request: ureq::Request,
    fields: Vec<(&str, &str)>,
    service: &str,
) -> Result<(u16, Value), String> {
    let response = request
        .send_form(&fields)
        .map_err(|e| match e {
            ureq::Error::Status(_, r) => format!("HTTP error: {}", r.status()),
            ureq::Error::Transport(e) => transport_failure(service, &e),
        })?;
    let status = response.status();
    let text = response.into_string().unwrap_or_default();
    Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

/// Format a transport failure for the player.
fn transport_failure(service: &str, e: &ureq::Transport) -> String {
    use ureq::ErrorKind as K;
    let kind = e.kind();
    let shown = match kind {
        K::Dns => "the server's address could not be found (DNS)",
        K::ConnectionFailed | K::Io => {
            // Check if it's a timeout or connection issue
            if let Some(io_err) = e.source().and_then(|e| e.downcast_ref::<std::io::Error>()) {
                match io_err.kind() {
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
                        "the connection timed out"
                    }
                    std::io::ErrorKind::ConnectionRefused => "the connection was refused",
                    std::io::ErrorKind::ConnectionReset => "the connection was reset",
                    _ => "could not reach the server",
                }
            } else {
                "could not reach the server"
            }
        }
        K::ProxyConnect => "the proxy could not connect",
        K::ProxyUnauthorized => "the proxy requires authentication or rejected its credentials",
        _ => "could not reach the server",
    };
    format!("Could not reach {service}: {shown}. Check your internet connection.")
}

/// Extract a string field from JSON.
fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// Current Unix timestamp.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Yggdrasil authenticate request.
#[derive(Serialize)]
struct AuthenticateRequest {
    username: String,
    password: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_user: Option<bool>,
}

/// Yggdrasil authenticate response.
#[derive(Deserialize, Debug)]
pub struct AuthenticateResponse {
    pub access_token: String,
    pub client_token: String,
    #[serde(default)]
    pub available_profiles: Vec<Profile>,
    #[serde(default)]
    pub selected_profile: Option<Profile>,
    #[serde(default)]
    pub user: Option<User>,
}

/// Yggdrasil profile.
#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct Profile {
    pub id: String,
    pub name: String,
}

/// Yggdrasil user info.
#[derive(Deserialize, Debug)]
pub struct User {
    pub id: String,
    pub properties: Vec<UserProperty>,
}

/// User property (for textures/skins).
#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct UserProperty {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub signature: Option<String>,
}

/// Yggdrasil refresh request.
#[derive(Serialize)]
struct RefreshRequest {
    access_token: String,
    client_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_profile: Option<Profile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_user: Option<bool>,
}

/// Yggdrasil validate request.
#[derive(Serialize)]
struct ValidateRequest {
    access_token: String,
    client_token: String,
}

/// Yggdrasil signout request.
#[derive(Serialize)]
struct SignoutRequest {
    username: String,
    password: String,
}

/// Ely.By authentication errors.
#[derive(Debug, thiserror::Error)]
pub enum ElyByError {
    #[error("Invalid credentials: {0}")]
    InvalidCredentials(String),
    #[error("Account not found: {0}")]
    AccountNotFound(String),
    #[error("Server error: {0}")]
    ServerError(String),
    #[error("Network error: {0}")]
    NetworkError(String),
    #[error("Token expired or invalid")]
    TokenExpired,
    #[error("No profile selected")]
    NoProfile,
    #[error("Configuration missing: {0}")]
    ConfigMissing(String),
}

impl From<ureq::Error> for ElyByError {
    fn from(e: ureq::Error) -> Self {
        match e {
            ureq::Error::Status(403, _) => ElyByError::InvalidCredentials("Invalid username or password".into()),
            ureq::Error::Status(404, _) => ElyByError::AccountNotFound("Account not found".into()),
            ureq::Error::Status(s, r) if s >= 500 => ElyByError::ServerError(format!("Server error {s}: {}", r.status())),
            ureq::Error::Status(s, _) => ElyByError::ServerError(format!("HTTP {s}")),
            ureq::Error::Transport(e) => ElyByError::NetworkError(e.to_string()),
        }
    }
}

impl From<String> for ElyByError {
    fn from(e: String) -> Self {
        ElyByError::ServerError(e)
    }
}

/// Whether the server's answer says the account is protected with two-factor authentication
/// and a code is needed. Ely.By answers 401 with "Account protected with two factor auth."
pub fn needs_two_factor(error: &str) -> bool {
    let lower = error.to_lowercase();
    lower.contains("two factor")
        || lower.contains("two-factor")
        || lower.contains("2fa")
        || lower.contains("two factor auth")
}

/// Authenticate with username and password against Ely.By.
pub fn authenticate(
    ep: &ElyByEndpoints,
    username: &str,
    password: &str,
) -> Result<AuthenticateResponse, ElyByError> {
    let client_token = uuid::Uuid::new_v4().to_string().replace('-', "");
    let body = json!({
        "agent": {"name": "Minecraft", "version": 1},
        "username": username,
        "password": password,
        "clientToken": client_token,
        "requestUser": true,
    });

    let (status, v) = send_json(request("POST", &format!("{}/auth/authenticate", ep.auth)), body, "Ely.By auth")?;

    if status == 200 {
        let resp: AuthenticateResponse = serde_json::from_value(v)
            .map_err(|e| ElyByError::ServerError(format!("Invalid response: {e}")))?;
        if resp.selected_profile.is_none() && resp.available_profiles.is_empty() {
            return Err(ElyByError::NoProfile);
        }
        Ok(resp)
    } else if status == 401 || status == 403 {
        // Ely.By answers 401 for a wrong username or password (403 for some accounts).
        Err(ElyByError::InvalidCredentials(
            str_field(&v, "errorMessage").unwrap_or_else(|| "Invalid username or password".into()),
        ))
    } else if status == 400 {
        // A blank field reaches the server as a null credential; say so plainly.
        let message = str_field(&v, "errorMessage").unwrap_or_else(|| format!("HTTP {status}"));
        Err(ElyByError::ServerError(message))
    } else {
        Err(ElyByError::ServerError(
            str_field(&v, "errorMessage").unwrap_or_else(|| format!("HTTP {status}")),
        ))
    }
}

/// Refresh an access token.
pub fn refresh(
    ep: &ElyByEndpoints,
    access_token: &str,
    client_token: &str,
    selected_profile: Option<&Profile>,
) -> Result<AuthenticateResponse, ElyByError> {
    let body = json!({
        "accessToken": access_token,
        "clientToken": client_token,
        "selectedProfile": selected_profile,
        "requestUser": true,
    });

    let (status, v) = send_json(request("POST", &format!("{}/auth/refresh", ep.auth)), body, "Ely.By auth")?;

    if status == 200 {
        let resp: AuthenticateResponse = serde_json::from_value(v)
            .map_err(|e| ElyByError::ServerError(format!("Invalid response: {e}")))?;
        Ok(resp)
    } else if status == 403 {
        Err(ElyByError::TokenExpired)
    } else {
        Err(ElyByError::ServerError(
            str_field(&v, "errorMessage").unwrap_or_else(|| format!("HTTP {status}")),
        ))
    }
}

/// Validate an access token (check if still valid).
pub fn validate(ep: &ElyByEndpoints, access_token: &str, client_token: &str) -> Result<bool, ElyByError> {
    let body = json!({
        "accessToken": access_token,
        "clientToken": client_token,
    });

    let (status, _) = send_json(request("POST", &format!("{}/auth/validate", ep.auth)), body, "Ely.By auth")?;
    match status {
        // The token is good: the server says so with 204 (or 200 on some versions).
        200 | 204 => Ok(true),
        401 | 403 => Err(ElyByError::TokenExpired),
        _ => Ok(false),
    }
}

/// Sign out (invalidate tokens on server).
pub fn signout(ep: &ElyByEndpoints, username: &str, password: &str) -> Result<(), ElyByError> {
    let body = json!({
        "username": username,
        "password": password,
    });

    let (status, v) = send_json(request("POST", &format!("{}/auth/signout", ep.auth)), body, "Ely.By auth")?;

    if status == 204 {
        Ok(())
    } else if status == 401 || status == 403 {
        Err(ElyByError::InvalidCredentials(
            str_field(&v, "errorMessage").unwrap_or_else(|| "Invalid username or password".into()),
        ))
    } else {
        Err(ElyByError::ServerError(
            str_field(&v, "errorMessage").unwrap_or_else(|| format!("HTTP {status}")),
        ))
    }
}

/// Get profile textures (skins, capes) from the Ely.By skin service.
/// Returns the Mojang-compatible profile response with textures property.
pub fn get_profile(ep: &ElyByEndpoints, profile_name: &str) -> Result<Value, ElyByError> {
    // Ely.By's skin service uses the username, not UUID. `unsigned=false` asks for the
    // textures with Ely.By's signature, which the online servers check.
    let url = format!("{}/profile/{}?unsigned=false", DEFAULT_SKINS_URL, profile_name);
    let (status, v) = send_json(request("GET", &url), json!(null), "Ely.By skins")?;

    if status == 200 {
        Ok(v)
    } else if status == 404 {
        Err(ElyByError::AccountNotFound("Profile not found".into()))
    } else {
        Err(ElyByError::ServerError(format!("HTTP {status}")))
    }
}

/// Join a server (for online-mode server authentication).
pub fn join_server(
    ep: &ElyByEndpoints,
    access_token: &str,
    selected_profile: &Profile,
    server_id: &str,
) -> Result<(), ElyByError> {
    let body = json!({
        "accessToken": access_token,
        "selectedProfile": selected_profile.id,
        "serverId": server_id,
    });

    let (status, v) = send_json(request("POST", &format!("{}/session/join", ep.session)), body, "Ely.By session")?;

    if status == 200 || status == 204 {
        Ok(())
    } else if status == 403 {
        Err(ElyByError::InvalidCredentials("Token rejected by session server".into()))
    } else {
        Err(ElyByError::ServerError(
            str_field(&v, "errorMessage").unwrap_or_else(|| format!("HTTP {status}")),
        ))
    }
}

/// Check if the account owns Minecraft (Ely.By may have its own entitlements endpoint).
/// Ely.By has no entitlements endpoint like Mojang's: an account that can still validate its
/// token owns the game, and one whose token the server rejects does not.
pub fn check_ownership(ep: &ElyByEndpoints, access_token: &str, client_token: &str) -> Result<bool, ElyByError> {
    validate(ep, access_token, client_token)
}

/// Secrets stored for an Ely.By account.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ElyBySecrets {
    pub access_token: String,
    pub client_token: String,
    pub selected_profile: Profile,
    pub available_profiles: Vec<Profile>,
    pub user_properties: Option<Vec<UserProperty>>,
    pub expires_at: u64,
    pub owns: bool,
}

impl ElyBySecrets {
    pub fn new(resp: AuthenticateResponse, expires_in: u64) -> Self {
        // The selected profile is the one the server chose; without it, the first available
        // one (a server that answers with only `availableProfiles`).
        let selected = resp
            .selected_profile
            .clone()
            .or_else(|| resp.available_profiles.first().cloned())
            .unwrap_or(Profile {
                id: String::new(),
                name: String::new(),
            });
        Self {
            access_token: resp.access_token,
            client_token: resp.client_token,
            selected_profile: selected,
            available_profiles: resp.available_profiles,
            user_properties: resp.user.map(|u| u.properties),
            expires_at: now().saturating_add(expires_in),
            owns: true,
        }
    }

    pub fn is_expired(&self, margin: u64) -> bool {
        self.expires_at <= now() + margin
    }
}

/// Convert Ely.By profile to launcher Account.
pub fn profile_to_account(profile: &Profile, user_props: Option<&[UserProperty]>) -> crate::account::Account {
    let mut skin = None;
    let mut cape = None;

    if let Some(props) = user_props {
        for prop in props {
            if prop.name == "textures" {
                if let Ok(textures) = base64::decode(&prop.value) {
                    if let Ok(textures_str) = String::from_utf8(textures) {
                        if let Ok(v) = serde_json::from_str::<Value>(&textures_str) {
                            if let Some(textures_obj) = v.get("textures") {
                                if let Some(skin_obj) = textures_obj.get("SKIN") {
                                    if let Some(url) = skin_obj.get("url").and_then(Value::as_str) {
                                        let variant = skin_obj.get("metadata")
                                            .and_then(|m| m.get("model"))
                                            .and_then(Value::as_str)
                                            .unwrap_or("CLASSIC")
                                            .to_lowercase();
                                        skin = Some((url.to_string(), variant));
                                    }
                                }
                                if let Some(cape_obj) = textures_obj.get("CAPE") {
                                    if let Some(url) = cape_obj.get("url").and_then(Value::as_str) {
                                        cape = Some(url.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    crate::account::Account {
        uuid: profile.id.replace('-', "").to_lowercase(),
        name: profile.name.clone(),
        skin,
        cape,
    }
}

/// Ely.By logo at the given size (pixels square).
pub fn logo(size: f32) -> Div {
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .bg(gpui::rgb(0x2e7d32))
        .rounded(px(size * 0.2))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size_full()
                .text_color(gpui::white())
                .text_size(px(size * 0.5))
                .font_weight(FontWeight::BOLD)
                .child("E"),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_endpoints() {
        let ep = ElyByEndpoints::live();
        assert_eq!(ep.auth, DEFAULT_AUTH_URL);
        assert_eq!(ep.session, DEFAULT_SESSION_URL);
    }
}
