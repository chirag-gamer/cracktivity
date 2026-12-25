//! Sign in with ChatGPT (FR-24 extension, D-047, D-053): lets a user connect
//! their ChatGPT plan to power AI features without an API key. Implements the
//! documented open-source client contract (`developers.openai.com`,
//! `/siwc/token-sharing-open-source`):
//!
//! - Dynamic client registration: first sign-in sends
//!   `client_id=dynamic_agent_client` plus `agent_name_hint` and a persisted
//!   RFC 9562 UUIDv4 URN `ext_agent_host_id` (`urn:uuid:...`); the callback
//!   returns the issued `oaiapp_...` client id which is persisted and reused.
//! - Loopback redirect on `127.0.0.1:<ephemeral>` with path `/auth/callback`
//!   (ignoring `/favicon.ico` and browser preflight requests cleanly).
//! - Scopes: `openid profile email offline_access resource.invoke
//!   chatgpt.tokens.use.direct`, resource `https://api.openai.com/v1`.
//! - Token exchange & mutex-serialized refresh at
//!   `https://auth.openai.com/api/accounts/oauth/token`, plus revocation at
//!   `https://auth.openai.com/api/accounts/oauth/revoke` on disconnect.
//! - Inference: `POST https://api.openai.com/v1/responses` with `store: false`,
//!   `stream: true`.
//!
//! Only `auth.openai.com` and `api.openai.com` are contacted here (D-015;
//! both are in the netlog inventory). Tokens are stored atomically in a user
//! DPAPI-encrypted bundle (`<data_dir>/chatgpt-siwc.dpapi`) rather than Win32
//! Credential Manager blobs to avoid `CRED_MAX_CREDENTIAL_BLOB_SIZE` (2560 B)
//! failures on large OpenAI JWTs.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use base64::Engine;
use secrecy::{ExposeSecret, SecretString};
use sha2::{Digest, Sha256};
use url::Url;

/// Authorize, token, and revocation endpoints.
pub const AUTHORIZE_URL: &str = "https://auth.openai.com/api/accounts/authorize";
pub const TOKEN_URL: &str = "https://auth.openai.com/api/accounts/oauth/token";
pub const REVOKE_URL: &str = "https://auth.openai.com/api/accounts/oauth/revoke";
/// The resource indicator for plan-backed Responses API calls.
pub const RESOURCE: &str = "https://api.openai.com/v1";
pub const MODELS_URL: &str = "https://api.openai.com/v1/models";
/// First-sign-in registration entrypoint (not a usable client id itself).
pub const DYNAMIC_CLIENT: &str = "dynamic_agent_client";
pub const APP_NAME_HINT: &str = "cracktivity";
pub const REQUIRED_DIRECT_SCOPE: &str = "chatgpt.tokens.use.direct";
pub const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
pub const CALLBACK_PATH: &str = "/auth/callback";

const BUNDLE_FILE: &str = "chatgpt-siwc.dpapi";

pub const TARGET_CLIENT_ID: &str = "cracktivity.chatgpt.client_id";
pub const TARGET_ACCESS: &str = "cracktivity.chatgpt.access";
pub const TARGET_REFRESH: &str = "cracktivity.chatgpt.refresh";
pub const TARGET_MODEL: &str = "cracktivity.chatgpt.model";
pub const TARGET_EMAIL: &str = "cracktivity.chatgpt.email";
pub const TARGET_EXPIRES: &str = "cracktivity.chatgpt.expires";
pub const TARGET_HOST_ID: &str = "cracktivity.chatgpt.host_id";

/// Serializes refresh grants so rotating refresh tokens cannot race.
static REFRESH_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
/// Cancellation handle so an in-flight browser sign-in stops before 180s.
static CANCEL_FLOW: AtomicBool = AtomicBool::new(false);
pub const CALLBACK_TIMEOUT_SECS: u64 = 180;

pub fn cancel_connect() {
    CANCEL_FLOW.store(true, Ordering::SeqCst);
}

#[derive(Debug, thiserror::Error)]
pub enum SiwcError {
    #[error("sign-in was cancelled or timed out")]
    FlowCancelled,
    #[error("state mismatch: the callback does not match this attempt")]
    StateMismatch,
    #[error("token exchange failed: {0}")]
    Exchange(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("randomness failure: {0}")]
    Random(#[from] getrandom::Error),
    #[error("{0}")]
    Other(String),
}

/// What one successful sign-in leaves behind.
#[derive(Clone, Debug)]
pub struct Connected {
    pub email: String,
    pub model: String,
}

/// A list-visible model returned by ChatGPT `/v1/models`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct SiwcModel {
    pub slug: String,
    pub display_name: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, Default)]
struct SiwcBundle {
    #[serde(default)]
    host_id: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    id_token: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    expires_at: i64,
    #[serde(default)]
    earliest_refresh_at: i64,
}

pub struct Stored {
    pub client_id: String,
    pub access: SecretString,
    pub model: String,
    pub email: String,
    pub expires_at: i64,
    pub earliest_refresh_at: i64,
}

struct Pkce {
    verifier: String,
    challenge: String,
}

fn pkce() -> Result<Pkce, SiwcError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    let verifier = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(verifier.as_bytes()));
    Ok(Pkce {
        verifier,
        challenge,
    })
}

fn random_hex(n: usize) -> Result<String, SiwcError> {
    let mut bytes = vec![0u8; n];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// RFC 9562 UUIDv4 formatted as `urn:uuid:...`.
pub fn generate_uuidv4_urn() -> Result<String, SiwcError> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b)?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    Ok(format!(
        "urn:uuid:{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3],
        b[4], b[5],
        b[6], b[7],
        b[8], b[9],
        b[10], b[11], b[12], b[13], b[14], b[15]
    ))
}

fn bundle_path(data_dir: &Path) -> PathBuf {
    data_dir.join(BUNDLE_FILE)
}

#[cfg(windows)]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, SiwcError> {
    crate::platform::dpapi::protect(plain).map_err(|e| SiwcError::Other(e.to_string()))
}

#[cfg(not(windows))]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, SiwcError> {
    let _ = plain;
    Err(SiwcError::Other(
        "ChatGPT SIWC secure storage requires Windows DPAPI".into(),
    ))
}

#[cfg(windows)]
fn dpapi_unprotect(wrapped: &[u8]) -> Result<Vec<u8>, SiwcError> {
    crate::platform::dpapi::unprotect(wrapped).map_err(|e| SiwcError::Other(e.to_string()))
}

#[cfg(not(windows))]
fn dpapi_unprotect(wrapped: &[u8]) -> Result<Vec<u8>, SiwcError> {
    let _ = wrapped;
    Err(SiwcError::Other(
        "ChatGPT SIWC secure storage requires Windows DPAPI".into(),
    ))
}

fn load_bundle(data_dir: &Path) -> Option<SiwcBundle> {
    let path = bundle_path(data_dir);
    let wrapped = std::fs::read(path).ok()?;
    let plain = dpapi_unprotect(&wrapped).ok()?;
    serde_json::from_slice::<SiwcBundle>(&plain).ok()
}

fn save_bundle(data_dir: &Path, bundle: &SiwcBundle) -> Result<(), SiwcError> {
    std::fs::create_dir_all(data_dir)?;
    let plain = serde_json::to_vec(bundle).map_err(|e| SiwcError::Other(e.to_string()))?;
    let wrapped = dpapi_protect(&plain)?;
    let path = bundle_path(data_dir);
    let tmp = data_dir.join(format!("{BUNDLE_FILE}.tmp"));
    std::fs::write(&tmp, wrapped)?;
    std::fs::rename(&tmp, &path)?;
    cleanup_legacy_targets();
    Ok(())
}

fn cleanup_legacy_targets() {
    crate::platform::keyring::init();
    for t in [
        TARGET_CLIENT_ID,
        TARGET_ACCESS,
        TARGET_REFRESH,
        TARGET_MODEL,
        TARGET_EMAIL,
        TARGET_EXPIRES,
        TARGET_HOST_ID,
    ] {
        let _ = crate::platform::providers::delete_account_secret(t);
    }
}

fn ensure_host_id(bundle: &mut SiwcBundle) -> Result<String, SiwcError> {
    if bundle.host_id.starts_with("urn:uuid:") && bundle.host_id.len() == 45 {
        return Ok(bundle.host_id.clone());
    }
    let id = generate_uuidv4_urn()?;
    bundle.host_id = id.clone();
    Ok(id)
}

fn extract_http_error(status: u16, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        if let Some(desc) = v["error_description"].as_str().filter(|s| !s.is_empty()) {
            return format!("HTTP {status}: {desc}");
        }
        if let Some(msg) = v["error"]["message"].as_str().filter(|s| !s.is_empty()) {
            return format!("HTTP {status}: {msg}");
        }
        if let Some(err) = v["error"].as_str().filter(|s| !s.is_empty()) {
            return format!("HTTP {status}: {err}");
        }
        if let Some(detail) = v["detail"].as_str().filter(|s| !s.is_empty()) {
            return format!("HTTP {status}: {detail}");
        }
        if let Some(detail_msg) = v["detail"]["message"].as_str().filter(|s| !s.is_empty()) {
            return format!("HTTP {status}: {detail_msg}");
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        format!("HTTP {status}")
    } else {
        let snippet: String = trimmed.chars().take(300).collect();
        format!("HTTP {status}: {snippet}")
    }
}

fn http_post_form(url: &str, body: &str) -> Result<serde_json::Value, SiwcError> {
    let config = ureq::config::Config::builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(60)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    crate::platform::netlog::record_url(url);
    let response = agent
        .post(url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(body)
        .map_err(|e| SiwcError::Exchange(e.to_string()))?;
    let status = response.status().as_u16();
    let mut text = String::new();
    response
        .into_body()
        .into_reader()
        .read_to_string(&mut text)
        .map_err(SiwcError::Io)?;
    if !(200..300).contains(&status) {
        return Err(SiwcError::Exchange(extract_http_error(status, &text)));
    }
    if text.trim().is_empty() {
        return Ok(serde_json::json!({}));
    }
    serde_json::from_str(&text).map_err(|e| SiwcError::Exchange(format!("bad JSON: {e}")))
}

/// Loops until a request arrives at `/auth/callback` (skipping `/favicon.ico`
/// and other browser probe paths with `204 No Content`).
fn wait_callback(listener: TcpListener, expected_state: &str) -> Result<Url, SiwcError> {
    wait_callback_with_cancel(
        listener,
        expected_state,
        Duration::from_secs(CALLBACK_TIMEOUT_SECS),
        Some(&CANCEL_FLOW),
    )
}

fn wait_callback_with_cancel(
    listener: TcpListener,
    expected_state: &str,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<Url, SiwcError> {
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) || std::time::Instant::now() > deadline
        {
            return Err(SiwcError::FlowCancelled);
        }
        let mut conn = match listener.accept() {
            Ok((c, _)) => c,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            Err(e) => return Err(SiwcError::Io(e)),
        };
        let _ = conn.set_nonblocking(false);
        let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buf = [0u8; 8192];
        let n = conn.read(&mut buf).unwrap_or(0);
        let request = String::from_utf8_lossy(&buf[..n]).to_string();
        let target = request
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("")
            .to_string();

        if !target.starts_with(CALLBACK_PATH) {
            let _ = conn.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
            continue;
        }

        let mut respond = |body: &str| {
            let _ = conn.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .as_bytes(),
            );
        };

        let url = Url::parse(&format!("http://127.0.0.1:{port}{target}"))
            .map_err(|e| SiwcError::Other(e.to_string()))?;
        if let Some((_, err)) = url.query_pairs().find(|(k, _)| k == "error") {
            let desc = url
                .query_pairs()
                .find(|(k, _)| k == "error_description")
                .map(|(_, v)| v.to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| err.to_string());
            respond("<html><body><h3>Sign-in failed. Return to cracktivity for details.</h3></body></html>");
            if err == "access_denied" {
                return Err(SiwcError::FlowCancelled);
            }
            return Err(SiwcError::Exchange(desc));
        }

        let state_ok = url
            .query_pairs()
            .any(|(k, v)| k == "state" && v == expected_state);
        if !state_ok {
            respond("<html><body><h3>Sign-in state mismatch. You can close this window.</h3></body></html>");
            return Err(SiwcError::StateMismatch);
        }

        respond("<html><body><h3>Signed in to ChatGPT. Return to cracktivity.</h3></body></html>");
        return Ok(url);
    }
}

pub fn load_stored(data_dir: &Path) -> Option<Stored> {
    let b = load_bundle(data_dir)?;
    if b.client_id.is_empty() || b.access_token.is_empty() {
        return None;
    }
    Some(Stored {
        client_id: b.client_id,
        access: SecretString::from(b.access_token),
        model: b.model,
        email: b.email,
        expires_at: b.expires_at,
        earliest_refresh_at: b.earliest_refresh_at,
    })
}

pub fn set_selected_model(data_dir: &Path, model: &str) -> Result<(), SiwcError> {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if let Some(mut b) = load_bundle(data_dir) {
        b.model = trimmed.to_string();
        save_bundle(data_dir, &b)?;
    }
    Ok(())
}

/// Revokes the active grant on OpenAI when possible, clears tokens locally,
/// and preserves `host_id` + `client_id` so subsequent sign-ins reuse the
/// registered client cleanly.
pub fn disconnect(data_dir: &Path) {
    if let Some(mut b) = load_bundle(data_dir) {
        let token_to_revoke = if !b.refresh_token.is_empty() {
            Some(b.refresh_token.clone())
        } else if !b.access_token.is_empty() {
            Some(b.access_token.clone())
        } else {
            None
        };
        if let (Some(token), false) = (token_to_revoke, b.client_id.is_empty()) {
            let body = format!(
                "token={}&client_id={}",
                urlencoding(&token),
                urlencoding(&b.client_id)
            );
            let _ = http_post_form(REVOKE_URL, &body);
        }
        b.access_token.clear();
        b.refresh_token.clear();
        b.id_token.clear();
        b.email.clear();
        b.model.clear();
        b.expires_at = 0;
        b.earliest_refresh_at = 0;
        let _ = save_bundle(data_dir, &b);
    }
    cleanup_legacy_targets();
}

/// True when the stored access token is missing or expires within 60s
/// (respecting `earliest_refresh_at` unless past expiry).
pub fn needs_refresh(stored: &Stored) -> bool {
    let now = chrono::Utc::now().timestamp();
    if stored.expires_at <= now {
        return true;
    }
    if stored.earliest_refresh_at > now {
        return false;
    }
    stored.expires_at - 60 <= now
}

fn is_permanent_refresh_failure(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("invalid_grant")
        || lower.contains("invalid_client")
        || lower.contains("http 400")
        || lower.contains("http 401")
        || lower.contains("http 403")
        || lower.contains("revoked")
        || lower.contains("expired")
}

/// Serialized token refresh (`Mutex` protected). Returns an up-to-date `Stored`.
pub fn ensure_fresh_access(data_dir: &Path) -> Result<Stored, SiwcError> {
    ensure_fresh_access_at(data_dir, TOKEN_URL)
}

fn ensure_fresh_access_at(data_dir: &Path, token_url: &str) -> Result<Stored, SiwcError> {
    let current = load_stored(data_dir)
        .ok_or_else(|| SiwcError::Other("not signed in to ChatGPT (Settings -> AI)".into()))?;
    if !needs_refresh(&current) {
        return Ok(current);
    }
    let _guard = REFRESH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut bundle = load_bundle(data_dir)
        .ok_or_else(|| SiwcError::Other("not signed in to ChatGPT (Settings -> AI)".into()))?;
    let latest = Stored {
        client_id: bundle.client_id.clone(),
        access: SecretString::from(bundle.access_token.clone()),
        model: bundle.model.clone(),
        email: bundle.email.clone(),
        expires_at: bundle.expires_at,
        earliest_refresh_at: bundle.earliest_refresh_at,
    };
    if !needs_refresh(&latest) {
        return Ok(latest);
    }
    if bundle.refresh_token.is_empty() {
        return Err(SiwcError::Other(
            "no refresh token stored; reconnect ChatGPT in Settings -> AI".into(),
        ));
    }
    // Note: OAuth2 refresh grants MUST omit `scope` and include `resource`.
    let body = format!(
        "grant_type=refresh_token&client_id={}&refresh_token={}&resource={}",
        urlencoding(&bundle.client_id),
        urlencoding(&bundle.refresh_token),
        urlencoding(RESOURCE),
    );
    let v = match http_post_form(token_url, &body) {
        Ok(val) => val,
        Err(e) => {
            let msg = e.to_string();
            if is_permanent_refresh_failure(&msg) {
                // Clear dead tokens while preserving client_id + host_id so re-auth reuses registration.
                bundle.access_token.clear();
                bundle.refresh_token.clear();
                bundle.id_token.clear();
                bundle.expires_at = 0;
                bundle.earliest_refresh_at = 0;
                let _ = save_bundle(data_dir, &bundle);
                return Err(SiwcError::Exchange(format!(
                    "refresh_token rejected ({msg}); sign in to ChatGPT again"
                )));
            }
            return Err(e);
        }
    };
    apply_token_response(&mut bundle, &v).map_err(SiwcError::Other)?;
    if let Some(id_tok) = v["id_token"].as_str().filter(|s| !s.is_empty()) {
        bundle.id_token = id_tok.to_string();
    }
    save_bundle(data_dir, &bundle)?;
    load_stored(data_dir)
        .ok_or_else(|| SiwcError::Other("refreshed bundle missing access token".into()))
}

fn urlencoding(s: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("v", s)
        .finish()
        .trim_start_matches("v=")
        .to_string()
}

fn apply_token_response(bundle: &mut SiwcBundle, v: &serde_json::Value) -> Result<(), String> {
    let access = v["access_token"].as_str().unwrap_or_default();
    if access.is_empty() {
        return Err("token response had no access_token".into());
    }
    if let Some(granted_scope) = v["scope"].as_str() {
        if !granted_scope
            .split_whitespace()
            .any(|s| s == REQUIRED_DIRECT_SCOPE)
        {
            return Err(format!(
                "granted scope omitted '{REQUIRED_DIRECT_SCOPE}'; direct Responses access unavailable"
            ));
        }
    }
    bundle.access_token = access.to_string();
    if let Some(refresh) = v["refresh_token"].as_str().filter(|s| !s.is_empty()) {
        bundle.refresh_token = refresh.to_string();
    }
    let expires = v["expires_in"].as_u64().unwrap_or(3600) as i64;
    bundle.expires_at = chrono::Utc::now().timestamp() + expires;
    if let Some(earliest) = v["earliest_refresh_at"].as_i64() {
        bundle.earliest_refresh_at = earliest;
    }
    Ok(())
}

fn decode_id_token_claims(v: &serde_json::Value) -> Option<serde_json::Value> {
    let jwt = v["id_token"].as_str()?;
    let payload = jwt.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn validate_id_token_and_email(
    v: &serde_json::Value,
    expected_nonce: Option<&str>,
    expected_client_id: Option<&str>,
) -> Result<String, SiwcError> {
    let Some(claims) = decode_id_token_claims(v) else {
        return Ok(String::new());
    };
    if let Some(iss) = claims["iss"].as_str() {
        if iss.trim_end_matches('/') != "https://auth.openai.com" {
            return Err(SiwcError::Exchange(format!(
                "unexpected ID token iss: {iss}"
            )));
        }
    }
    if let Some(want_aud) = expected_client_id.filter(|s| !s.is_empty()) {
        if let Some(aud_str) = claims["aud"].as_str() {
            if aud_str != want_aud {
                return Err(SiwcError::Exchange(format!(
                    "ID token aud mismatch: expected {want_aud}, got {aud_str}"
                )));
            }
        } else if let Some(aud_arr) = claims["aud"].as_array() {
            if !aud_arr.iter().any(|x| x.as_str() == Some(want_aud)) {
                return Err(SiwcError::Exchange(format!(
                    "ID token aud array omitted {want_aud}"
                )));
            }
        }
    }
    if let Some(exp) = claims["exp"].as_i64() {
        let now = chrono::Utc::now().timestamp();
        if exp + 300 < now {
            return Err(SiwcError::Exchange("ID token expired".into()));
        }
    }
    if let (Some(want), Some(got)) = (expected_nonce, claims["nonce"].as_str()) {
        if want != got {
            return Err(SiwcError::Exchange("ID token nonce mismatch".into()));
        }
    }
    Ok(claims["email"].as_str().unwrap_or_default().to_string())
}

/// Runs the full browser sign-in: dynamic registration on first use, PKCE
/// code exchange, ID token verification, and model catalog fetch.
pub fn connect(data_dir: &Path) -> Result<Connected, SiwcError> {
    connect_with(data_dir, &|url| {
        crate::platform::shell::open_external(url).map_err(SiwcError::Other)
    })
}

/// [`connect`] with an injectable browser opener. The opener receives the
/// authorize URL unmodified (RC-1: the previous `cmd /C start` launcher cut
/// it at the first `&`, so OpenAI never saw redirect_uri/scope/PKCE).
pub fn connect_with(
    data_dir: &Path,
    open: &dyn Fn(&str) -> Result<(), SiwcError>,
) -> Result<Connected, SiwcError> {
    CANCEL_FLOW.store(false, Ordering::SeqCst);
    let mut bundle = load_bundle(data_dir).unwrap_or_default();
    let host_id = ensure_host_id(&mut bundle)?;
    save_bundle(data_dir, &bundle)?;

    let saved_client = (!bundle.client_id.is_empty()).then(|| bundle.client_id.clone());
    let pkce = pkce()?;
    let state = random_hex(16)?;
    let nonce = random_hex(16)?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();

    let client_id_for_url = saved_client
        .clone()
        .unwrap_or_else(|| DYNAMIC_CLIENT.into());
    let redirect_uri = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");
    let mut url = format!(
        "{}?client_id={}&response_type=code&redirect_uri={}&scope={}&resource={}&state={}&nonce={}&code_challenge_method=S256&code_challenge={}",
        AUTHORIZE_URL,
        urlencoding(&client_id_for_url),
        urlencoding(&redirect_uri),
        urlencoding(SCOPES),
        urlencoding(RESOURCE),
        urlencoding(&state),
        urlencoding(&nonce),
        urlencoding(&pkce.challenge),
    );
    if saved_client.is_none() {
        url.push_str(&format!(
            "&agent_name_hint={}&ext_agent_host_id={}",
            urlencoding(APP_NAME_HINT),
            urlencoding(&host_id),
        ));
    } else {
        if !bundle.email.is_empty() {
            url.push_str(&format!("&login_hint={}", urlencoding(&bundle.email)));
        }
        if !bundle.id_token.is_empty() {
            url.push_str(&format!("&id_token_hint={}", urlencoding(&bundle.id_token)));
        }
    }
    open(&url)?;

    let callback = wait_callback(listener, &state)?;
    let code = callback
        .query_pairs()
        .find(|(k, _)| k == "code")
        .map(|(_, v)| v.to_string())
        .ok_or(SiwcError::FlowCancelled)?;

    let cb_client = callback
        .query_pairs()
        .find(|(k, _)| k == "client_id")
        .map(|(_, v)| v.to_string());
    if let (Some(saved), Some(got)) = (&saved_client, &cb_client) {
        if got != saved {
            return Err(SiwcError::Exchange(format!(
                "callback client_id mismatch (expected {saved}, got {got})"
            )));
        }
    }
    let issued = cb_client.or(saved_client).ok_or_else(|| {
        SiwcError::Other("registration callback missing the issued client id".into())
    })?;
    if issued == DYNAMIC_CLIENT {
        return Err(SiwcError::Other(
            "registration callback returned the dynamic entrypoint as client id".into(),
        ));
    }

    let body = format!(
        "grant_type=authorization_code&client_id={}&code={}&code_verifier={}&redirect_uri={}&resource={}",
        urlencoding(&issued),
        urlencoding(&code),
        urlencoding(&pkce.verifier),
        urlencoding(&redirect_uri),
        urlencoding(RESOURCE),
    );
    let v = http_post_form(TOKEN_URL, &body)?;
    bundle.client_id = issued.clone();
    apply_token_response(&mut bundle, &v).map_err(SiwcError::Other)?;
    if let Some(id_tok) = v["id_token"].as_str().filter(|s| !s.is_empty()) {
        bundle.id_token = id_tok.to_string();
    }
    let email = validate_id_token_and_email(&v, Some(&nonce), Some(&issued))?;
    if !email.is_empty() {
        bundle.email = email.clone();
    }

    let models = fetch_models(&bundle.access_token)?;
    let chosen = models
        .first()
        .map(|m| m.slug.clone())
        .ok_or_else(|| SiwcError::Other("no list-visible model on this ChatGPT plan".into()))?;
    bundle.model = chosen.clone();
    save_bundle(data_dir, &bundle)?;

    Ok(Connected {
        email: bundle.email,
        model: chosen,
    })
}

/// Parses OpenAI's `/v1/models` response (`{"models": [...]}` with fallback
/// to `{"data": [...]}`), filtering out hidden models (`visibility == "hide"`).
pub fn parse_models_response(text: &str) -> Result<Vec<SiwcModel>, SiwcError> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| SiwcError::Other(format!("bad JSON: {e}")))?;
    let items = v["models"]
        .as_array()
        .or_else(|| v["data"].as_array())
        .into_iter()
        .flatten();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for m in items {
        let vis = m["visibility"].as_str();
        if vis == Some("hide") {
            continue;
        }
        if let Some(vis_val) = vis {
            if vis_val != "list" {
                continue;
            }
        } else if !v["models"].is_array() {
            continue;
        }
        let Some(slug) = m["slug"]
            .as_str()
            .or_else(|| m["id"].as_str())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if seen.insert(slug.to_string()) {
            let display_name = m["display_name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(slug)
                .to_string();
            out.push(SiwcModel {
                slug: slug.to_string(),
                display_name,
            });
        }
    }
    if out.is_empty() {
        return Err(SiwcError::Other(
            "no list-visible model on this ChatGPT plan".into(),
        ));
    }
    Ok(out)
}

pub fn fetch_models(access: &str) -> Result<Vec<SiwcModel>, SiwcError> {
    let config = ureq::config::Config::builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    crate::platform::netlog::record_url(MODELS_URL);
    let response = agent
        .get(MODELS_URL)
        .header("Authorization", &format!("Bearer {access}"))
        .call()
        .map_err(|e| SiwcError::Other(format!("model list failed: {e}")))?;
    let status = response.status().as_u16();
    let mut text = String::new();
    response
        .into_body()
        .into_reader()
        .read_to_string(&mut text)
        .map_err(SiwcError::Io)?;
    if !(200..300).contains(&status) {
        return Err(SiwcError::Other(format!(
            "model list failed ({})",
            extract_http_error(status, &text)
        )));
    }
    parse_models_response(&text)
}

/// Fetches the current list-visible ChatGPT plan models after refreshing tokens
/// if needed.
pub fn load_models(data_dir: &Path) -> Result<Vec<SiwcModel>, SiwcError> {
    let stored = ensure_fresh_access(data_dir)?;
    fetch_models(stored.access.expose_secret())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RC-1 regression: the opener must receive every authorize parameter.
    #[test]
    fn connect_with_passes_unmodified_authorize_url_to_opener() {
        let dir = tempfile::tempdir().unwrap();
        let seen = std::sync::Mutex::new(String::new());
        let err = connect_with(dir.path(), &|url| {
            *seen.lock().unwrap() = url.to_string();
            Err(SiwcError::Other("stop".into()))
        });
        assert!(err.is_err());
        let url = seen.lock().unwrap().clone();
        for needle in [
            "client_id=dynamic_agent_client",
            "&response_type=code",
            "&redirect_uri=http%3A%2F%2F127.0.0.1%3A",
            "%2Fauth%2Fcallback",
            "&scope=openid",
            "chatgpt.tokens.use.direct",
            "&resource=https%3A%2F%2Fapi.openai.com%2Fv1",
            "&code_challenge_method=S256",
            "&code_challenge=",
            "&agent_name_hint=cracktivity",
            "&ext_agent_host_id=urn%3Auuid%3A",
        ] {
            assert!(url.contains(needle), "missing {needle} in {url}");
        }
    }

    #[test]
    fn siwc_never_launches_the_browser_through_cmd() {
        let src = include_str!("siwc.rs");
        let banned = ["Command::new(\"", "cmd", "\")"].concat();
        assert!(!src.contains(&banned));
    }

    #[test]
    fn endpoints_are_openai_owned() {
        assert_eq!(
            Url::parse(AUTHORIZE_URL).unwrap().host_str(),
            Some("auth.openai.com")
        );
        assert_eq!(
            Url::parse(TOKEN_URL).unwrap().host_str(),
            Some("auth.openai.com")
        );
        assert_eq!(
            Url::parse(REVOKE_URL).unwrap().host_str(),
            Some("auth.openai.com")
        );
        assert_eq!(
            Url::parse(RESOURCE).unwrap().host_str(),
            Some("api.openai.com")
        );
    }

    #[test]
    fn scopes_request_plan_usage() {
        assert!(SCOPES.contains(REQUIRED_DIRECT_SCOPE));
        assert!(SCOPES.contains("offline_access"));
    }

    #[test]
    fn callback_path_is_loopback_relative() {
        assert!(CALLBACK_PATH.starts_with('/'));
        assert!(!CALLBACK_PATH.contains("localhost"));
    }

    #[test]
    fn uuid_v4_urn_format_is_rfc9562() {
        let u = generate_uuidv4_urn().unwrap();
        assert!(u.starts_with("urn:uuid:"));
        let raw = u.trim_start_matches("urn:uuid:");
        assert_eq!(raw.len(), 36);
        assert_eq!(raw.chars().nth(14), Some('4'));
        assert!(matches!(raw.chars().nth(19), Some('8' | '9' | 'a' | 'b')));
    }

    #[test]
    fn parse_models_handles_openai_models_array_and_filters_hidden() {
        let body = r#"{
            "models": [
                {"slug": "internal-hidden", "display_name": "Hidden", "visibility": "hide"},
                {"slug": "gpt-5.3-codex", "display_name": "GPT-5.3 Codex", "visibility": "list"},
                {"slug": "gpt-5.2", "visibility": "list"}
            ]
        }"#;
        let parsed = parse_models_response(body).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].slug, "gpt-5.3-codex");
        assert_eq!(parsed[0].display_name, "GPT-5.3 Codex");
        assert_eq!(parsed[1].slug, "gpt-5.2");
        assert_eq!(parsed[1].display_name, "gpt-5.2");
    }

    #[test]
    fn apply_token_response_requires_direct_scope_when_present() {
        let mut b = SiwcBundle::default();
        let bad = serde_json::json!({
            "access_token": "tok",
            "scope": "openid profile"
        });
        assert!(apply_token_response(&mut b, &bad).is_err());

        let ok = serde_json::json!({
            "access_token": "tok2",
            "refresh_token": "ref2",
            "expires_in": 3600,
            "earliest_refresh_at": 9999999999i64,
            "scope": SCOPES
        });
        apply_token_response(&mut b, &ok).unwrap();
        assert_eq!(b.access_token, "tok2");
        assert_eq!(b.refresh_token, "ref2");
        assert_eq!(b.earliest_refresh_at, 9_999_999_999);
    }

    #[test]
    fn dpapi_bundle_round_trip_and_disconnect_preserves_registration() {
        let dir =
            std::env::temp_dir().join(format!("cracktivity-siwc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let b = SiwcBundle {
            host_id: generate_uuidv4_urn().unwrap(),
            client_id: "oaiapp_test123".into(),
            access_token: "a".repeat(3200), // exceeds Win32 2560B CredWrite limit
            refresh_token: "r".repeat(3200),
            id_token: String::new(),
            email: "user@example.com".into(),
            model: "gpt-5.2".into(),
            expires_at: chrono::Utc::now().timestamp() + 3600,
            earliest_refresh_at: 0,
        };
        save_bundle(&dir, &b).unwrap();
        let stored = load_stored(&dir).unwrap();
        assert_eq!(stored.email, "user@example.com");
        assert_eq!(stored.model, "gpt-5.2");
        assert_eq!(stored.access.expose_secret().len(), 3200);

        disconnect(&dir);
        assert!(load_stored(&dir).is_none());
        let after = load_bundle(&dir).unwrap();
        assert_eq!(after.client_id, "oaiapp_test123");
        assert_eq!(after.host_id, b.host_id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_id_token_checks_aud_exp_nonce_and_iss() {
        let now = chrono::Utc::now().timestamp();
        let make_jwt = |claims: serde_json::Value| {
            let payload =
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims.to_string());
            serde_json::json!({ "id_token": format!("hdr.{payload}.sig") })
        };
        let valid = make_jwt(serde_json::json!({
            "iss": "https://auth.openai.com",
            "aud": "oaiapp_1",
            "nonce": "n1",
            "exp": now + 600,
            "email": "u@openai.com"
        }));
        assert_eq!(
            validate_id_token_and_email(&valid, Some("n1"), Some("oaiapp_1")).unwrap(),
            "u@openai.com"
        );
        // Wrong aud rejected
        assert!(validate_id_token_and_email(&valid, Some("n1"), Some("oaiapp_other")).is_err());
        // Expired exp rejected
        let expired = make_jwt(serde_json::json!({
            "iss": "https://auth.openai.com",
            "aud": "oaiapp_1",
            "exp": now - 900,
        }));
        assert!(validate_id_token_and_email(&expired, None, Some("oaiapp_1")).is_err());
    }

    #[test]
    fn extract_http_error_reads_detail_json() {
        let msg = extract_http_error(403, r#"{"detail":"Subscription sharing disabled"}"#);
        assert!(msg.contains("403") && msg.contains("Subscription sharing disabled"));
    }

    #[test]
    fn connect_rejects_mismatched_callback_client_id_and_honors_cancel() {
        let dir = tempfile::tempdir().unwrap();
        let saved = SiwcBundle {
            host_id: generate_uuidv4_urn().unwrap(),
            client_id: "oaiapp_saved".into(),
            email: "me@example.com".into(),
            id_token: "prior.id.token".into(),
            ..Default::default()
        };
        save_bundle(dir.path(), &saved).unwrap();

        // Test re-auth query parameters + callback client_id mismatch
        let err = connect_with(dir.path(), &|auth_url| {
            assert!(
                auth_url.contains("login_hint=me%40example.com"),
                "{auth_url}"
            );
            assert!(
                auth_url.contains("id_token_hint=prior.id.token"),
                "{auth_url}"
            );
            let parsed = Url::parse(auth_url).unwrap();
            let state = parsed
                .query_pairs()
                .find(|(k, _)| k == "state")
                .unwrap()
                .1
                .to_string();
            let redirect = parsed
                .query_pairs()
                .find(|(k, _)| k == "redirect_uri")
                .unwrap()
                .1
                .to_string();
            let r_url = Url::parse(&redirect).unwrap();
            let port = r_url.port().unwrap();
            let cb_req = format!(
                "GET {CALLBACK_PATH}?code=c1&state={state}&client_id=oaiapp_rogue HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
            );
            std::thread::spawn(move || {
                if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", port)) {
                    let _ = stream.write_all(cb_req.as_bytes());
                }
            });
            Ok(())
        });
        assert!(err.unwrap_err().to_string().contains("mismatch"));

        // Cancellation stops wait cleanly
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let cancel = AtomicBool::new(true);
        let res = wait_callback_with_cancel(listener, "st", Duration::from_secs(5), Some(&cancel));
        assert!(matches!(res, Err(SiwcError::FlowCancelled)));
    }

    #[test]
    fn refresh_failure_clears_tokens_but_keeps_registration() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let body =
                    r#"{"error":"invalid_grant","error_description":"Refresh token revoked"}"#;
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
                let _ = s.flush();
                let _ = s.shutdown(std::net::Shutdown::Write);
                let _ = s.read(&mut buf);
            }
        });
        let b = SiwcBundle {
            host_id: generate_uuidv4_urn().unwrap(),
            client_id: "oaiapp_keep".into(),
            access_token: "expired_acc".into(),
            refresh_token: "bad_ref".into(),
            id_token: "old_id".into(),
            email: "u@example.com".into(),
            model: "gpt-5.2".into(),
            expires_at: 1,
            earliest_refresh_at: 0,
        };
        save_bundle(dir.path(), &b).unwrap();
        let url = format!("http://127.0.0.1:{port}/token");
        let err = ensure_fresh_access_at(dir.path(), &url)
            .err()
            .expect("expected error on 400 invalid_grant")
            .to_string();
        assert!(
            err.contains("Refresh token revoked") || err.contains("invalid_grant"),
            "{err}"
        );
        assert!(load_stored(dir.path()).is_none());
        let persisted = load_bundle(dir.path()).unwrap();
        assert_eq!(persisted.client_id, "oaiapp_keep");
        assert_eq!(persisted.host_id, b.host_id);
        assert!(persisted.access_token.is_empty());
        assert!(persisted.refresh_token.is_empty());
    }
}
