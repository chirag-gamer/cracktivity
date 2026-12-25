//! App wiring (Phase 3): shared state, the IPC command surface the Fluent UI
//! hydrates from (offline-first, FR-8), and the background sync driver that
//! owns the blocking IMAP transports on a dedicated OS thread (spec §4).
//!
//! Concurrency model: `Store` (rusqlite `Connection`) is `Send`/`!Sync`, so
//! it lives in an `Arc<Mutex<_>>` shared by commands and the driver. Commands
//! are `async fn` (they run on the async runtime, never the UI thread) and
//! hold the lock only for plain SQLite work — no `.await` under a guard.

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use secrecy::{ExposeSecret, SecretString};
use tauri::{AppHandle, Emitter, State};
use url::Url;

use crate::mail::actions as mail_actions;
use crate::mail::imap::{ImapAuth, ImapTransport};
use crate::mail::sync::{self, SyncOptions};
use crate::mail::transport::MailTransport as _;
use crate::platform::providers;
use crate::store::queries::{self, ImportanceFilter, Scope};
use crate::store::{Store, StoreError};

/// Steady-state poll cadence (spec §4.4: 90 s for the no-IDLE fallback —
/// io-imap's `idle_once` is a documented NOOP poll, D-019).
const POLL_INTERVAL: Duration = Duration::from_secs(90);

// ------------------------------------------------------------------- state

/// Driver-visible account status (FR-5 connection state).
#[derive(Debug, Clone, serde::Serialize, PartialEq)]
pub struct AccountStatus {
    pub account_id: i64,
    /// connecting | syncing | ok | offline | auth_failed
    pub state: String,
    pub error: Option<String>,
    /// network | auth | config | protocol (B-6)
    pub kind: Option<String>,
    /// Unix ms of the last successful sync (B-6)
    pub last_ok_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorKind {
    Network,
    Auth,
    Config,
    Protocol,
}

impl ErrorKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Auth => "auth",
            Self::Config => "config",
            Self::Protocol => "protocol",
        }
    }
}

#[derive(Debug)]
pub enum DriverMsg {
    /// Server-first user action on one message (run even between polls).
    Action(MessageAction),
    /// Wake one account for an immediate sync cycle.
    SyncNow(i64),
    /// Bulk-archives every inbox message from one sender (FR-14). The reply
    /// carries the undo references for the session's Undo.
    BulkArchive {
        sender: String,
        reply: mpsc::Sender<Result<Vec<mail_actions::ArchivedRef>, String>>,
    },
    /// Sends a queued draft over SMTP (FR-18) on the driver thread; the reply
    /// reports success or the reason (the outbox row keeps the error too).
    SendDraft {
        draft_id: i64,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Triggers on-demand header sync for an arbitrary non-special IMAP folder/label (D-2).
    SyncCustomFolder { account_id: i64, mailbox: String },
}

#[derive(Debug, Clone)]
pub enum MessageAction {
    MarkRead {
        message_id: i64,
        read: bool,
    },
    SetStarred {
        message_id: i64,
        starred: bool,
    },
    Archive {
        message_id: i64,
    },
    Trash {
        message_id: i64,
    },
    ReportSpam {
        message_id: i64,
    },
    MoveToFolder {
        message_id: i64,
        folder_name: String,
    },
    /// Reverses one bulk-archive entry (FR-14 Undo): server MOVE back.
    RestoreArchived {
        account_id: i64,
        from_folder: String,
        uid: u32,
        to_folder: String,
    },
}

/// Everything the driver thread needs; produced together with [`AppState`].
/// The store here is a **second connection**: WAL allows the driver's
/// network-bound sync loop and the command layer's short queries to run
/// concurrently — the command-side mutex is never held across I/O
/// (FR-6: the list stays usable during backfill; review-pass D-028).
pub struct DriverChannels {
    pub tx: mpsc::Sender<DriverMsg>,
    pub rx: mpsc::Receiver<DriverMsg>,
    pub store: Store,
    pub statuses: Arc<Mutex<HashMap<i64, AccountStatus>>>,
    pub idle_active: Arc<Mutex<std::collections::HashSet<i64>>>,
}

#[derive(Clone)]
pub struct AppState {
    store: Arc<Mutex<Store>>,
    tx: mpsc::Sender<DriverMsg>,
    statuses: Arc<Mutex<HashMap<i64, AccountStatus>>>,
    idle_active: Arc<Mutex<std::collections::HashSet<i64>>>,
    /// Loopback image-fetch proxy for allowed remote images (spec §8.5).
    /// `None` only if the listener could not bind — renders then fall back
    /// to direct https loads with the honest-IP caveat.
    proxy: Option<Arc<crate::render::proxy::ImageProxy>>,
    /// AI runtime (models, sidecar) behind its own lock so a running
    /// summarize/draft task does not block store queries (FR-21/22).
    ai: Arc<Mutex<crate::ai::AiState>>,
    /// The app data dir (D-006 split) — storage-usage diagnostics input.
    data_dir: std::path::PathBuf,
}

impl AppState {
    /// Opens the encrypted store in `app_data_dir` (`profile/` inside it per
    /// D-006; models live beside it in `models/`). The caller spawns
    /// [`driver_loop`] with the returned channels (it needs the AppHandle,
    /// which does not exist yet at store-open time).
    pub fn new(app_data_dir: &std::path::Path) -> Result<(AppState, DriverChannels), StoreError> {
        let profile_dir = app_data_dir.join("profile");
        let store = Arc::new(Mutex::new(Store::open(
            &profile_dir,
            crate::store::dek::DEFAULT_DEK_TARGET,
        )?));
        // Dedicated connection for the driver (see DriverChannels).
        let driver_store = Store::open(&profile_dir, crate::store::dek::DEFAULT_DEK_TARGET)?;
        let (tx, rx) = mpsc::channel::<DriverMsg>();
        let statuses = Arc::new(Mutex::new(HashMap::new()));
        let idle_active = Arc::new(Mutex::new(std::collections::HashSet::new()));
        let proxy = crate::render::proxy::start()
            .map(Arc::new)
            .map_err(StoreError::Io)?;
        Ok((
            AppState {
                store: store.clone(),
                tx: tx.clone(),
                statuses: statuses.clone(),
                idle_active: idle_active.clone(),
                proxy: Some(proxy),
                ai: Arc::new(Mutex::new(crate::ai::AiState::new(
                    app_data_dir,
                    &app_data_dir.join("resources-fallback"),
                ))),
                data_dir: app_data_dir.to_path_buf(),
            },
            DriverChannels {
                tx,
                rx,
                store: driver_store,
                statuses,
                idle_active,
            },
        ))
    }

    /// Points the AI runtime at the app's real resource dir (called from
    /// setup once the AppHandle exists).
    pub fn set_ai_resource_dir(&self, resource_dir: &std::path::Path) {
        if let Ok(mut ai) = self.ai.lock() {
            ai.resource_dir = resource_dir.to_path_buf();
        }
    }

    /// AI state handle (commands run blocking inference on it off-runtime).
    pub fn ai_ref(&self) -> &Arc<Mutex<crate::ai::AiState>> {
        &self.ai
    }

    /// Test constructor: state over an existing store, no driver thread.
    #[cfg(test)]
    pub fn with_store(store: Store) -> AppState {
        let (tx, _rx) = mpsc::channel();
        let proxy = crate::render::proxy::start().ok().map(Arc::new);
        let dir = std::env::temp_dir();
        AppState {
            store: Arc::new(Mutex::new(store)),
            tx,
            statuses: Arc::new(Mutex::new(HashMap::new())),
            idle_active: Arc::new(Mutex::new(std::collections::HashSet::new())),
            proxy,
            ai: Arc::new(Mutex::new(crate::ai::AiState::new(&dir, &dir))),
            data_dir: dir.clone(),
        }
    }

    /// A dead driver thread must not wedge commands; ignore send errors.
    fn send(&self, msg: DriverMsg) {
        let _ = self.tx.send(msg);
    }

    /// Shared store handle for setup-time work (e.g. the e2e seed).
    pub fn store_ref(&self) -> &Arc<Mutex<Store>> {
        &self.store
    }

    pub fn driver_tx(&self) -> mpsc::Sender<DriverMsg> {
        self.tx.clone()
    }

    pub fn profile_dir(&self) -> std::path::PathBuf {
        self.data_dir.join("profile")
    }
}

// ------------------------------------------------------------------ driver

#[derive(Debug, Clone)]
pub(crate) struct AccountRow {
    pub(crate) id: i64,
    pub(crate) provider: String,
    pub(crate) email: String,
    pub(crate) auth_type: String,
    pub(crate) credential_ref: String,
    pub(crate) imap_host: Option<String>,
    pub(crate) imap_port: Option<u16>,
    pub(crate) imap_tls: Option<String>,
    pub(crate) smtp_host: Option<String>,
    pub(crate) smtp_port: Option<u16>,
    #[allow(dead_code)]
    pub(crate) smtp_username: Option<String>,
}

const ACCOUNT_COLS: &str =
    "id, provider, email, auth_type, credential_ref, imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_username";

fn map_account_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AccountRow> {
    Ok(AccountRow {
        id: r.get(0)?,
        provider: r.get(1)?,
        email: r.get(2)?,
        auth_type: r.get(3)?,
        credential_ref: r.get(4)?,
        imap_host: r.get(5)?,
        imap_port: r.get(6)?,
        imap_tls: r.get(7)?,
        smtp_host: r.get(8)?,
        smtp_port: r.get(9)?,
        smtp_username: r.get(10)?,
    })
}

fn enabled_accounts(conn: &rusqlite::Connection) -> Vec<AccountRow> {
    let Ok(mut stmt) = conn.prepare(&format!(
        "SELECT {ACCOUNT_COLS} FROM accounts WHERE enabled = 1 ORDER BY ord, id"
    )) else {
        return Vec::new();
    };
    stmt.query_map([], map_account_row)
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

fn account_of_message(conn: &rusqlite::Connection, message_id: i64) -> Option<AccountRow> {
    let account_id = queries::message_address(conn, message_id).ok()??.account_id;
    conn.query_row(
        &format!("SELECT {ACCOUNT_COLS} FROM accounts WHERE id = ?1"),
        [account_id],
        map_account_row,
    )
    .ok()
}

fn set_status(
    statuses: &Arc<Mutex<HashMap<i64, AccountStatus>>>,
    app: Option<&AppHandle>,
    account_id: i64,
    state: &str,
    error: Option<String>,
    kind: Option<ErrorKind>,
) {
    let st = if let Ok(mut map) = statuses.lock() {
        let prev_ok = map.get(&account_id).and_then(|s| s.last_ok_at);
        let last_ok_at = if state == "ok" {
            Some(dao::now_ms())
        } else {
            prev_ok
        };
        let st = AccountStatus {
            account_id,
            state: state.into(),
            error,
            kind: kind.map(|k| k.as_str().to_string()),
            last_ok_at,
        };
        map.insert(account_id, st.clone());
        st
    } else {
        AccountStatus {
            account_id,
            state: state.into(),
            error,
            kind: kind.map(|k| k.as_str().to_string()),
            last_ok_at: (state == "ok").then(dao::now_ms),
        }
    };
    if let Some(app) = app {
        let _ = app.emit("account-status", &st);
    }
}

/// Validates stored account endpoints before opening a socket (RC-9 / B-6).
pub(crate) fn validate_account_config(
    provider: &str,
    imap_host: Option<&str>,
    imap_port: Option<u16>,
) -> Result<(String, u16), (ErrorKind, String)> {
    if let Some(preset) = providers::ALL.iter().find(|p| p.id == provider) {
        if !preset.imap_host.is_empty() {
            return Ok((preset.imap_host.into(), preset.imap_port));
        }
    }
    let host = imap_host
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .ok_or_else(|| {
            (
                ErrorKind::Config,
                "manual account is missing its IMAP host".to_string(),
            )
        })?;
    if host.to_ascii_lowercase().starts_with("smtp.") {
        return Err((
            ErrorKind::Config,
            format!("IMAP host '{host}' looks like an SMTP server. Edit or remove this account."),
        ));
    }
    if url::Host::parse(host).is_err() {
        return Err((
            ErrorKind::Config,
            format!("IMAP host '{host}' is not a valid hostname."),
        ));
    }
    Ok((host.to_string(), imap_port.unwrap_or(993)))
}

/// Resolves host/port: preset providers carry verified constants; manual
/// accounts read their stored values (FR-1).
#[cfg(test)]
fn endpoint_of(acc: &AccountRow) -> Result<(String, u16), String> {
    validate_account_config(&acc.provider, acc.imap_host.as_deref(), acc.imap_port)
        .map_err(|(_, msg)| msg)
}

pub(crate) fn classify_connect_error(err: &str) -> ErrorKind {
    let lower = err.to_ascii_lowercase();
    if lower.contains("looks like an smtp server")
        || lower.contains("not a valid hostname")
        || lower.contains("missing its imap host")
        || lower.contains("bad imap endpoint")
    {
        ErrorKind::Config
    } else if lower.contains("auth")
        || lower.contains("token")
        || lower.contains("credential")
        || lower.contains("invalid_grant")
        || lower.contains("expired or revoked")
        || lower.contains("login")
    {
        ErrorKind::Auth
    } else if lower.contains("protocol") {
        ErrorKind::Protocol
    } else {
        ErrorKind::Network
    }
}

fn imap_scheme(tls_mode: Option<&str>, port: u16) -> &'static str {
    match tls_mode.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("starttls") => "imap",
        Some("imaps") | Some("tls") => "imaps",
        _ if port == 143 => "imap",
        _ => "imaps",
    }
}

fn refresh_oauth_access_typed(
    acc: &AccountRow,
    raw_secret: &str,
) -> Result<SecretString, (ErrorKind, String)> {
    let (tokens, rotated) = crate::platform::oauth::refresh_for_provider(&acc.provider, raw_secret)
        .map_err(|e| {
            let kind = if e.is_reauth_required()
                || matches!(e, crate::platform::oauth::OAuthError::ClientIdMissing)
            {
                ErrorKind::Auth
            } else {
                ErrorKind::Network
            };
            (kind, format!("token refresh failed: {e}"))
        })?;
    if let Some(new_secret) = rotated {
        let target = if acc.credential_ref.is_empty() {
            providers::refresh_token_target(acc.id)
        } else {
            acc.credential_ref.clone()
        };
        providers::set_account_secret(&target, &new_secret).map_err(|e| {
            (
                ErrorKind::Auth,
                format!("rotated refresh token could not be stored: {e}"),
            )
        })?;
    }
    Ok(tokens.access_token)
}

fn refresh_oauth_access(acc: &AccountRow, raw_secret: &str) -> Result<SecretString, String> {
    refresh_oauth_access_typed(acc, raw_secret).map_err(|(_, msg)| msg)
}

pub(crate) fn build_imap_creds(acc: &AccountRow) -> Result<(Url, ImapAuth), (ErrorKind, String)> {
    let (host, port) =
        validate_account_config(&acc.provider, acc.imap_host.as_deref(), acc.imap_port)?;
    let scheme = imap_scheme(acc.imap_tls.as_deref(), port);
    let url: Url = format!("{scheme}://{host}:{port}").parse().map_err(|e| {
        (
            ErrorKind::Config,
            format!("bad IMAP endpoint {host}:{port}: {e}"),
        )
    })?;
    let auth = match acc.auth_type.as_str() {
        "app_password" => {
            let secret = providers::get_account_secret(&acc.credential_ref)
                .map_err(|e| (ErrorKind::Auth, format!("credential read failed: {e}")))?;
            let clean = providers::normalize_app_password(&acc.provider, &secret);
            ImapAuth::Plain {
                user: acc.email.clone(),
                password: SecretString::from(clean),
            }
        }
        "oauth" => {
            let secret = providers::get_account_secret(&acc.credential_ref)
                .map_err(|e| (ErrorKind::Auth, format!("credential read failed: {e}")))?;
            let token = refresh_oauth_access_typed(acc, &secret)?;
            ImapAuth::Xoauth2 {
                user: acc.email.clone(),
                token,
            }
        }
        other => return Err((ErrorKind::Config, format!("unknown auth type {other}"))),
    };
    crate::platform::netlog::record(&host);
    Ok((url, auth))
}

fn connect(acc: &AccountRow) -> Result<ImapTransport, (ErrorKind, String)> {
    let (url, auth) = build_imap_creds(acc)?;
    ImapTransport::connect(&url, auth)
        .map(|(t, _caps)| t)
        .map_err(|e| {
            let kind = match &e {
                crate::mail::transport::TransportError::Auth(_) => ErrorKind::Auth,
                crate::mail::transport::TransportError::Protocol(_) => ErrorKind::Protocol,
                crate::mail::transport::TransportError::Disconnected(_) => ErrorKind::Network,
            };
            (kind, e.to_string())
        })
}

/// One full cycle for an account: connect if needed, sync INBOX, prefetch
/// bodies. Transport-level failures drop the connection (reconnect next
/// cycle with backoff, spec §11) and set FR-5 state.
fn sync_cycle(
    app: Option<&AppHandle>,
    store: &Store,
    statuses: &Arc<Mutex<HashMap<i64, AccountStatus>>>,
    driver_tx: &mpsc::Sender<DriverMsg>,
    acc: &AccountRow,
    transport: &mut Option<ImapTransport>,
) -> bool {
    if transport.is_none() {
        set_status(statuses, app, acc.id, "connecting", None, None);
        match connect(acc) {
            Ok(t) => *transport = Some(t),
            Err((kind, e)) => {
                let _ = dao::set_account_error_kind(store.conn(), acc.id, Some(kind.as_str()));
                set_status(
                    statuses,
                    app,
                    acc.id,
                    if kind == ErrorKind::Auth {
                        "auth_failed"
                    } else {
                        "offline"
                    },
                    Some(e),
                    Some(kind),
                );
                return false;
            }
        }
    }
    set_status(statuses, app, acc.id, "syncing", None, None);
    let result = match transport.as_mut() {
        Some(t) => {
            use crate::mail::transport::SpecialRole;
            sync::sync_folder_with_role(
                t,
                store,
                acc.id,
                "INBOX",
                Some(SpecialRole::Inbox),
                &SyncOptions::default(),
            )
            .map(|inbox_outcome| {
                if !inbox_outcome.new_unread_inbox_ids.is_empty() {
                    if let Some(app_handle) = app {
                        crate::platform::notify::notify_new_inbox(
                            app_handle,
                            store.conn(),
                            driver_tx,
                            acc.id,
                            &inbox_outcome.new_unread_inbox_ids,
                        );
                    }
                }
                let folders = match t.list_folders() {
                    Ok(f) => f,
                    Err(e) => {
                        crate::platform::applog::record(
                            "warn",
                            format!("sync skipped folder list for {}: {e}", acc.email),
                        );
                        Vec::new()
                    }
                };
                let special_opts = SyncOptions::default();
                // Sync special-use mailboxes in priority order so Sent,
                // Drafts, Archive/All Mail, Spam, and Trash stay populated
                // without stalling INBOX readiness. Optional folder failures
                // warn only and never mark the account offline (B-6).
                let role_order = [
                    SpecialRole::Sent,
                    SpecialRole::Drafts,
                    SpecialRole::Archive,
                    SpecialRole::All,
                    SpecialRole::Junk,
                    SpecialRole::Trash,
                ];
                let mut synced_names = std::collections::HashSet::new();
                synced_names.insert("INBOX".to_ascii_lowercase());
                for want_role in role_order {
                    for folder in folders.iter().filter(|f| f.role == Some(want_role)) {
                        if !synced_names.insert(folder.name.to_ascii_lowercase()) {
                            continue;
                        }
                        match sync::sync_folder_with_role(
                            t,
                            store,
                            acc.id,
                            &folder.name,
                            folder.role,
                            &special_opts,
                        ) {
                            Ok(_) => {
                                if matches!(
                                    want_role,
                                    SpecialRole::Sent
                                        | SpecialRole::Drafts
                                        | SpecialRole::Archive
                                        | SpecialRole::All
                                ) {
                                    if let Ok(Some(f)) = dao::folder_state_by_name(
                                        store.conn(),
                                        acc.id,
                                        &folder.name,
                                    ) {
                                        if let Err(e) = sync::fetch_missing_bodies(
                                            t,
                                            store,
                                            &folder.name,
                                            f.id,
                                            25,
                                        ) {
                                            crate::platform::applog::record(
                                                "warn",
                                                format!(
                                                    "body prefetch skipped for {} ({}): {e}",
                                                    acc.email, folder.name
                                                ),
                                            );
                                        }
                                    }
                                }
                            }
                            Err(e) => {
                                crate::platform::applog::record(
                                    "warn",
                                    format!(
                                        "sync skipped optional folder {} for {}: {e}",
                                        folder.name, acc.email
                                    ),
                                );
                            }
                        }
                    }
                }
                // Restore INBOX selection before prefetching INBOX bodies;
                // preview prefetch failures must not flip connection status (B-6).
                if let Err(e) = t.select("INBOX") {
                    crate::platform::applog::record(
                        "warn",
                        format!("prefetch INBOX select skipped for {}: {e}", acc.email),
                    );
                } else if let Ok(Some(f)) = dao::folder_state_by_name(store.conn(), acc.id, "INBOX")
                {
                    if let Err(e) = sync::fetch_missing_bodies(
                        t,
                        store,
                        "INBOX",
                        f.id,
                        sync::BODY_PREFETCH_LIMIT,
                    ) {
                        crate::platform::applog::record(
                            "warn",
                            format!("body prefetch skipped for {}: {e}", acc.email),
                        );
                    }
                }
            })
        }
        None => return false,
    };
    match result {
        Ok(()) => {
            let _ = dao::set_account_error_kind(store.conn(), acc.id, None);
            set_status(statuses, app, acc.id, "ok", None, None);
            if let Some(app) = app {
                let _ = app.emit("store-changed", ());
            }
            true
        }
        Err(e) => {
            let (kind, state) = match &e {
                sync::SyncError::Transport(crate::mail::transport::TransportError::Auth(_)) => {
                    *transport = None;
                    (ErrorKind::Auth, "auth_failed")
                }
                sync::SyncError::Transport(
                    crate::mail::transport::TransportError::Disconnected(_),
                ) => {
                    *transport = None;
                    (ErrorKind::Network, "offline")
                }
                sync::SyncError::Transport(crate::mail::transport::TransportError::Protocol(_)) => {
                    (ErrorKind::Protocol, "offline")
                }
                _ => (classify_connect_error(&e.to_string()), "offline"),
            };
            let _ = dao::set_account_error_kind(store.conn(), acc.id, Some(kind.as_str()));
            set_status(
                statuses,
                app,
                acc.id,
                state,
                Some(e.to_string()),
                Some(kind),
            );
            false
        }
    }
}

/// Runs a user action against the account's transport (server first, then
/// the local mirror inside `mail::actions`).
fn run_action(
    app: Option<&AppHandle>,
    store: &Store,
    statuses: &Arc<Mutex<HashMap<i64, AccountStatus>>>,
    acc: &AccountRow,
    transport: &mut Option<ImapTransport>,
    action: MessageAction,
) {
    if transport.is_none() {
        set_status(statuses, app, acc.id, "connecting", None, None);
        match connect(acc) {
            Ok(t) => *transport = Some(t),
            Err((kind, e)) => {
                set_status(
                    statuses,
                    app,
                    acc.id,
                    if kind == ErrorKind::Auth {
                        "auth_failed"
                    } else {
                        "offline"
                    },
                    Some(e),
                    Some(kind),
                );
                if let Some(app) = app {
                    let _ = app.emit("action-failed", format!("{action:?}"));
                }
                return;
            }
        }
    }
    let Some(t) = transport.as_mut() else { return };
    let result: Result<(), mail_actions::ActionError> = match action {
        MessageAction::MarkRead { message_id, read } => {
            mail_actions::mark_read(t, store, message_id, read)
        }
        MessageAction::SetStarred {
            message_id,
            starred,
        } => mail_actions::set_starred(t, store, message_id, starred),
        MessageAction::Archive { message_id } => {
            // The single-archive path discards the undo ref; bulk undo is the
            // only consumer (FR-14).
            mail_actions::archive(t, store, message_id).map(|_| ())
        }
        MessageAction::Trash { message_id } => mail_actions::move_to_role(
            t,
            store,
            message_id,
            crate::mail::transport::SpecialRole::Trash,
        ),
        MessageAction::ReportSpam { message_id } => mail_actions::move_to_role(
            t,
            store,
            message_id,
            crate::mail::transport::SpecialRole::Junk,
        ),
        MessageAction::MoveToFolder {
            message_id,
            folder_name,
        } => mail_actions::move_to_folder(t, store, message_id, &folder_name),
        MessageAction::RestoreArchived {
            account_id: _,
            from_folder,
            uid,
            to_folder,
        } => mail_actions::restore_archived(t, &from_folder, uid, &to_folder),
    };
    match result {
        Ok(()) => {
            set_status(statuses, app, acc.id, "ok", None, None);
            if let Some(app) = app {
                let _ = app.emit("store-changed", ());
            }
        }
        Err(e) => {
            if let Some(app) = app {
                let _ = app.emit("action-failed", format!("{e}"));
            }
            let kind = classify_connect_error(&e.to_string());
            set_status(
                statuses,
                app,
                acc.id,
                if kind == ErrorKind::Auth {
                    "auth_failed"
                } else {
                    "offline"
                },
                Some(e.to_string()),
                Some(kind),
            );
        }
    }
}

/// Bulk-archives every inbox message from `sender` (FR-14); returns the
/// undo references the session keeps for Undo. A failure mid-way aborts —
/// already-archived messages stay archived (still undoable, refs returned
/// only on success).
fn bulk_archive(
    store: &Store,
    transports: &mut HashMap<i64, Option<ImapTransport>>,
    sender: &str,
) -> Result<Vec<mail_actions::ArchivedRef>, String> {
    let ids = queries::sender_message_ids(store.conn(), sender).map_err(|e| e.to_string())?;
    let mut refs = Vec::new();
    for id in ids {
        let acc = account_of_message(store.conn(), id).ok_or("message vanished")?;
        let transport = transports.entry(acc.id).or_insert(None);
        if transport.is_none() {
            *transport = Some(connect(&acc).map_err(|(_, msg)| msg)?);
        }
        let t = transport.as_mut().expect("just connected");
        refs.push(mail_actions::archive(t, store, id).map_err(|e| e.to_string())?);
    }
    Ok(refs)
}

/// Runs the queued send for one draft (FR-18) on the driver thread: status
/// transitions happen here so a killed driver never leaves a phantom
/// `sending` row without a terminal state on retry.
fn send_draft_via_driver(
    store: &Store,
    accounts: &[AccountRow],
    transports: &mut HashMap<i64, Option<ImapTransport>>,
    draft_id: i64,
) -> Result<(), String> {
    let fail = |store: &Store, msg: String| -> String {
        let _ = dao::set_draft_status(store.conn(), draft_id, "failed", Some(&msg));
        msg
    };
    let account_id: i64 = store
        .conn()
        .query_row(
            "SELECT account_id FROM drafts WHERE id = ?1",
            [draft_id],
            |r| r.get(0),
        )
        .map_err(|_| format!("draft {draft_id} vanished"))?;
    let acc = accounts
        .iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| fail(store, "account is disabled".into()))?;
    if let Err(e) = dao::set_draft_status(store.conn(), draft_id, "sending", None) {
        return Err(e.to_string());
    }
    let transport = transports.entry(acc.id).or_insert(None);
    if transport.is_none() {
        *transport = Some(connect(acc).map_err(|(_, msg)| fail(store, msg))?);
    }
    let secret = providers::get_account_secret(&acc.credential_ref)
        .map_err(|e| fail(store, format!("credential read failed: {e}")))?;
    let (smtp_secret, is_oauth) = if acc.auth_type == "oauth" {
        let access = refresh_oauth_access(acc, &secret).map_err(|e| fail(store, e))?;
        (access, true)
    } else {
        (
            SecretString::from(providers::normalize_app_password(&acc.provider, &secret)),
            false,
        )
    };
    let smtp_auth = if is_oauth {
        crate::mail::smtp::SmtpAuth::Xoauth2(smtp_secret.expose_secret())
    } else {
        crate::mail::smtp::SmtpAuth::Password(smtp_secret.expose_secret())
    };
    crate::mail::smtp::send_draft(
        transport.as_mut().expect("just connected"),
        store,
        draft_id,
        smtp_auth,
    )
    .map_err(|e| fail(store, e.to_string()))
}
/// Returns when the command side drops (app teardown) — process exit is
/// owned by tauri; this thread never races it with `process::exit`.
/// `app` is `None` in unit tests.
/// The driver thread body: blocking IMAP + SQLite, woken by channel.
/// Returns when the command side drops (app teardown) — process exit is
/// owned by tauri; this thread never races it with `process::exit`.
/// `app` is `None` in unit tests.
pub fn driver_loop(ch: DriverChannels, app: Option<AppHandle>) {
    let DriverChannels {
        tx: driver_tx,
        rx,
        store,
        statuses,
        idle_active,
    } = ch;
    let app = app.as_ref();
    let mut transports: HashMap<i64, Option<ImapTransport>> = HashMap::new();
    let mut idle_handles: HashMap<i64, crate::mail::idle::IdleHandle> = HashMap::new();
    let mut next_due: HashMap<i64, Instant> = HashMap::new();
    let mut failures: HashMap<i64, u32> = HashMap::new();

    loop {
        let accounts = enabled_accounts(store.conn());
        {
            let active_ids: std::collections::HashSet<i64> =
                accounts.iter().map(|a| a.id).collect();
            if let Ok(mut map) = statuses.lock() {
                map.retain(|id, _| active_ids.contains(id));
            }
            transports.retain(|id, _| active_ids.contains(id));
            idle_handles.retain(|id, _| active_ids.contains(id));
            next_due.retain(|id, _| active_ids.contains(id));
            failures.retain(|id, _| active_ids.contains(id));
        }
        let now = Instant::now();
        let due: Vec<AccountRow> = accounts
            .iter()
            .filter(|a| next_due.get(&a.id).is_none_or(|t| *t <= now))
            .cloned()
            .collect();

        if !due.is_empty() {
            for acc in &due {
                let ok = sync_cycle(
                    app,
                    &store,
                    &statuses,
                    &driver_tx,
                    acc,
                    transports.entry(acc.id).or_insert(None),
                );
                let attempt = if ok {
                    failures.insert(acc.id, 0);
                    idle_handles.entry(acc.id).or_insert_with(|| {
                        crate::mail::idle::IdleHandle::spawn(
                            acc.clone(),
                            driver_tx.clone(),
                            idle_active.clone(),
                        )
                    });
                    0
                } else {
                    *failures.entry(acc.id).and_modify(|a| *a += 1).or_insert(1)
                };
                if !ok {
                    crate::platform::applog::record(
                        "error",
                        format!("sync failed for account {} (attempt {attempt})", acc.id),
                    );
                }
                let delay = if attempt == 0 {
                    if idle_active.lock().is_ok_and(|s| s.contains(&acc.id)) {
                        POLL_INTERVAL * 10
                    } else {
                        POLL_INTERVAL
                    }
                } else {
                    sync::backoff_delay(attempt)
                };
                next_due.insert(acc.id, Instant::now() + delay);
            }
            continue; // accounts may have changed; re-evaluate before blocking
        }

        // Nothing due: block for the next driver message, capped by the
        // nearest deadline (new accounts must not wait a full poll cycle).
        let wait = next_due
            .values()
            .min()
            .map(|t| t.saturating_duration_since(Instant::now()))
            .unwrap_or(Duration::from_secs(5))
            .min(Duration::from_secs(5));
        match rx.recv_timeout(wait) {
            Ok(DriverMsg::SyncNow(id)) => {
                next_due.remove(&id);
            }
            Ok(DriverMsg::Action(MessageAction::RestoreArchived {
                account_id,
                from_folder,
                uid,
                to_folder,
            })) => {
                // Account-addressed (the local row is already gone).
                let acc = accounts.iter().find(|a| a.id == account_id);
                match acc {
                    Some(acc) => run_action(
                        app,
                        &store,
                        &statuses,
                        acc,
                        transports.entry(acc.id).or_insert(None),
                        MessageAction::RestoreArchived {
                            account_id,
                            from_folder,
                            uid,
                            to_folder,
                        },
                    ),
                    None => {
                        if let Some(app) = app {
                            let _ = app.emit("action-failed", "unknown account");
                        }
                    }
                }
            }
            Ok(DriverMsg::Action(action)) => {
                let message_id = match &action {
                    MessageAction::MarkRead { message_id, .. }
                    | MessageAction::SetStarred { message_id, .. }
                    | MessageAction::Archive { message_id }
                    | MessageAction::Trash { message_id }
                    | MessageAction::ReportSpam { message_id }
                    | MessageAction::MoveToFolder { message_id, .. } => *message_id,
                    MessageAction::RestoreArchived { .. } => unreachable!("handled above"),
                };
                let acc = account_of_message(store.conn(), message_id);
                match acc {
                    Some(acc) => {
                        run_action(
                            app,
                            &store,
                            &statuses,
                            &acc,
                            transports.entry(acc.id).or_insert(None),
                            action,
                        );
                    }
                    None => {
                        if let Some(app) = app {
                            let _ = app.emit("action-failed", format!("{action:?}"));
                        }
                    }
                }
            }
            Ok(DriverMsg::BulkArchive { sender, reply }) => {
                let _ = reply.send(bulk_archive(&store, &mut transports, &sender));
                if let Some(app) = app {
                    let _ = app.emit("store-changed", ());
                }
            }
            Ok(DriverMsg::SendDraft { draft_id, reply }) => {
                // Reload live enabled accounts so newly added accounts send right away.
                let live_accounts = enabled_accounts(store.conn());
                let result =
                    send_draft_via_driver(&store, &live_accounts, &mut transports, draft_id);
                if result.is_ok() {
                    if let Some(app) = app {
                        let _ = app.emit("store-changed", ());
                    }
                }
                let _ = reply.send(result);
            }
            Ok(DriverMsg::SyncCustomFolder {
                account_id,
                mailbox,
            }) => {
                if let Some(acc) = enabled_accounts(store.conn())
                    .into_iter()
                    .find(|a| a.id == account_id)
                {
                    let slot = transports.entry(acc.id).or_insert(None);
                    if slot.is_none() {
                        if let Ok(t) = connect(&acc) {
                            *slot = Some(t);
                        }
                    }
                    if let Some(t) = slot.as_mut() {
                        let opts = SyncOptions::default();
                        let _ =
                            sync::sync_folder_with_role(t, &store, acc.id, &mailbox, None, &opts);
                        if let Some(app) = app {
                            let _ = app.emit("store-changed", ());
                        }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

// ---------------------------------------------------------------- commands

use crate::store::dao;

type CmdResult<T> = Result<T, String>;

fn lock_store<'a>(state: &'a AppState) -> CmdResult<std::sync::MutexGuard<'a, Store>> {
    state.store.lock().map_err(|_| "store poisoned".into())
}

/// Settings read/write over the encrypted store's `settings` table
/// (spec §3 — Credential-Manager-free app state only; no secrets here).
fn get_setting_value(state: &AppState, key: &str) -> Option<serde_json::Value> {
    let st = lock_store(state).ok()?;
    dao::get_setting(st.conn(), key).ok().flatten()
}

fn set_setting_value(state: &AppState, key: &str, value: &serde_json::Value) -> CmdResult<()> {
    let st = lock_store(state)?;
    dao::set_setting(st.conn(), key, value).map_err(|e| e.to_string())
}

fn scope_of(account_id: Option<i64>) -> Scope {
    match account_id {
        Some(id) => Scope::Account(id),
        None => Scope::Unified,
    }
}

fn filter_of(filter: Option<String>) -> ImportanceFilter {
    match filter.as_deref() {
        Some("important") => ImportanceFilter::Important,
        _ => ImportanceFilter::All,
    }
}

#[tauri::command]
pub fn list_accounts(state: State<'_, AppState>) -> CmdResult<Vec<queries::AccountSummary>> {
    let st = lock_store(&state)?;
    queries::list_accounts(st.conn()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn account_statuses(state: State<'_, AppState>) -> CmdResult<Vec<AccountStatus>> {
    let map = state.inner().statuses.lock().map_err(|_| "poisoned")?;
    Ok(map.values().cloned().collect())
}

#[tauri::command]
pub fn thread_list(
    state: State<'_, AppState>,
    account_id: Option<i64>,
    folder: Option<String>,
    filter: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> CmdResult<Vec<queries::ThreadRow>> {
    let st = lock_store(&state)?;
    queries::thread_list_in_folder(
        st.conn(),
        scope_of(account_id),
        queries::FolderFilter::parse(folder.as_deref()),
        filter_of(filter),
        limit.unwrap_or(200),
        offset.unwrap_or(0),
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn folder_counts(
    state: State<'_, AppState>,
    account_id: Option<i64>,
) -> CmdResult<Vec<queries::FolderCount>> {
    let st = lock_store(&state)?;
    queries::folder_counts(st.conn(), account_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn custom_folders(
    state: State<'_, AppState>,
    account_id: i64,
) -> CmdResult<Vec<queries::CustomFolderNode>> {
    let st = lock_store(&state)?;
    queries::custom_folders(st.conn(), account_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn thread_list_custom_folder(
    state: State<'_, AppState>,
    account_id: i64,
    folder_id: i64,
    limit: Option<i64>,
    offset: Option<i64>,
) -> CmdResult<Vec<queries::ThreadRow>> {
    let mailbox_to_sync: Option<String> = {
        let st = lock_store(&state)?;
        let msg_count: i64 = st
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE folder_id = ?1",
                rusqlite::params![folder_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if msg_count == 0 {
            st.conn()
                .query_row(
                    "SELECT name FROM folders WHERE id = ?1 AND account_id = ?2",
                    rusqlite::params![folder_id, account_id],
                    |r| r.get(0),
                )
                .ok()
        } else {
            None
        }
    };
    if let Some(mailbox) = mailbox_to_sync {
        state.inner().send(DriverMsg::SyncCustomFolder {
            account_id,
            mailbox,
        });
    }
    let st = lock_store(&state)?;
    queries::thread_list_custom_folder(
        st.conn(),
        account_id,
        folder_id,
        limit.unwrap_or(200),
        offset.unwrap_or(0),
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn thread_messages(
    state: State<'_, AppState>,
    thrid: String,
    folder: Option<String>,
) -> CmdResult<Vec<queries::MessageRow>> {
    let st = lock_store(&state)?;
    let parsed_folder = folder
        .as_deref()
        .map(|f| queries::FolderFilter::parse(Some(f)));
    queries::thread_messages_for_view(st.conn(), &thrid, parsed_folder).map_err(|e| e.to_string())
}

/// One message's body: cached text + the sanitized render (spec §8 v2).
/// `show_images` overrides the per-sender allowlist for this render only.
#[derive(serde::Serialize)]
pub struct OpenedBody {
    pub text: Option<String>,
    pub html: Option<String>,
    pub blocked_images: usize,
    pub tracking_count: usize,
    pub snippet: String,
}

#[tauri::command]
pub fn message_body(
    state: State<'_, AppState>,
    message_id: i64,
    show_images: Option<bool>,
) -> CmdResult<OpenedBody> {
    message_body_impl(state.inner(), message_id, show_images)
}

pub(crate) fn message_body_impl(
    state: &AppState,
    message_id: i64,
    show_images: Option<bool>,
) -> CmdResult<OpenedBody> {
    let (body, allow, proxy_origin, cid_map, dark_adapt) = {
        let st = lock_store(state)?;
        let body = queries::message_body(st.conn(), message_id)
            .map_err(|e| e.to_string())?
            .ok_or("message not found")?;
        // First open latches and credits the sender's engagement counter (FR-14).
        let _ = queries::mark_opened(st.conn(), message_id);
        let auto_load = dao::get_setting(st.conn(), "mail.auto_load_remote_images")
            .ok()
            .flatten()
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let allow = show_images.unwrap_or_else(|| {
            queries::sender_show_images(st.conn(), message_id)
                .ok()
                .flatten()
                .unwrap_or(auto_load)
        });
        let cid_map = dao::inline_parts(st.conn(), message_id)
            .unwrap_or_default()
            .into_iter()
            .map(|(cid, (mime, data))| {
                use base64::Engine;
                let b64 = base64::engine::general_purpose::STANDARD.encode(data);
                (
                    cid.to_ascii_lowercase(),
                    format!("data:{mime};base64,{b64}"),
                )
            })
            .collect();
        let dark_adapt = dao::get_setting(st.conn(), "mail.dark_adapt")
            .ok()
            .flatten()
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let origin = state.proxy.as_ref().map(|p| p.origin.clone());
        (body, allow, origin, cid_map, dark_adapt)
    };
    let opts = crate::render::RenderOptions {
        allow_remote_images: allow,
        proxy_origin,
        cid_map,
        dark_adapt,
    };
    let rendered = body
        .html
        .as_deref()
        .map(|h| crate::render::render_document_opts(h, &opts));
    if let Some(r) = &rendered {
        let st = lock_store(state)?;
        let _ = queries::set_tracking_count(st.conn(), message_id, r.tracking_count);
    }
    Ok(OpenedBody {
        text: body.text,
        html: rendered.as_ref().map(|r| r.html.clone()),
        blocked_images: rendered.as_ref().map_or(0, |r| r.blocked_images),
        tracking_count: rendered.as_ref().map_or(0, |r| r.tracking_count),
        snippet: body.snippet,
    })
}

/// Fetch-on-open (spec §4.5 "bodies fetch lazily on open"): downloads one
/// message body over a short-lived connection so the reader never waits for
/// the driver's sync cycle. The store lock is held only to read the target
/// and to write the result, never across network I/O. Returns whether a
/// body is now cached.
#[tauri::command]
pub async fn fetch_message_body(state: State<'_, AppState>, message_id: i64) -> CmdResult<bool> {
    let (acc, folder, uid, subject, mid) = {
        let st = lock_store(&state)?;
        let acc = account_of_message(st.conn(), message_id).ok_or("message not found")?;
        let (folder, uid, subject, mid): (String, u32, Option<String>, Option<String>) = st
            .conn()
            .query_row(
                "SELECT f.name, m.uid, m.subject, m.message_id FROM messages m
                 JOIN folders f ON f.id = m.folder_id WHERE m.id = ?1",
                [message_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(|e| e.to_string())?;
        (acc, folder, uid, subject, mid)
    };
    let body = tauri::async_runtime::spawn_blocking(move || -> Result<_, String> {
        let mut t = connect(&acc).map_err(|(_, msg)| msg)?;
        t.select(&folder).map_err(|e| e.to_string())?;
        t.fetch_body(uid).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    let Some(body) = body else {
        return Ok(false);
    };
    let st = lock_store(&state)?;
    sync::store_fetched_body(
        st.conn(),
        message_id,
        uid,
        subject.as_deref(),
        mid.as_deref(),
        &body,
    )
    .map_err(|e| e.to_string())
}

/// Per-sender image allowlist ("Always for this sender", FR-19 AC).
#[tauri::command]
pub async fn set_sender_images(
    state: State<'_, AppState>,
    message_id: i64,
    allow: bool,
) -> CmdResult<()> {
    let st = lock_store(&state)?;
    let addr = queries::message_address(st.conn(), message_id)
        .map_err(|e| e.to_string())?
        .ok_or("message not found")?;
    let sender = addr.sender_email.ok_or("message has no sender")?;
    queries::set_sender_show_images(st.conn(), addr.account_id, &sender, allow)
        .map_err(|e| e.to_string())
}

/// Local FTS search, optionally extended with server-side IMAP SEARCH over
/// uncached ranges (FR-9 completion). Server rows are ingested into the
/// cache (headers-only) and show up with `has_body = false`.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn search_messages(
    state: State<'_, AppState>,
    query: String,
    also_server: Option<bool>,
    from_filter: Option<String>,
    unread_only: Option<bool>,
    important_only: Option<bool>,
    account_id: Option<i64>,
    folder_role: Option<String>,
) -> CmdResult<Vec<queries::SearchRow>> {
    let run_query = |conn: &rusqlite::Connection| {
        queries::search_filtered(
            conn,
            &queries::SearchFilters {
                query: &query,
                from: from_filter.as_deref(),
                unread_only: unread_only.unwrap_or(false),
                important_only: important_only.unwrap_or(false),
                account_id,
                folder_role: folder_role.as_deref(),
            },
            200,
        )
    };
    let local = {
        let st = lock_store(&state)?;
        run_query(st.conn()).map_err(|e| e.to_string())?
    };
    let want_server = also_server.unwrap_or(false)
        && get_setting_value(&state, "search.also_server")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    if !want_server || query.trim().is_empty() {
        return Ok(local);
    }
    // Server expansion runs off the async runtime (blocking IMAP).
    let st_state = state.inner().clone();
    let query_owned = query.clone();
    let folder_owned = folder_role.clone();
    tauri::async_runtime::spawn_blocking(move || {
        server_search_expand(&st_state, &query_owned, folder_owned.as_deref(), account_id)
    })
    .await
    .map_err(|e| e.to_string())??;
    let st = lock_store(&state)?;
    run_query(st.conn()).map_err(|e| e.to_string())
}

fn target_role_for_search(folder_role: Option<&str>) -> Option<&'static str> {
    match folder_role
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("sent") => Some("sent"),
        Some("drafts") => Some("drafts"),
        Some("archive") => Some("archive"),
        Some("junk") | Some("spam") => Some("junk"),
        Some("trash") => Some("trash"),
        _ => None,
    }
}

/// Connects to matching enabled accounts, runs IMAP SEARCH in the scoped
/// folder (`INBOX` by default, or the requested special-use role), and ingests
/// headers so the local FTS view merges them marked uncached.
fn server_search_expand(
    state: &AppState,
    query: &str,
    folder_role: Option<&str>,
    account_id: Option<i64>,
) -> Result<(), String> {
    use crate::mail::transport::SearchField;
    let accounts: Vec<AccountRow> = {
        let st = state.store.lock().map_err(|_| "store poisoned")?;
        enabled_accounts(st.conn())
            .into_iter()
            .filter(|a| account_id.is_none_or(|wanted| a.id == wanted))
            .collect()
    };
    let wanted_role = target_role_for_search(folder_role);
    for acc in accounts {
        let target_mailbox: String = {
            let st = state.store.lock().map_err(|_| "store poisoned")?;
            match wanted_role {
                Some("archive") => st
                    .conn()
                    .query_row(
                        "SELECT name FROM folders WHERE account_id = ?1 AND role IN ('archive','all')
                         ORDER BY CASE WHEN role = 'archive' THEN 0 ELSE 1 END LIMIT 1",
                        [acc.id],
                        |r| r.get::<_, String>(0),
                    )
                    .unwrap_or_else(|_| "INBOX".into()),
                Some(role) => st
                    .conn()
                    .query_row(
                        "SELECT name FROM folders WHERE account_id = ?1 AND role = ?2 LIMIT 1",
                        rusqlite::params![acc.id, role],
                        |r| r.get::<_, String>(0),
                    )
                    .unwrap_or_else(|_| "INBOX".into()),
                None => "INBOX".into(),
            }
        };
        let metas = (|| -> Result<Vec<_>, String> {
            let mut t = connect(&acc).map_err(|(_, msg)| msg)?;
            crate::mail::sync::server_search_fetch_in(
                &mut t,
                &target_mailbox,
                SearchField::Text,
                query,
            )
            .map_err(|e| e.to_string())
        })();
        let Ok(metas) = metas else { continue };
        if metas.is_empty() {
            continue;
        }
        let st = state.store.lock().map_err(|_| "store poisoned")?;
        let folder = dao::folder_state_by_name(st.conn(), acc.id, &target_mailbox)
            .map_err(|e| e.to_string())?
            .or(dao::folder_state_by_name(st.conn(), acc.id, "INBOX").map_err(|e| e.to_string())?)
            .ok_or("no target folder")?;
        crate::mail::sync::ingest_headers(&st, acc.id, folder.id, &metas)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Follow-up threshold in days (FR-13: default 3, user-set 1/2/3/5/7).
const FOLLOWUP_DAYS_KEY: &str = "followup.days";

#[tauri::command]
pub async fn followups_list(
    state: State<'_, AppState>,
    account_id: Option<i64>,
) -> CmdResult<Vec<queries::FollowupRow>> {
    let days = get_setting_value(&state, FOLLOWUP_DAYS_KEY)
        .and_then(|v| v.as_i64())
        .unwrap_or(3);
    let now = dao::now_ms();
    let st = lock_store(&state)?;
    queries::waiting_for_reply(st.conn(), scope_of(account_id), now, days.clamp(1, 7), 100)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_followup_days(state: State<'_, AppState>, days: i64) -> CmdResult<()> {
    set_setting_value(
        &state,
        FOLLOWUP_DAYS_KEY,
        &serde_json::json!(days.clamp(1, 7)),
    )
}

/// The subscription-cleanup ranking (FR-14).
#[tauri::command]
pub async fn cleanup_list(state: State<'_, AppState>) -> CmdResult<Vec<queries::SubscriptionRow>> {
    let st = lock_store(&state)?;
    queries::subscription_senders(st.conn()).map_err(|e| e.to_string())
}

/// One-click unsubscribe — invoked ONLY by the user's click (FR-14 AC). The
/// RFC 8058 POST carries no credentials and refuses redirects.
#[tauri::command]
pub async fn unsubscribe_sender(
    state: State<'_, AppState>,
    sender: String,
    list_unsubscribe: String,
    list_unsub_post: Option<String>,
) -> CmdResult<u16> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        crate::mail::unsubscribe::one_click(&list_unsubscribe, list_unsub_post.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?;
    let status = result.map_err(|e| e.to_string())?;
    let st = lock_store(&state)?;
    dao::audit(
        st.conn(),
        "user",
        "unsubscribe",
        serde_json::json!({ "sender": sender, "status": status }),
    )
    .map_err(|e| e.to_string())?;
    Ok(status)
}

#[derive(serde::Serialize)]
pub struct BulkArchiveResult {
    pub archived: usize,
    pub undo: Vec<mail_actions::ArchivedRef>,
}

/// Bulk archive of one sender's inbox mail (FR-14). The driver performs the
/// server MOVEs; the undo references live in the frontend session.
#[tauri::command]
pub async fn bulk_archive_sender(
    state: State<'_, AppState>,
    sender: String,
) -> CmdResult<BulkArchiveResult> {
    let (tx, rx) = mpsc::channel();
    state
        .inner()
        .send(DriverMsg::BulkArchive { sender, reply: tx });
    let undo = tauri::async_runtime::spawn_blocking(move || {
        rx.recv_timeout(std::time::Duration::from_secs(120))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    Ok(BulkArchiveResult {
        archived: undo.len(),
        undo,
    })
}

/// Session Undo (FR-14 AC: bulk archive is reversible within the session):
/// MOVEs every reference back on the server; sync re-fetches the messages.
#[tauri::command]
pub async fn undo_bulk_archive(
    state: State<'_, AppState>,
    undo: Vec<mail_actions::ArchivedRef>,
) -> CmdResult<()> {
    // A server without UIDPLUS reports no COPYUID (new_uid 0): there is no
    // addressable location to restore from — skip rather than MOVE uid 0.
    for r in undo.into_iter().filter(|r| r.new_uid > 0) {
        state
            .inner()
            .send(DriverMsg::Action(MessageAction::RestoreArchived {
                account_id: r.account_id,
                from_folder: r.from_folder,
                uid: r.new_uid,
                to_folder: r.to_folder,
            }));
    }
    Ok(())
}

/// Marks a message opened (reader latch; FR-14 counters) — the reader calls
/// this after `message_body` when it renders text-only bodies too.
#[tauri::command]
pub async fn message_opened(state: State<'_, AppState>, message_id: i64) -> CmdResult<()> {
    let st = lock_store(&state)?;
    queries::mark_opened(st.conn(), message_id).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn unread_total(state: State<'_, AppState>) -> CmdResult<i64> {
    let st = lock_store(&state)?;
    queries::total_unread(st.conn()).map_err(|e| e.to_string())
}

/// Marks read/unread: local mirror now (snappy UI), server flag via the
/// driver; if the server op fails, the next reconcile restores server truth.
#[tauri::command]
pub async fn mark_read(state: State<'_, AppState>, message_id: i64, read: bool) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        queries::set_message_read(st.conn(), message_id, !read).map_err(|e| e.to_string())?;
    }
    state
        .inner()
        .send(DriverMsg::Action(MessageAction::MarkRead {
            message_id,
            read,
        }));
    Ok(())
}

#[tauri::command]
pub async fn set_starred(
    state: State<'_, AppState>,
    message_id: i64,
    starred: bool,
) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        queries::set_message_starred(st.conn(), message_id, starred).map_err(|e| e.to_string())?;
    }
    state
        .inner()
        .send(DriverMsg::Action(MessageAction::SetStarred {
            message_id,
            starred,
        }));
    Ok(())
}

/// Archive goes through the driver (server MOVE first — otherwise the
/// message would resurrect on the next reconcile); the store-changed event
/// refreshes the UI when it lands.
#[tauri::command]
pub async fn archive_message(state: State<'_, AppState>, message_id: i64) -> CmdResult<()> {
    state
        .inner()
        .send(DriverMsg::Action(MessageAction::Archive { message_id }));
    Ok(())
}

#[tauri::command]
pub async fn trash_thread(state: State<'_, AppState>, thread_id: String) -> CmdResult<()> {
    let ids = {
        let st = lock_store(&state)?;
        queries::thread_message_ids_for_move(st.conn(), &thread_id, Some("trash"))
            .map_err(|e| e.to_string())?
    };
    for message_id in ids {
        state
            .inner()
            .send(DriverMsg::Action(MessageAction::Trash { message_id }));
    }
    Ok(())
}

#[tauri::command]
pub async fn report_spam(state: State<'_, AppState>, thread_id: String) -> CmdResult<()> {
    let ids = {
        let st = lock_store(&state)?;
        queries::thread_message_ids_for_move(st.conn(), &thread_id, Some("junk"))
            .map_err(|e| e.to_string())?
    };
    for message_id in ids {
        state
            .inner()
            .send(DriverMsg::Action(MessageAction::ReportSpam { message_id }));
    }
    Ok(())
}

#[tauri::command]
pub async fn move_thread_to_folder(
    state: State<'_, AppState>,
    thread_id: String,
    folder_name: String,
) -> CmdResult<()> {
    let clean = folder_name.trim().to_string();
    if clean.is_empty() {
        return Err("folder name is required".into());
    }
    let ids = {
        let st = lock_store(&state)?;
        queries::thread_message_ids_for_move(st.conn(), &thread_id, None)
            .map_err(|e| e.to_string())?
    };
    for message_id in ids {
        state
            .inner()
            .send(DriverMsg::Action(MessageAction::MoveToFolder {
                message_id,
                folder_name: clean.clone(),
            }));
    }
    Ok(())
}

#[tauri::command]
pub async fn set_thread_muted(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_id: String,
    muted: bool,
) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        queries::set_thread_muted(st.conn(), &thread_id, muted).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("store-changed", ());
    Ok(())
}

/// Bucket correction + classifier teaching (FR-11 AC) — local only.
#[tauri::command]
pub async fn set_importance(
    state: State<'_, AppState>,
    message_id: i64,
    important: bool,
) -> CmdResult<()> {
    let st = lock_store(&state)?;
    mail_actions::set_importance(&st, message_id, important).map_err(|e| e.to_string())
}

/// Live pre-save connectivity probe output for IMAP + SMTP.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ConnectionTestResult {
    pub imap_ok: bool,
    pub smtp_ok: bool,
    pub imap_error: Option<String>,
    pub smtp_error: Option<String>,
    pub capabilities: Vec<String>,
}

struct MailEndpointSpec {
    provider_id: String,
    email: String,
    imap_host: String,
    imap_port: u16,
    imap_tls: Option<String>,
    smtp_host: String,
    smtp_port: u16,
    smtp_username: String,
}

#[derive(Default)]
struct EndpointOverrides<'a> {
    imap_host: Option<&'a str>,
    imap_port: Option<u16>,
    imap_tls: Option<&'a str>,
    smtp_host: Option<&'a str>,
    smtp_port: Option<u16>,
    smtp_username: Option<&'a str>,
}

fn resolve_endpoint_spec(
    provider_id: &str,
    email: &str,
    overrides: &EndpointOverrides<'_>,
) -> Result<MailEndpointSpec, String> {
    let email_clean = email.trim().to_string();
    if !email_clean.contains('@') {
        return Err("enter a valid email address".into());
    }
    let normalized_id = if provider_id == "imap" {
        "generic"
    } else {
        provider_id
    };
    let preset = providers::ALL
        .iter()
        .find(|p| p.id == normalized_id)
        .ok_or_else(|| format!("unknown provider {provider_id}"))?;

    let ihost = if !preset.imap_host.is_empty() {
        preset.imap_host.to_string()
    } else {
        overrides
            .imap_host
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .ok_or_else(|| "manual accounts need the IMAP server host".to_string())?
            .to_string()
    };
    let iport = overrides.imap_port.unwrap_or(if preset.imap_port > 0 {
        preset.imap_port
    } else {
        993
    });
    if preset.imap_host.is_empty() {
        validate_account_config("imap", Some(&ihost), Some(iport)).map_err(|(_, msg)| msg)?;
    }
    let shost = if !preset.smtp_host.is_empty() {
        preset.smtp_host.to_string()
    } else {
        overrides
            .smtp_host
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .ok_or_else(|| "manual accounts need the SMTP server host".to_string())?
            .to_string()
    };
    let sport = overrides.smtp_port.unwrap_or(if preset.smtp_port > 0 {
        preset.smtp_port
    } else {
        587
    });
    let suser = overrides
        .smtp_username
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(email_clean.as_str())
        .to_string();

    Ok(MailEndpointSpec {
        provider_id: normalized_id.to_string(),
        email: email_clean,
        imap_host: ihost,
        imap_port: iport,
        imap_tls: overrides
            .imap_tls
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        smtp_host: shost,
        smtp_port: sport,
        smtp_username: suser,
    })
}

fn verify_endpoints_blocking(
    spec: &MailEndpointSpec,
    secret: &str,
    is_oauth: bool,
) -> ConnectionTestResult {
    use crate::mail::transport::MailTransport as _;
    let scheme = imap_scheme(spec.imap_tls.as_deref(), spec.imap_port);
    let url_res: Result<Url, String> = format!("{scheme}://{}:{}", spec.imap_host, spec.imap_port)
        .parse()
        .map_err(|e| {
            format!(
                "bad IMAP endpoint {}:{}: {e}",
                spec.imap_host, spec.imap_port
            )
        });

    let clean_secret = if is_oauth {
        secret.to_string()
    } else {
        providers::normalize_app_password(&spec.provider_id, secret)
    };

    let (imap_ok, imap_error, capabilities) = match url_res {
        Ok(url) => {
            crate::platform::netlog::record(&spec.imap_host);
            let auth = if is_oauth {
                ImapAuth::Xoauth2 {
                    user: spec.email.clone(),
                    token: SecretString::from(clean_secret.clone()),
                }
            } else {
                ImapAuth::Plain {
                    user: spec.email.clone(),
                    password: SecretString::from(clean_secret.clone()),
                }
            };
            match ImapTransport::connect(&url, auth) {
                Ok((mut t, caps)) => match t.select("INBOX") {
                    Ok(_) => (true, None, caps),
                    Err(e) => (false, Some(format!("IMAP SELECT INBOX failed: {e}")), caps),
                },
                Err(e) => (false, Some(e.to_string()), Vec::new()),
            }
        }
        Err(e) => (false, Some(e), Vec::new()),
    };

    let smtp_auth = if is_oauth {
        crate::mail::smtp::SmtpAuth::Xoauth2(&clean_secret)
    } else {
        crate::mail::smtp::SmtpAuth::Password(&clean_secret)
    };
    let (smtp_ok, smtp_error) = match crate::mail::smtp::test_smtp_connection(
        &spec.smtp_host,
        spec.smtp_port,
        &spec.smtp_username,
        smtp_auth,
    ) {
        Ok(()) => (true, None),
        Err(e) => (false, Some(e.to_string())),
    };

    ConnectionTestResult {
        imap_ok,
        smtp_ok,
        imap_error,
        smtp_error,
        capabilities,
    }
}

fn format_connection_failure(provider_id: &str, res: &ConnectionTestResult) -> String {
    let mut parts = Vec::new();
    if let Some(err) = &res.imap_error {
        parts.push(format!("IMAP: {err}"));
    }
    if let Some(err) = &res.smtp_error {
        parts.push(format!("SMTP: {err}"));
    }
    if provider_id == "gmail" {
        parts.push(
            "Hint: For Gmail, enable 2-Step Verification and enter your 16-character App Password (spaces are stripped automatically), or use Sign in with Google OAuth."
                .to_string(),
        );
    }
    parts.join(" | ")
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn test_account_connection(
    provider_id: String,
    email: String,
    password: String,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    imap_tls: Option<String>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    smtp_username: Option<String>,
) -> CmdResult<ConnectionTestResult> {
    let spec = resolve_endpoint_spec(
        &provider_id,
        &email,
        &EndpointOverrides {
            imap_host: imap_host.as_deref(),
            imap_port,
            imap_tls: imap_tls.as_deref(),
            smtp_host: smtp_host.as_deref(),
            smtp_port,
            smtp_username: smtp_username.as_deref(),
        },
    )?;
    if password.trim().is_empty() {
        return Err("enter a password or app password before testing".into());
    }
    tauri::async_runtime::spawn_blocking(move || verify_endpoints_blocking(&spec, &password, false))
        .await
        .map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn add_account(
    state: State<'_, AppState>,
    provider_id: String,
    email: String,
    password: String,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    imap_tls: Option<String>,
    smtp_username: Option<String>,
    verify_connection: Option<bool>,
) -> CmdResult<queries::AccountSummary> {
    let spec = resolve_endpoint_spec(
        &provider_id,
        &email,
        &EndpointOverrides {
            imap_host: imap_host.as_deref(),
            imap_port,
            imap_tls: imap_tls.as_deref(),
            smtp_host: smtp_host.as_deref(),
            smtp_port,
            smtp_username: smtp_username.as_deref(),
        },
    )?;
    let preset = providers::ALL
        .iter()
        .find(|p| p.id == spec.provider_id)
        .ok_or_else(|| format!("unknown provider {provider_id}"))?;
    if preset.auth == providers::AuthKind::OAuth2 {
        return Err("Outlook.com requires browser OAuth sign-in — use Sign in with Outlook".into());
    }
    let clean_pw = providers::normalize_app_password(&spec.provider_id, &password);
    if clean_pw.is_empty() {
        return Err("enter an app password or password".into());
    }

    if verify_connection.unwrap_or(true) {
        let verify_spec = MailEndpointSpec {
            provider_id: spec.provider_id.clone(),
            email: spec.email.clone(),
            imap_host: spec.imap_host.clone(),
            imap_port: spec.imap_port,
            imap_tls: spec.imap_tls.clone(),
            smtp_host: spec.smtp_host.clone(),
            smtp_port: spec.smtp_port,
            smtp_username: spec.smtp_username.clone(),
        };
        let verify_pw = clean_pw.clone();
        let test_res = tauri::async_runtime::spawn_blocking(move || {
            verify_endpoints_blocking(&verify_spec, &verify_pw, false)
        })
        .await
        .map_err(|e| e.to_string())?;
        if !test_res.imap_ok || !test_res.smtp_ok {
            return Err(format_connection_failure(&spec.provider_id, &test_res));
        }
    }

    // The SQLite accounts.provider CHECK constraint allows ('gmail','outlook','icloud','zoho','yahoo','imap').
    let db_provider = if spec.provider_id == "generic" {
        "imap"
    } else {
        spec.provider_id.as_str()
    };

    let custom_imap_host = if spec.provider_id == "generic" {
        Some(spec.imap_host.as_str())
    } else {
        imap_host.as_deref().filter(|h| !h.trim().is_empty())
    };
    let custom_smtp_host = if spec.provider_id == "generic" {
        Some(spec.smtp_host.as_str())
    } else {
        smtp_host.as_deref().filter(|h| !h.trim().is_empty())
    };
    let custom_smtp_user = smtp_username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != spec.email);

    let account_id = {
        let st = lock_store(&state)?;
        let id = dao::add_account(
            st.conn(),
            &dao::NewAccount {
                provider: db_provider,
                email: &spec.email,
                display_name: None,
                auth_type: "app_password",
                credential_ref: "",
                imap_host: custom_imap_host,
                imap_port: if spec.provider_id == "generic" {
                    Some(spec.imap_port)
                } else {
                    imap_port
                },
                smtp_host: custom_smtp_host,
                smtp_port: if spec.provider_id == "generic" {
                    Some(spec.smtp_port)
                } else {
                    smtp_port
                },
            },
        )
        .map_err(|e| e.to_string())?;
        let _ = dao::set_account_transport_options(
            st.conn(),
            id,
            spec.imap_tls.as_deref(),
            custom_smtp_user,
        );
        let credential_ref = providers::app_password_target(id);
        match providers::set_account_secret(&credential_ref, &clean_pw) {
            Ok(()) => {
                st.conn()
                    .execute(
                        "UPDATE accounts SET credential_ref = ?2 WHERE id = ?1",
                        rusqlite::params![id, credential_ref],
                    )
                    .map_err(|e| e.to_string())?;
                let _ = clear_temp_preview(&st);
                let _ = dao::set_setting(st.conn(), "temp.dismissed", &serde_json::json!(true));
                id
            }
            Err(e) => {
                let _ = st
                    .conn()
                    .execute("DELETE FROM accounts WHERE id = ?1", [id]);
                return Err(format!("could not store the app password: {e}"));
            }
        }
    };
    state.inner().send(DriverMsg::SyncNow(account_id));
    let st = lock_store(&state)?;
    queries::list_accounts(st.conn())
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "account vanished".into())
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn oauth_connect_account(
    app: AppHandle,
    state: State<'_, AppState>,
    provider_id: String,
    email_hint: Option<String>,
    client_id: Option<String>,
    client_secret: Option<String>,
) -> CmdResult<queries::AccountSummary> {
    oauth_connect_account_impl(
        Some(&app),
        state.inner(),
        provider_id,
        email_hint,
        client_id,
        client_secret,
    )
    .await
}

pub(crate) async fn oauth_connect_account_impl(
    app: Option<&AppHandle>,
    state: &AppState,
    provider_id: String,
    email: Option<String>,
    client_id: Option<String>,
    client_secret: Option<String>,
) -> CmdResult<queries::AccountSummary> {
    use crate::platform::oauth;

    let norm = provider_id.trim().to_ascii_lowercase();
    if norm != "gmail" && norm != "outlook" {
        return Err(format!(
            "OAuth sign-in is only supported for gmail and outlook (got {provider_id})"
        ));
    }

    let setting_key = if norm == "gmail" {
        "oauth.google.client_id"
    } else {
        "oauth.outlook.client_id"
    };
    let saved_cid = get_setting_value(state, setting_key)
        .and_then(|v| v.as_str().map(String::from))
        .filter(|s| !s.trim().is_empty());
    let effective_cid_arg = client_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or(saved_cid);

    let (resolved_cid, resolved_csec): (String, Option<String>) = if norm == "gmail" {
        oauth::resolve_google_client(effective_cid_arg.as_deref(), client_secret.as_deref())
            .ok_or_else(|| {
                "Google sign-in needs your own Google Cloud OAuth client (Desktop app). Open Advanced OAuth → How do I get this? Or use a Gmail 16-char App Password."
                    .to_string()
            })?
    } else {
        let cid = oauth::resolve_outlook_client(effective_cid_arg.as_deref()).ok_or_else(|| {
            "Outlook sign-in needs an Azure Entra Client ID. Open Advanced OAuth → How do I get this? (A free Azure directory is required since June 2024.)"
                .to_string()
        })?;
        (cid, None)
    };

    let loopback = oauth::Loopback::bind().map_err(|e| e.to_string())?;
    let redirect_uri = loopback.redirect_uri();
    let (verifier, challenge) = oauth::pkce_pair().map_err(|e| e.to_string())?;
    let oauth_state = oauth::state_token().map_err(|e| e.to_string())?;
    let auth_url = if norm == "gmail" {
        oauth::google_authorize_url(
            &resolved_cid,
            &redirect_uri,
            &challenge,
            &oauth_state,
            email.as_deref(),
        )
    } else {
        oauth::outlook_authorize_url(
            &resolved_cid,
            &redirect_uri,
            &challenge,
            &oauth_state,
            email.as_deref(),
        )
        .map_err(|e| e.to_string())?
    };
    let app_handle = app.ok_or_else(|| "window handle unavailable".to_string())?;
    crate::platform::shell::open_url(app_handle, &auth_url).map_err(|e| e.to_string())?;

    let cid_clone = resolved_cid.clone();
    let csec_clone = resolved_csec.clone();
    let norm_clone = norm.clone();
    let email_hint = email.clone();
    let (resolved_email, encoded_secret) = tauri::async_runtime::spawn_blocking(move || -> Result<(String, String), String> {
        let code = loopback
            .wait_for_code(std::time::Duration::from_secs(180), &oauth_state)
            .map_err(|e| e.to_string())?;
        let tokens = if norm_clone == "gmail" {
            oauth::exchange_google_code(
                &cid_clone,
                csec_clone.as_deref(),
                &code,
                &verifier,
                &redirect_uri,
            )
            .map_err(|e| e.to_string())?
        } else {
            oauth::exchange_outlook_code(&cid_clone, &code, &verifier, &redirect_uri)
                .map_err(|e| e.to_string())?
        };
        let acc_email = tokens
            .email
            .or_else(|| {
                email_hint
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.contains('@'))
                    .map(String::from)
            })
            .ok_or_else(|| "OAuth sign-in did not return an email address; enter your email first and retry".to_string())?;
        let spec = resolve_endpoint_spec(&norm_clone, &acc_email, &EndpointOverrides::default())?;
        let verify = verify_endpoints_blocking(&spec, tokens.access_token.expose_secret(), true);
        if !verify.imap_ok || !verify.smtp_ok {
            return Err(format_connection_failure(&norm_clone, &verify));
        }
        let encoded = oauth::encode_stored_oauth(
            tokens.refresh_token.expose_secret(),
            Some(cid_clone.as_str()),
            csec_clone.as_deref(),
        );
        Ok((acc_email, encoded))
    })
    .await
    .map_err(|e| e.to_string())??;

    // Persist the non-secret client id so later accounts and re-auth reuse it (O-1).
    let _ = set_setting_value(state, setting_key, &serde_json::json!(resolved_cid));

    let account_id = {
        let st = lock_store(state)?;
        let id = dao::add_account(
            st.conn(),
            &dao::NewAccount {
                provider: &norm,
                email: &resolved_email,
                display_name: None,
                auth_type: "oauth",
                credential_ref: "",
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
            },
        )
        .map_err(|e| e.to_string())?;
        let credential_ref = providers::refresh_token_target(id);
        match providers::set_account_secret(&credential_ref, &encoded_secret) {
            Ok(()) => {
                st.conn()
                    .execute(
                        "UPDATE accounts SET credential_ref = ?2 WHERE id = ?1",
                        rusqlite::params![id, credential_ref],
                    )
                    .map_err(|e| e.to_string())?;
                let _ = clear_temp_preview(&st);
                let _ = dao::set_setting(st.conn(), "temp.dismissed", &serde_json::json!(true));
                id
            }
            Err(e) => {
                let _ = st
                    .conn()
                    .execute("DELETE FROM accounts WHERE id = ?1", [id]);
                return Err(format!("could not store OAuth token: {e}"));
            }
        }
    };
    state.send(DriverMsg::SyncNow(account_id));
    if let Some(app) = app {
        let _ = app.emit("store-changed", ());
    }
    let st = lock_store(state)?;
    queries::list_accounts(st.conn())
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "account vanished".into())
}

/// In-place OAuth re-authentication for an existing account whose refresh token
/// expired or was revoked (e.g. Google Testing 7-day tokens, O-2).
#[tauri::command]
pub async fn oauth_reauth_account(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: i64,
) -> CmdResult<()> {
    use crate::platform::oauth;

    let acc = {
        let st = lock_store(&state)?;
        st.conn()
            .query_row(
                &format!("SELECT {ACCOUNT_COLS} FROM accounts WHERE id = ?1"),
                [account_id],
                map_account_row,
            )
            .map_err(|_| "account not found".to_string())?
    };
    if acc.auth_type != "oauth" {
        return Err("only OAuth accounts can be re-authenticated via browser sign-in".into());
    }
    let norm = acc.provider.trim().to_ascii_lowercase();
    if norm != "gmail" && norm != "outlook" {
        return Err(format!("OAuth re-auth is unsupported for {}", acc.provider));
    }

    let stored = (!acc.credential_ref.is_empty())
        .then(|| providers::get_account_secret(&acc.credential_ref).ok())
        .flatten()
        .map(|raw| oauth::decode_stored_oauth(&raw));

    let setting_key = if norm == "gmail" {
        "oauth.google.client_id"
    } else {
        "oauth.outlook.client_id"
    };
    let saved_cid = get_setting_value(&state, setting_key)
        .and_then(|v| v.as_str().map(String::from))
        .filter(|s| !s.trim().is_empty());
    let cid_override = stored
        .as_ref()
        .and_then(|s| s.client_id.clone())
        .or(saved_cid);
    let csec_override = stored.and_then(|s| s.client_secret);

    let (resolved_cid, resolved_csec): (String, Option<String>) = if norm == "gmail" {
        oauth::resolve_google_client(cid_override.as_deref(), csec_override.as_deref())
            .ok_or_else(|| {
                "Google OAuth Client ID is missing. Re-add this account or set the client ID in Advanced OAuth."
                    .to_string()
            })?
    } else {
        let cid = oauth::resolve_outlook_client(cid_override.as_deref()).ok_or_else(|| {
            "Outlook OAuth Client ID is missing. Re-add this account or set the client ID in Advanced OAuth."
                .to_string()
        })?;
        (cid, None)
    };

    let loopback = oauth::Loopback::bind().map_err(|e| e.to_string())?;
    let redirect_uri = loopback.redirect_uri();
    let (verifier, challenge) = oauth::pkce_pair().map_err(|e| e.to_string())?;
    let oauth_state = oauth::state_token().map_err(|e| e.to_string())?;
    let auth_url = if norm == "gmail" {
        oauth::google_authorize_url(
            &resolved_cid,
            &redirect_uri,
            &challenge,
            &oauth_state,
            Some(&acc.email),
        )
    } else {
        oauth::outlook_authorize_url(
            &resolved_cid,
            &redirect_uri,
            &challenge,
            &oauth_state,
            Some(&acc.email),
        )
        .map_err(|e| e.to_string())?
    };
    let app_handle = &app;
    crate::platform::shell::open_url(app_handle, &auth_url).map_err(|e| e.to_string())?;

    let cid_clone = resolved_cid.clone();
    let csec_clone = resolved_csec.clone();
    let norm_clone = norm.clone();
    let expected_email = acc.email.clone();
    let encoded_secret = tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        let code = loopback
            .wait_for_code(std::time::Duration::from_secs(180), &oauth_state)
            .map_err(|e| e.to_string())?;
        let tokens = if norm_clone == "gmail" {
            oauth::exchange_google_code(
                &cid_clone,
                csec_clone.as_deref(),
                &code,
                &verifier,
                &redirect_uri,
            )
            .map_err(|e| e.to_string())?
        } else {
            oauth::exchange_outlook_code(&cid_clone, &code, &verifier, &redirect_uri)
                .map_err(|e| e.to_string())?
        };
        if let Some(got_email) = tokens.email.as_deref() {
            if !got_email.trim().eq_ignore_ascii_case(expected_email.trim()) {
                return Err(format!(
                    "Signed in as {got_email}, expected {expected_email}. Please sign in with the matching account."
                ));
            }
        }
        Ok(oauth::encode_stored_oauth(
            tokens.refresh_token.expose_secret(),
            Some(cid_clone.as_str()),
            csec_clone.as_deref(),
        ))
    })
    .await
    .map_err(|e| e.to_string())??;

    let target = if acc.credential_ref.is_empty() {
        providers::refresh_token_target(account_id)
    } else {
        acc.credential_ref.clone()
    };
    providers::set_account_secret(&target, &encoded_secret)
        .map_err(|e| format!("could not store updated OAuth token: {e}"))?;
    {
        let st = lock_store(&state)?;
        if acc.credential_ref.is_empty() {
            st.conn()
                .execute(
                    "UPDATE accounts SET credential_ref = ?2 WHERE id = ?1",
                    rusqlite::params![account_id, target],
                )
                .map_err(|e| e.to_string())?;
        }
        let _ = dao::set_account_error_kind(st.conn(), account_id, None);
    }
    set_status(
        &state.inner().statuses,
        Some(&app),
        account_id,
        "syncing",
        None,
        None,
    );
    state.inner().send(DriverMsg::SyncNow(account_id));
    let _ = app.emit("store-changed", ());
    Ok(())
}

/// Enables or disables syncing for an account (B-6 Disable action).
#[tauri::command]
pub async fn set_account_enabled(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: i64,
    enabled: bool,
) -> CmdResult<()> {
    set_account_enabled_impl(Some(&app), state.inner(), account_id, enabled)
}

pub(crate) fn set_account_enabled_impl(
    app: Option<&AppHandle>,
    state: &AppState,
    account_id: i64,
    enabled: bool,
) -> CmdResult<()> {
    {
        let st = lock_store(state)?;
        dao::set_account_enabled(st.conn(), account_id, enabled).map_err(|e| e.to_string())?;
        if !enabled {
            let _ = dao::set_account_error_kind(st.conn(), account_id, None);
        }
    }
    if enabled {
        state.send(DriverMsg::SyncNow(account_id));
    } else if let Ok(mut map) = state.statuses.lock() {
        map.remove(&account_id);
    }
    if let Some(app) = app {
        let _ = app.emit("store-changed", ());
    }
    Ok(())
}

/// Removes an account (and deletes its stored secret + optionally local cache).
#[tauri::command]
pub async fn remove_account(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: i64,
    delete_local_data: Option<bool>,
) -> CmdResult<()> {
    remove_account_impl(Some(&app), state.inner(), account_id, delete_local_data)
}

pub(crate) fn remove_account_impl(
    app: Option<&AppHandle>,
    state: &AppState,
    account_id: i64,
    delete_local_data: Option<bool>,
) -> CmdResult<()> {
    let delete_local = delete_local_data.unwrap_or(true);
    let cred = {
        let st = lock_store(state)?;
        if delete_local {
            dao::remove_account(st.conn(), account_id).map_err(|e| e.to_string())?
        } else {
            let cred: Option<String> = st
                .conn()
                .query_row(
                    "SELECT credential_ref FROM accounts WHERE id = ?1",
                    [account_id],
                    |r| r.get(0),
                )
                .ok();
            dao::set_account_enabled(st.conn(), account_id, false).map_err(|e| e.to_string())?;
            cred.filter(|c| !c.is_empty())
        }
    };
    if let Some(target) = cred {
        let _ = providers::delete_account_secret(&target);
    }
    if let Ok(mut map) = state.statuses.lock() {
        map.remove(&account_id);
    }
    if let Some(app) = app {
        let _ = app.emit("store-changed", ());
    }
    Ok(())
}

/// Updates stored IMAP/SMTP endpoints (and optional new app password) for an
/// existing account and queues an immediate sync (B-6 Edit action).
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn update_account_endpoints(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: i64,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    imap_tls: Option<String>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    smtp_username: Option<String>,
    password: Option<String>,
    verify_connection: Option<bool>,
) -> CmdResult<queries::AccountSummary> {
    update_account_endpoints_impl(
        Some(&app),
        state.inner(),
        account_id,
        imap_host,
        imap_port,
        imap_tls,
        smtp_host,
        smtp_port,
        smtp_username,
        password,
        verify_connection,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn update_account_endpoints_impl(
    app: Option<&AppHandle>,
    state: &AppState,
    account_id: i64,
    imap_host: Option<String>,
    imap_port: Option<u16>,
    imap_tls: Option<String>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    smtp_username: Option<String>,
    password: Option<String>,
    verify_connection: Option<bool>,
) -> CmdResult<queries::AccountSummary> {
    let acc = {
        let st = lock_store(state)?;
        st.conn()
            .query_row(
                &format!("SELECT {ACCOUNT_COLS} FROM accounts WHERE id = ?1"),
                [account_id],
                map_account_row,
            )
            .map_err(|_| "account not found".to_string())?
    };

    let clean_imap_host = imap_host
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| acc.imap_host.clone());
    let clean_smtp_host = smtp_host
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| acc.smtp_host.clone());
    let clean_tls = imap_tls
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let clean_smtp_user = smtp_username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != acc.email)
        .map(String::from);

    let spec = resolve_endpoint_spec(
        &acc.provider,
        &acc.email,
        &EndpointOverrides {
            imap_host: clean_imap_host.as_deref(),
            imap_port: imap_port.or(acc.imap_port),
            imap_tls: clean_tls.as_deref().or(acc.imap_tls.as_deref()),
            smtp_host: clean_smtp_host.as_deref(),
            smtp_port: smtp_port.or(acc.smtp_port),
            smtp_username: clean_smtp_user.as_deref().or(acc.smtp_username.as_deref()),
        },
    )?;

    let new_pw = password
        .as_deref()
        .map(|p| providers::normalize_app_password(&spec.provider_id, p))
        .filter(|p| !p.is_empty());

    if verify_connection.unwrap_or(true) {
        if let Some(ref pw) = new_pw {
            let verify_spec = MailEndpointSpec {
                provider_id: spec.provider_id.clone(),
                email: spec.email.clone(),
                imap_host: spec.imap_host.clone(),
                imap_port: spec.imap_port,
                imap_tls: spec.imap_tls.clone(),
                smtp_host: spec.smtp_host.clone(),
                smtp_port: spec.smtp_port,
                smtp_username: spec.smtp_username.clone(),
            };
            let verify_pw = pw.clone();
            let test_res = tauri::async_runtime::spawn_blocking(move || {
                verify_endpoints_blocking(&verify_spec, &verify_pw, false)
            })
            .await
            .map_err(|e| e.to_string())?;
            if !test_res.imap_ok || !test_res.smtp_ok {
                return Err(format_connection_failure(&spec.provider_id, &test_res));
            }
        }
    }

    if let Some(ref pw) = new_pw {
        if acc.auth_type != "oauth" {
            let target = if acc.credential_ref.is_empty() {
                providers::app_password_target(account_id)
            } else {
                acc.credential_ref.clone()
            };
            providers::set_account_secret(&target, pw)
                .map_err(|e| format!("could not store password: {e}"))?;
        }
    }

    {
        let st = lock_store(state)?;
        dao::update_account_endpoints(
            st.conn(),
            account_id,
            if acc.provider == "imap" {
                Some(spec.imap_host.as_str())
            } else {
                clean_imap_host.as_deref()
            },
            Some(spec.imap_port),
            spec.imap_tls.as_deref(),
            if acc.provider == "imap" {
                Some(spec.smtp_host.as_str())
            } else {
                clean_smtp_host.as_deref()
            },
            Some(spec.smtp_port),
            clean_smtp_user.as_deref(),
        )
        .map_err(|e| e.to_string())?;
    }

    set_status(&state.statuses, app, account_id, "syncing", None, None);
    state.send(DriverMsg::SyncNow(account_id));
    if let Some(app) = app {
        let _ = app.emit("store-changed", ());
    }
    let st = lock_store(state)?;
    queries::list_accounts(st.conn())
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "account vanished".into())
}

/// Customizes per-account display name, tile color, and initials (Phase 11 F-1).
#[tauri::command]
pub async fn set_account_appearance(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: i64,
    display_name: Option<String>,
    color: Option<String>,
    initials: Option<String>,
) -> CmdResult<queries::AccountSummary> {
    set_account_appearance_impl(
        Some(&app),
        state.inner(),
        account_id,
        display_name,
        color,
        initials,
    )
}

pub(crate) fn set_account_appearance_impl(
    app: Option<&AppHandle>,
    state: &AppState,
    account_id: i64,
    display_name: Option<String>,
    color: Option<String>,
    initials: Option<String>,
) -> CmdResult<queries::AccountSummary> {
    let clean_name = display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let clean_color = color
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with('#') && (s.len() == 4 || s.len() == 7))
        .map(String::from);
    let clean_initials = initials
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(3).collect::<String>().to_ascii_uppercase());
    {
        let st = lock_store(state)?;
        dao::set_account_appearance(
            st.conn(),
            account_id,
            clean_name.as_deref(),
            clean_color.as_deref(),
            clean_initials.as_deref(),
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(app) = app {
        let _ = app.emit("store-changed", ());
    }
    let st = lock_store(state)?;
    queries::list_accounts(st.conn())
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "account vanished".into())
}

/// Sets per-account desktop notification level: `all` | `important` | `muted` (F-2).
#[tauri::command]
pub async fn set_account_notify_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: i64,
    mode: String,
) -> CmdResult<()> {
    set_account_notify_mode_impl(Some(&app), state.inner(), account_id, &mode)
}

pub(crate) fn set_account_notify_mode_impl(
    app: Option<&AppHandle>,
    state: &AppState,
    account_id: i64,
    mode: &str,
) -> CmdResult<()> {
    let clean = mode.trim().to_ascii_lowercase();
    if !matches!(clean.as_str(), "all" | "important" | "muted") {
        return Err(format!("invalid notify mode: {mode}"));
    }
    {
        let st = lock_store(state)?;
        dao::set_account_notify_mode(st.conn(), account_id, &clean).map_err(|e| e.to_string())?;
    }
    if let Some(app) = app {
        let _ = app.emit("store-changed", ());
    }
    Ok(())
}

/// Sets per-account composer signature (Phase D1, FR-40).
#[tauri::command]
pub fn set_account_signature(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: i64,
    signature: Option<String>,
) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        dao::set_account_signature(st.conn(), account_id, signature.as_deref())
            .map_err(|e| e.to_string())?;
    }
    let _ = app.emit("store-changed", ());
    Ok(())
}

/// Fires a sample Windows notification toast for testing in Settings -> Notifications (F-2).
#[tauri::command]
pub async fn test_notification(app: AppHandle) -> CmdResult<()> {
    crate::platform::notify::send_test_notification(&app)
}

#[tauri::command]
pub async fn sync_now(state: State<'_, AppState>) -> CmdResult<()> {
    let ids: Vec<i64> = {
        let st = lock_store(&state)?;
        let mut stmt = st
            .conn()
            .prepare("SELECT id FROM accounts WHERE enabled = 1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };
    for id in ids {
        state.inner().send(DriverMsg::SyncNow(id));
    }
    Ok(())
}

// ------------------------------------------------------------------ drafts

/// Creates or autosaves a draft (FR-17). `draft_id` present → update (only
/// `draft`-status rows are editable); absent → create.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn save_draft(
    state: State<'_, AppState>,
    account_id: i64,
    to: Vec<dao::Addr>,
    cc: Vec<dao::Addr>,
    subject: String,
    body_text: String,
    in_reply_to: Option<String>,
    thread_id: Option<i64>,
    draft_id: Option<i64>,
) -> CmdResult<i64> {
    let st = lock_store(&state)?;
    match draft_id {
        Some(id) => {
            dao::update_draft(st.conn(), id, &to, &cc, &subject, &body_text)
                .map_err(|e| e.to_string())?;
            Ok(id)
        }
        None => dao::add_draft(
            st.conn(),
            &dao::NewDraft {
                account_id,
                thread_id,
                to: &to,
                cc: &cc,
                subject: &subject,
                body_text: &body_text,
                in_reply_to: in_reply_to.as_deref(),
            },
        )
        .map_err(|e| e.to_string()),
    }
}

#[tauri::command]
pub async fn list_drafts(
    state: State<'_, AppState>,
    only_pending: Option<bool>,
) -> CmdResult<Vec<dao::DraftRow>> {
    let st = lock_store(&state)?;
    dao::list_drafts(st.conn(), only_pending.unwrap_or(false)).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_draft(state: State<'_, AppState>, draft_id: i64) -> CmdResult<()> {
    let st = lock_store(&state)?;
    dao::delete_draft(st.conn(), draft_id).map_err(|e| e.to_string())
}

/// Queues a draft for sending (FR-18). The driver performs SMTP + Sent
/// APPEND; the reply reports the outcome, and a failure keeps the row in the
/// outbox with its reason.
#[tauri::command]
pub async fn send_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    draft_id: i64,
) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        dao::queue_draft_for_immediate_send(st.conn(), draft_id).map_err(|e| e.to_string())?;
    }
    let (tx, rx) = mpsc::channel();
    state.inner().send(DriverMsg::SendDraft {
        draft_id,
        reply: tx,
    });
    let res = tauri::async_runtime::spawn_blocking(move || {
        rx.recv_timeout(std::time::Duration::from_secs(120))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let _ = app.emit("store-changed", ());
    res.map_err(|e| {
        crate::platform::applog::record("error", format!("draft {draft_id} send failed: {e}"));
        e
    })
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct QueuedSendInfo {
    pub draft_id: i64,
    pub queued: bool,
    pub send_after: i64,
    pub delay_secs: i64,
}

/// Queues a draft for deferred delivery (`compose.undo_delay_secs`, default 10s;
/// pass `0` to send immediately). Records `"compose.last_from_account"` per G-2.
#[tauri::command]
pub async fn queue_send(
    app: AppHandle,
    state: State<'_, AppState>,
    draft_id: i64,
    delay_secs: Option<i64>,
) -> CmdResult<QueuedSendInfo> {
    let delay = match delay_secs {
        Some(d) => d.clamp(0, 60),
        None => get_setting_value(&state, "compose.undo_delay_secs")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
            })
            .unwrap_or(10)
            .clamp(0, 60),
    };
    let account_id = {
        let st = lock_store(&state)?;
        dao::draft_by_id(st.conn(), draft_id)
            .map_err(|e| e.to_string())?
            .map(|d| d.account_id)
            .ok_or_else(|| format!("draft {draft_id} not found"))?
    };
    let _ = set_setting_value(
        &state,
        "compose.last_from_account",
        &serde_json::json!(account_id),
    );

    if delay == 0 {
        let now = dao::now_ms();
        send_draft(app, state, draft_id).await?;
        return Ok(QueuedSendInfo {
            draft_id,
            queued: false,
            send_after: now,
            delay_secs: 0,
        });
    }

    let send_after = dao::now_ms() + delay * 1000;
    {
        let st = lock_store(&state)?;
        dao::queue_draft_send(st.conn(), draft_id, send_after).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("store-changed", ());
    Ok(QueuedSendInfo {
        draft_id,
        queued: true,
        send_after,
        delay_secs: delay,
    })
}

/// Cancels a pending Undo Send draft before the background scheduler claims it.
#[tauri::command]
pub async fn cancel_send(state: State<'_, AppState>, draft_id: i64) -> CmdResult<bool> {
    let st = lock_store(&state)?;
    dao::cancel_draft_send(st.conn(), draft_id).map_err(|e| e.to_string())
}

/// Schedules a draft for future delivery via the existing `drafts.send_after`
/// scheduler queue (Phase D3, FR-42 / D-060). Rejects past timestamps or
/// dates more than 1 year in the future.
#[tauri::command]
pub fn schedule_send(
    app: AppHandle,
    state: State<'_, AppState>,
    draft_id: i64,
    send_at_ms: i64,
) -> CmdResult<QueuedSendInfo> {
    let now = dao::now_ms();
    if send_at_ms <= now {
        return Err("Scheduled send time must be in the future".into());
    }
    if send_at_ms > now + 366 * 86_400_000 {
        return Err("Scheduled send time cannot exceed 1 year in the future".into());
    }
    let account_id = {
        let st = lock_store(&state)?;
        let draft = dao::draft_by_id(st.conn(), draft_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("draft {draft_id} not found"))?;
        dao::queue_draft_send(st.conn(), draft_id, send_at_ms).map_err(|e| e.to_string())?;
        draft.account_id
    };
    let _ = set_setting_value(
        &state,
        "compose.last_from_account",
        &serde_json::json!(account_id),
    );
    let _ = app.emit("store-changed", ());
    Ok(QueuedSendInfo {
        draft_id,
        queued: true,
        send_after: send_at_ms,
        delay_secs: ((send_at_ms - now) / 1000).max(0),
    })
}

/// Switches which account sends a draft (`From` picker, G-2).
#[tauri::command]
pub async fn set_draft_account(
    state: State<'_, AppState>,
    draft_id: i64,
    account_id: i64,
) -> CmdResult<()> {
    let st = lock_store(&state)?;
    dao::set_draft_account(st.conn(), draft_id, account_id).map_err(|e| e.to_string())
}

pub(crate) fn default_from_account_impl(
    state: &AppState,
    reply_account_id: Option<i64>,
    scoped_account_id: Option<i64>,
) -> CmdResult<Option<i64>> {
    let accounts = {
        let st = lock_store(state)?;
        queries::list_accounts(st.conn()).map_err(|e| e.to_string())?
    };
    let enabled: Vec<i64> = accounts
        .iter()
        .filter(|a| a.enabled)
        .map(|a| a.id)
        .collect();
    let pool: Vec<i64> = if enabled.is_empty() {
        accounts.iter().map(|a| a.id).collect()
    } else {
        enabled
    };
    if let Some(id) = reply_account_id.filter(|id| pool.contains(id)) {
        return Ok(Some(id));
    }
    if let Some(id) = scoped_account_id.filter(|id| pool.contains(id)) {
        return Ok(Some(id));
    }
    if let Some(last_id) = get_setting_value(state, "compose.last_from_account").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
    }) {
        if pool.contains(&last_id) {
            return Ok(Some(last_id));
        }
    }
    Ok(pool.into_iter().next())
}

/// Resolves default From account (G-2): reply > account scope > last-used > first enabled.
#[tauri::command]
pub async fn default_from_account(
    state: State<'_, AppState>,
    reply_account_id: Option<i64>,
    scoped_account_id: Option<i64>,
) -> CmdResult<Option<i64>> {
    default_from_account_impl(state.inner(), reply_account_id, scoped_account_id)
}

#[tauri::command]
pub async fn pending_sends_count(state: State<'_, AppState>) -> CmdResult<i64> {
    let st = lock_store(&state)?;
    Ok(dao::pending_queued_count(st.conn()))
}

/// Immediately flushes (`discard=false`) or cancels back to draft (`discard=true`)
/// any Undo Send emails waiting in the queue before quitting (G-1).
#[tauri::command]
pub async fn flush_pending_sends(
    state: State<'_, AppState>,
    discard: Option<bool>,
) -> CmdResult<usize> {
    if discard.unwrap_or(false) {
        let st = lock_store(&state)?;
        let changed = st
            .conn()
            .execute(
                "UPDATE drafts SET status = 'draft', send_after = NULL, updated_at = ?1 WHERE status = 'queued'",
                rusqlite::params![dao::now_ms()],
            )
            .map_err(|e| e.to_string())?;
        return Ok(changed);
    }
    let due_ids = {
        let st = lock_store(&state)?;
        dao::claim_due_sends(st.conn(), i64::MAX).map_err(|e| e.to_string())?
    };
    let mut sent = 0usize;
    for draft_id in due_ids {
        let (tx, rx) = mpsc::channel();
        state.inner().send(DriverMsg::SendDraft {
            draft_id,
            reply: tx,
        });
        let res = tauri::async_runtime::spawn_blocking(move || {
            rx.recv_timeout(std::time::Duration::from_secs(120))
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        res?;
        sent += 1;
    }
    Ok(sent)
}

#[tauri::command]
pub async fn force_quit_app(app: AppHandle) -> CmdResult<()> {
    app.exit(0);
    Ok(())
}

/// Opens the OS mail composer for a mailto: unsubscribe fallback (FR-14).
/// Only the mailto scheme is accepted.
#[tauri::command]
pub async fn open_mailto(app: AppHandle, mailto: String) -> CmdResult<()> {
    if !mailto.to_lowercase().starts_with("mailto:") {
        return Err("only mailto: links are accepted".into());
    }
    crate::platform::shell::open_url(&app, &mailto).map_err(|e| e.to_string())
}

/// Opens an external URL in the OS default browser (or mail client for
/// `mailto:`) via `ShellExecuteW`. Mail links may be plain `http://`; every
/// other scheme (file:, javascript:, ms-*:, custom protocol handlers) is
/// refused so a mail link can never launch a local program.
#[tauri::command]
pub async fn open_external_url(app: AppHandle, url: String) -> CmdResult<()> {
    let checked = validate_external_url(&url)?;
    crate::platform::shell::open_url(&app, &checked).map_err(|e| e.to_string())
}

pub(crate) fn validate_external_url(raw: &str) -> Result<String, String> {
    let parsed = Url::parse(raw.trim()).map_err(|_| "not a valid URL".to_string())?;
    match parsed.scheme() {
        "https" | "http" if parsed.host_str().is_some_and(|h| !h.is_empty()) => {
            Ok(parsed.to_string())
        }
        "mailto" => Ok(parsed.to_string()),
        _ => Err("only http(s):// and mailto: links can be opened".into()),
    }
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Spawns a standalone floating composer window initialized with the current
/// draft state so users can write or reply in a separate window while browsing
/// other threads in the main window.
#[tauri::command]
pub async fn open_composer_window(app: AppHandle, state_json: String) -> CmdResult<()> {
    let label = format!(
        "composer-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(1)
    );
    let encoded = percent_encode_query(&state_json);
    let url = format!("index.html?window=composer&state={encoded}");
    tauri::WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::App(url.into()))
        .title("Compose — cracktivity")
        .inner_size(740.0, 620.0)
        .min_inner_size(520.0, 440.0)
        .resizable(true)
        .center()
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------- settings

/// The whole settings surface for the UI (Phase 5): every key the app owns.
#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CmdResult<serde_json::Value> {
    let st = lock_store(&state)?;
    let mut out = serde_json::Map::new();
    for key in SETTINGS_KEYS {
        if let Some(v) = dao::get_setting(st.conn(), key).ok().flatten() {
            out.insert((*key).to_string(), v);
        }
    }
    Ok(serde_json::Value::Object(out))
}

#[tauri::command]
pub async fn set_setting(
    state: State<'_, AppState>,
    key: String,
    value: serde_json::Value,
) -> CmdResult<()> {
    if !SETTINGS_KEYS.contains(&key.as_str()) {
        return Err(format!("unknown setting {key}"));
    }
    set_setting_value(&state, &key, &value)
}

/// Keys the UI may write (allowlist: no secrets ever live in `settings`).
const SETTINGS_KEYS: [&str; 51] = [
    "ai.enabled",
    "ai.tier_override",
    "ai.engine",
    "ai.byo_model",
    "ai.model_override",
    "ai.providers_config",
    "ai.writing_engine",
    "ai.writing_model",
    "ai.fallback_engine",
    "mcp.allow_send",
    "mcp.rate_limit_per_hour",
    "search.also_server",
    "followup.days",
    "updates.check_enabled",
    "privacy.blocklist_updates",
    "onboarding.completed",
    "appearance.keymap",
    "appearance.theme",
    "appearance.density",
    "appearance.zoom",
    "appearance.reduce_motion",
    "appearance.show_avatars",
    "appearance.preview_lines",
    "layout.default_preset",
    "layout.reading_pane",
    "layout.conversation_view",
    "panel.hotkey",
    "mail.dark_adapt",
    "mail.auto_load_remote_images",
    "mail.mark_read_delay_ms",
    "oauth.google.client_id",
    "oauth.outlook.client_id",
    "notifications.enabled",
    "notifications.sound",
    "notifications.privacy",
    "notifications.quiet_enabled",
    "notifications.quiet_start",
    "notifications.quiet_end",
    "notifications.vip_senders",
    "compose.undo_delay_secs",
    "compose.last_from_account",
    "compose.reply_quote_position",
    "compose.default_reply_all",
    "compose.plain_text",
    "compose.spellcheck_lang",
    "keyboard.enabled",
    "keyboard.overrides",
    "accounts.sync_interval_secs",
    "accounts.idle_enabled",
    "snooze.workday_start_hour",
    "snooze.return_on_reply",
];

/// Sets the panel hotkey (FR-28 configurability): validates, swaps the
/// registration live, then persists. An empty value resets to the default.
#[tauri::command]
pub async fn set_panel_hotkey(
    state: State<'_, AppState>,
    app: AppHandle,
    hotkey: String,
) -> CmdResult<()> {
    let wanted = if hotkey.trim().is_empty() {
        None
    } else {
        Some(hotkey.trim())
    };
    // Validate before touching the live registration.
    crate::platform::shell::validate_hotkey(
        wanted.unwrap_or(crate::platform::shell::DEFAULT_HOTKEY),
    )?;
    let old = get_setting_value(&state, "panel.hotkey")
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_else(|| crate::platform::shell::DEFAULT_HOTKEY.to_string());
    crate::platform::shell::unregister_hotkey(&app, &old);
    if let Err(e) = crate::platform::shell::register_hotkey(&app, wanted) {
        // Restore the previous hotkey so the panel is never left dead.
        let _ = crate::platform::shell::register_hotkey(&app, Some(&old));
        return Err(e);
    }
    set_setting_value(
        &state,
        "panel.hotkey",
        &serde_json::json!(wanted.unwrap_or(crate::platform::shell::DEFAULT_HOTKEY)),
    )?;
    Ok(())
}

// ----------------------------------------------------------------------- AI

/// Streaming events for AI tasks (FR-21/22: incremental output).
#[derive(serde::Serialize, Clone)]
#[serde(tag = "type")]
pub enum AiEvent {
    Delta {
        text: String,
    },
    Notice {
        text: String,
    },
    /// Structured failure (A-3): always sent before the command returns Err,
    /// so every AI surface can show an actionable message + button.
    Error {
        kind: String,
        message: String,
        action: Option<String>,
    },
    Done,
}

/// Settings snapshot for AI commands.
pub(crate) struct AiSettings {
    pub(crate) enabled: bool,
    pub(crate) engine_id: String,
    pub(crate) model: Option<String>,
    pub(crate) writing_engine_id: Option<String>,
    pub(crate) writing_model: Option<String>,
    pub(crate) fallback_engine_id: String,
    pub(crate) tier_override: Option<String>,
    pub(crate) providers_config: serde_json::Value,
}

fn default_provider_base_url(id: &str) -> &'static str {
    match id {
        "openai" => "https://api.openai.com",
        "anthropic" => "https://api.anthropic.com",
        "xai" => "https://api.x.ai",
        "openrouter" => "https://openrouter.ai/api/v1",
        "mistral" => "https://api.mistral.ai/v1",
        "groq" => "https://api.groq.com/openai/v1",
        "gemini" => "https://generativelanguage.googleapis.com/v1beta/openai",
        "huggingface" => "https://router.huggingface.co/v1",
        _ => "",
    }
}

fn default_provider_model(id: &str) -> &'static str {
    match id {
        "local" => "local",
        "openai" => "gpt-4o-mini",
        "anthropic" => "claude-3-5-haiku-latest",
        "xai" => "grok-2-latest",
        "openrouter" => "openai/gpt-4o-mini",
        "mistral" => "mistral-small-latest",
        "groq" => "llama-3.3-70b-versatile",
        "gemini" => "gemini-2.5-flash",
        "huggingface" => "Qwen/Qwen2.5-72B-Instruct",
        "chatgpt" => "",
        _ => "gpt-4o-mini",
    }
}

pub(crate) fn ai_settings_from_conn(conn: &rusqlite::Connection) -> AiSettings {
    let get = |key: &str| dao::get_setting(conn, key).ok().flatten();
    AiSettings {
        enabled: get("ai.enabled").and_then(|v| v.as_bool()).unwrap_or(false),
        engine_id: get("ai.engine")
            .and_then(|v| v.as_str().map(String::from))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "local".to_string()),
        model: get("ai.byo_model")
            .and_then(|v| v.as_str().map(String::from))
            .filter(|s| !s.trim().is_empty()),
        writing_engine_id: get("ai.writing_engine")
            .and_then(|v| v.as_str().map(String::from))
            .filter(|s| !s.trim().is_empty() && s != "same"),
        writing_model: get("ai.writing_model")
            .and_then(|v| v.as_str().map(String::from))
            .filter(|s| !s.trim().is_empty()),
        fallback_engine_id: get("ai.fallback_engine")
            .and_then(|v| v.as_str().map(String::from))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "local".to_string()),
        tier_override: get("ai.tier_override").and_then(|v| v.as_str().map(String::from)),
        providers_config: get("ai.providers_config").unwrap_or_else(|| serde_json::json!({})),
    }
}

fn ai_settings_of(state: &AppState) -> AiSettings {
    state
        .store
        .lock()
        .ok()
        .map(|st| ai_settings_from_conn(st.conn()))
        .unwrap_or(AiSettings {
            enabled: false,
            engine_id: "local".into(),
            model: None,
            writing_engine_id: None,
            writing_model: None,
            fallback_engine_id: "local".into(),
            tier_override: None,
            providers_config: serde_json::json!({}),
        })
}

/// AI status for Settings + onboarding (FR-20/23/25 surface).
#[tauri::command]
pub async fn ai_status(state: State<'_, AppState>) -> CmdResult<serde_json::Value> {
    ai_status_impl(state.inner())
}

pub(crate) fn ai_status_impl(state: &AppState) -> CmdResult<serde_json::Value> {
    let s = ai_settings_of(state);
    let mut ai = state.ai.lock().map_err(|_| "ai poisoned")?;
    let tier = ai.effective_tier(s.tier_override.as_deref());
    let hw = crate::ai::models::detect();
    let key_set_id = |id: &str| {
        crate::ai::byo_key_target_for_id(id)
            .map(|t| crate::platform::providers::get_account_secret(&t).is_ok())
            .unwrap_or(false)
    };
    let mut byo_map = serde_json::Map::new();
    for id in [
        "openai",
        "anthropic",
        "xai",
        "openrouter",
        "mistral",
        "groq",
        "gemini",
        "huggingface",
    ] {
        byo_map.insert(id.to_string(), serde_json::Value::Bool(key_set_id(id)));
    }
    if let Some(obj) = s.providers_config.as_object() {
        for k in obj.keys() {
            if !byo_map.contains_key(k) {
                byo_map.insert(k.clone(), serde_json::Value::Bool(key_set_id(k)));
            }
        }
    }
    let siwc = crate::ai::siwc::load_stored(&state.data_dir);
    Ok(serde_json::json!({
        "enabled": s.enabled,
        "engine": s.engine_id,
        "chatgpt_email": siwc.as_ref().map(|c| c.email.clone()),
        "chatgpt_model": siwc.map(|c| c.model),
        "tier": tier.as_str(),
        "tier_reason": format!(
            "{} GB RAM, {} cores → {} tier",
            hw.total_ram_gb, hw.logical_cores, tier.as_str()
        ),
        "tier_is_override": s.tier_override.is_some(),
        "model_downloaded": ai.model_downloaded(tier),
        "engine_present": ai.engine_present(),
        "sidecar_running": ai
            .sidecar
            .as_mut()
            .map(|s| s.is_alive())
            .unwrap_or(false),
        "byo_configured": serde_json::Value::Object(byo_map),
        "model_disk_bytes": crate::ai::manager::disk_usage(&ai.model_dir),
    }))
}

#[tauri::command]
pub async fn ai_chatgpt_cancel() -> CmdResult<()> {
    crate::ai::siwc::cancel_connect();
    Ok(())
}

/// Master switch (FR-25): off kills every model process immediately.
#[tauri::command]
pub async fn ai_set_enabled(state: State<'_, AppState>, enabled: bool) -> CmdResult<()> {
    set_setting_value(&state, "ai.enabled", &serde_json::json!(enabled))?;
    if !enabled {
        let mut ai = state.inner().ai.lock().map_err(|_| "ai poisoned")?;
        ai.shutdown();
    }
    Ok(())
}

/// Deletes the tier's model file, reclaiming disk (FR-20 AC).
#[tauri::command]
pub async fn ai_delete_model(state: State<'_, AppState>) -> CmdResult<()> {
    let s = ai_settings_of(&state);
    let mut ai = state.inner().ai.lock().map_err(|_| "ai poisoned")?;
    ai.shutdown();
    let tier = ai.effective_tier(s.tier_override.as_deref());
    crate::ai::manager::delete(&ai.model_dir, crate::ai::models::write_model_for(tier))
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Model download with progress events (FR-20 AC: resumable, verified).
#[tauri::command]
pub async fn ai_download_model(
    state: State<'_, AppState>,
    on_event: tauri::ipc::Channel<AiEvent>,
) -> CmdResult<()> {
    let s = ai_settings_of(&state);
    let ai = Arc::clone(state.inner().ai_ref());
    let channel = on_event.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Lock only to resolve tier + model dir; the download itself runs
        // lock-free so ai_status / the FR-25 master switch stay responsive
        // during the multi-minute fetch.
        let (model_dir, pin) = {
            let ai = ai.lock().map_err(|_| "ai poisoned")?;
            let tier = ai.effective_tier(s.tier_override.as_deref());
            (
                ai.model_dir.clone(),
                crate::ai::models::write_model_for(tier),
            )
        };
        crate::ai::manager::download(&model_dir, pin, &mut |received, total| {
            let _ = channel.send(AiEvent::Notice {
                text: format!("{} / {} bytes", received, total),
            });
        })
        .map_err(|e| e.to_string())?;
        let _ = on_event.send(AiEvent::Done);
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(())
}

/// Stores (or clears) a BYO API key in Credential Manager (FR-24).
#[tauri::command]
pub async fn ai_set_key(
    _state: State<'_, AppState>,
    kind: String,
    key: Option<String>,
) -> CmdResult<()> {
    let target = crate::ai::byo_key_target_for_id(&kind).ok_or("unknown engine kind")?;
    match key {
        Some(k) if !k.trim().is_empty() => {
            crate::platform::providers::set_account_secret(&target, k.trim())
        }
        _ => crate::platform::providers::delete_account_secret(&target),
    }
    .map_err(|e| e.to_string())
}

/// Validates an AI provider endpoint URL:
/// - Requires `https://` with a non-empty host, OR
/// - Allows `http://` ONLY when the parsed host is strictly a loopback address
///   (`localhost`, `127.0.0.1`, `::1`, or `[::1]`). Rejects prefix tricks like
///   `http://localhost.attacker.example`.
///
/// Returns `(url, key_optional)`: plain-HTTP
/// endpoints (loopback, or a public host the user explicitly opted into via
/// the provider's "Allow unencrypted HTTP" switch — self-hosted vLLM/Ollama
/// setups) may run without an API key.
pub(crate) fn validate_ai_endpoint_url(
    raw: &str,
    allow_insecure_http: bool,
) -> Result<(Url, bool), String> {
    let parsed = Url::parse(raw.trim()).map_err(|e| format!("invalid endpoint URL: {e}"))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "endpoint URL must include a host".to_string())?;
    let is_loopback = matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1" | "[::1]"
    );
    match parsed.scheme() {
        "https" => Ok((parsed, false)),
        "http" if is_loopback => Ok((parsed, true)),
        "http" if allow_insecure_http => Ok((parsed, true)),
        "http" => Err(
            "This endpoint uses plain http://. Turn on \"Allow unencrypted HTTP\" for this provider (your API key and mail text would travel unencrypted), or use https://."
                .into(),
        ),
        other => Err(format!("unsupported URL scheme '{other}': use https:// or http://")),
    }
}

/// Queries a provider's `/models` endpoint to test connectivity and return
/// discovered model IDs (Jan-style Refresh Models & Test Connection).
#[tauri::command]
pub async fn ai_fetch_models(
    state: State<'_, AppState>,
    kind: String,
    base_url: String,
    api_key: Option<String>,
    api_format: Option<String>,
    allow_insecure_http: Option<bool>,
) -> CmdResult<Vec<crate::ai::chat::ModelInfo>> {
    if kind == "chatgpt" {
        let data_dir = state.inner().data_dir.clone();
        let models = tauri::async_runtime::spawn_blocking(move || {
            crate::ai::siwc::load_models(&data_dir).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())??;
        return Ok(models
            .into_iter()
            .map(|m| crate::ai::chat::ModelInfo::bare(&m.slug))
            .collect());
    }
    let trimmed_url = base_url.trim().to_string();
    validate_ai_endpoint_url(&trimmed_url, allow_insecure_http.unwrap_or(false))?;
    let resolved_key = match api_key.filter(|k| !k.trim().is_empty()) {
        Some(k) => k,
        None => crate::ai::byo_key_target_for_id(&kind)
            .and_then(|t| crate::platform::providers::get_account_secret(&t).ok())
            .unwrap_or_default(),
    };
    let is_anthropic = api_format.as_deref() == Some("anthropic") || kind == "anthropic";
    tauri::async_runtime::spawn_blocking(move || {
        crate::ai::chat::fetch_provider_models(&trimmed_url, &resolved_key, is_anthropic)
            .map_err(|e| e.0)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Runs the Sign in with ChatGPT browser flow (D-047): dynamic client
/// registration on first use, plan-usage scopes, loopback callback. Blocking
/// and user-paced, so it runs on a worker thread and stores the connection
/// in an atomic DPAPI bundle (`chatgpt-siwc.dpapi`). Returns connected email.
#[tauri::command]
pub async fn ai_chatgpt_connect(state: State<'_, AppState>) -> CmdResult<String> {
    let data_dir = state.inner().data_dir.clone();
    let email = tauri::async_runtime::spawn_blocking(move || crate::ai::siwc::connect(&data_dir))
        .await
        .map_err(|e| e.to_string())?
        .map(|c| c.email)
        .map_err(|e| e.to_string())?;
    Ok(email)
}

/// Revokes and removes the stored ChatGPT tokens while preserving client registration.
#[tauri::command]
pub async fn ai_chatgpt_disconnect(state: State<'_, AppState>) -> CmdResult<()> {
    let data_dir = state.inner().data_dir.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        crate::ai::siwc::disconnect(&data_dir);
    })
    .await;
    Ok(())
}

/// Builds the plain-text transcript for a thread (summarize + draft input).
/// Plain-text transcript for AI prompts: one copy per message (All Mail
/// mirrors and Trash/Spam excluded) and HTML reduced to text — raw markup
/// would waste the context budget on CSS and tags.
fn thread_transcript(store: &Store, thrid: &str) -> Result<String, String> {
    let messages =
        queries::thread_messages_for_view(store.conn(), thrid, None).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for m in messages {
        let body = queries::message_body(store.conn(), m.id)
            .ok()
            .flatten()
            .map(|b| match (b.text, b.html) {
                (Some(t), _) if !t.trim().is_empty() => t,
                (_, Some(h)) => crate::render::html_to_text(&h),
                _ => b.snippet,
            })
            .unwrap_or_default();
        let from = m
            .from
            .first()
            .map(|a| a.email.as_str())
            .unwrap_or("unknown");
        out.push_str(&format!("From {from}:\n{body}\n\n"));
    }
    Ok(out)
}

pub(crate) fn build_byo_provider_engine(
    settings: &AiSettings,
    engine_id: &str,
    override_model: Option<&str>,
) -> Result<Box<dyn crate::ai::ChatEngine>, String> {
    let provider_cfg = &settings.providers_config[engine_id];
    if provider_cfg["enabled"].as_bool() == Some(false) {
        return Err(format!(
            "provider '{engine_id}' is disabled in Settings → AI"
        ));
    }
    let configured_base = provider_cfg["baseUrl"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_provider_base_url(engine_id));
    if configured_base.is_empty() {
        return Err(format!(
            "No base URL configured for provider '{engine_id}' (Settings → AI)"
        ));
    }
    let (_parsed_url, is_local_http) = validate_ai_endpoint_url(
        configured_base,
        provider_cfg["allowInsecureHttp"].as_bool().unwrap_or(false),
    )?;
    let target = crate::ai::byo_key_target_for_id(engine_id).ok_or("unknown engine kind")?;
    let key = match crate::platform::providers::get_account_secret(&target) {
        Ok(k) => k,
        Err(_) if is_local_http => String::new(),
        Err(_) => return Err(format!("no {engine_id} API key configured (Settings → AI)")),
    };
    let configured_default_model = provider_cfg["defaultModel"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            provider_cfg["models"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|v| v.as_str().or_else(|| v["id"].as_str()))
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| default_provider_model(engine_id));
    let model = override_model
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(configured_default_model);
    let api_format = provider_cfg["apiFormat"]
        .as_str()
        .unwrap_or(if engine_id == "anthropic" {
            "anthropic"
        } else {
            "openai"
        });
    if api_format == "anthropic" {
        if configured_base == "https://api.anthropic.com" {
            Ok(Box::new(crate::ai::chat::Anthropic::new(&key, model)))
        } else {
            Ok(Box::new(crate::ai::chat::Anthropic::with_base_url(
                configured_base,
                &key,
                model,
            )))
        }
    } else if engine_id == "openai" && configured_base == "https://api.openai.com" {
        Ok(Box::new(crate::ai::chat::OpenAiCompat::openai(&key, model)))
    } else if engine_id == "xai" && configured_base == "https://api.x.ai" {
        Ok(Box::new(crate::ai::chat::OpenAiCompat::xai(&key, model)))
    } else {
        Ok(Box::new(crate::ai::chat::OpenAiCompat::custom(
            configured_base,
            &key,
            model,
        )))
    }
}

fn build_provider_engine(
    ai: &Arc<Mutex<crate::ai::AiState>>,
    data_dir: &std::path::Path,
    settings: &AiSettings,
    engine_id: &str,
    override_model: Option<&str>,
) -> Result<Box<dyn crate::ai::ChatEngine>, String> {
    if engine_id == "local" {
        let mut ai = ai.lock().map_err(|_| "ai poisoned")?;
        let tier = ai.effective_tier(settings.tier_override.as_deref());
        let engine = ai.local_engine(tier).map_err(|e| e.to_string())?;
        return Ok(Box::new(engine));
    }
    if engine_id == "chatgpt" {
        let stored = crate::ai::siwc::ensure_fresh_access(data_dir).map_err(|e| e.to_string())?;
        let model = override_model
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .or_else(|| {
                let m = stored.model.trim();
                (!m.is_empty()).then_some(m)
            })
            .ok_or_else(|| {
                "no ChatGPT model selected — refresh models in Settings -> AI".to_string()
            })?;
        return Ok(Box::new(crate::ai::chat::Responses::new(
            stored.access,
            model,
        )));
    }
    build_byo_provider_engine(settings, engine_id, override_model)
}

/// Runs the streaming task with the FR-24 fallback chain: chosen engine →
/// configured fallback engine (default: local model) with a visible notice.
fn run_ai_task(
    ai: &Arc<Mutex<crate::ai::AiState>>,
    data_dir: &std::path::Path,
    settings: &AiSettings,
    is_writing_task: bool,
    passes: &[Vec<crate::ai::Msg>],
    reduce: bool,
    on_event: &tauri::ipc::Channel<AiEvent>,
) -> Result<String, String> {
    let result = run_ai_task_inner(
        ai,
        data_dir,
        settings,
        is_writing_task,
        passes,
        reduce,
        on_event,
    );
    if let Err(raw) = &result {
        let engine = if is_writing_task {
            settings
                .writing_engine_id
                .as_deref()
                .unwrap_or(&settings.engine_id)
        } else {
            &settings.engine_id
        };
        let f = crate::ai::errors::classify(engine, raw);
        crate::platform::applog::record("error", format!("AI task failed ({}): {raw}", f.kind));
        let _ = on_event.send(AiEvent::Error {
            kind: f.kind.to_string(),
            message: f.message,
            action: f.action.map(str::to_string),
        });
    }
    result
}

fn run_ai_task_inner(
    ai: &Arc<Mutex<crate::ai::AiState>>,
    data_dir: &std::path::Path,
    settings: &AiSettings,
    is_writing_task: bool,
    passes: &[Vec<crate::ai::Msg>],
    reduce: bool,
    on_event: &tauri::ipc::Channel<AiEvent>,
) -> Result<String, String> {
    if !settings.enabled {
        return Err("AI is disabled".into());
    }

    fn run_passes(
        engine: &dyn crate::ai::ChatEngine,
        passes: &[Vec<crate::ai::Msg>],
        reduce: bool,
        on_event: &tauri::ipc::Channel<AiEvent>,
    ) -> Result<String, String> {
        let mut parts = Vec::new();
        for pass in passes {
            parts.push(
                engine
                    .stream_chat(pass, &mut |d| {
                        let _ = on_event.send(AiEvent::Delta {
                            text: d.to_string(),
                        });
                    })
                    .map_err(|e| e.to_string())?,
            );
        }
        if reduce && parts.len() > 1 {
            engine
                .stream_chat(
                    &crate::ai::prompts::summarize_reduce_messages(&parts),
                    &mut |d| {
                        let _ = on_event.send(AiEvent::Delta {
                            text: d.to_string(),
                        });
                    },
                )
                .map_err(|e| e.to_string())
        } else {
            Ok(parts.join("\n\n"))
        }
    }

    let chosen_engine_id = if is_writing_task {
        settings
            .writing_engine_id
            .as_deref()
            .unwrap_or(&settings.engine_id)
    } else {
        &settings.engine_id
    };
    let chosen_model = if is_writing_task && settings.writing_engine_id.is_some() {
        settings
            .writing_model
            .as_deref()
            .or(settings.model.as_deref())
    } else {
        settings.model.as_deref()
    };

    if chosen_engine_id == "local" {
        let engine = build_provider_engine(ai, data_dir, settings, "local", None)?;
        return run_passes(engine.as_ref(), passes, reduce, on_event);
    }

    let primary_res = build_provider_engine(ai, data_dir, settings, chosen_engine_id, chosen_model)
        .and_then(|engine| run_passes(engine.as_ref(), passes, reduce, on_event));

    match primary_res {
        Ok(text) => Ok(text),
        Err(byo_err) => {
            let fb_id = settings.fallback_engine_id.as_str();
            if fb_id == "none" || fb_id == chosen_engine_id {
                return Err(byo_err);
            }
            let fb_engine = build_provider_engine(ai, data_dir, settings, fb_id, None)
                .map_err(|fb_err| format!("{byo_err}; fallback ({fb_id}) unavailable: {fb_err}"))?;
            let fb_label = if fb_id == "local" {
                "the local model".to_string()
            } else {
                format!("fallback provider '{fb_id}'")
            };
            let _ = on_event.send(AiEvent::Notice {
                text: format!("{chosen_engine_id} API unreachable — used {fb_label} instead"),
            });
            run_passes(fb_engine.as_ref(), passes, reduce, on_event)
        }
    }
}

/// Summarizes a thread on-device (FR-21): streams incrementally, works
/// offline, respects the context budget (chunked map-reduce).
#[tauri::command]
pub async fn ai_summarize(
    state: State<'_, AppState>,
    thread_id: String,
    on_event: tauri::ipc::Channel<AiEvent>,
) -> CmdResult<()> {
    let (transcript, settings, key) = {
        let st = lock_store(&state)?;
        let transcript = thread_transcript(&st, &thread_id)?;
        let key = queries::thread_summary_key(st.conn(), &thread_id).map_err(|e| e.to_string())?;
        (transcript, ai_settings_from_conn(st.conn()), key)
    };
    let ai = Arc::clone(state.inner().ai_ref());
    let data_dir = state.inner().data_dir.clone();
    let passes = crate::ai::prompts::summarize_messages(&transcript);
    let engine = settings.engine_id.clone();
    let model = settings.model.clone();
    let summary = tauri::async_runtime::spawn_blocking(move || {
        let text = run_ai_task(&ai, &data_dir, &settings, false, &passes, true, &on_event)?;
        let _ = on_event.send(AiEvent::Done);
        Ok::<String, String>(text)
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Some((account_id, fingerprint)) = key {
        if !summary.trim().is_empty() {
            let st = lock_store(&state)?;
            let _ = queries::save_thread_summary(
                st.conn(),
                account_id,
                &thread_id,
                &fingerprint,
                summary.trim(),
                &engine,
                model.as_deref(),
            );
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- calendar

/// Invite events overlapping `[from_ms, to_ms)` (FR-38, Calendar view).
#[tauri::command]
pub async fn calendar_events(
    state: State<'_, AppState>,
    from_ms: i64,
    to_ms: i64,
) -> CmdResult<Vec<crate::calendar::EventRow>> {
    let st = lock_store(&state)?;
    crate::calendar::list_events(st.conn(), from_ms, to_ms).map_err(|e| e.to_string())
}

struct CalendarCandidate {
    id: i64,
    folder: String,
    uid: u32,
    subject: Option<String>,
    message_id: Option<String>,
}

pub(crate) fn refresh_calendar_for_account<T: crate::mail::transport::MailTransport>(
    t: &mut T,
    store: &Store,
    account_id: i64,
    now: i64,
) -> Result<usize, String> {
    let since = now - 30 * 86_400_000;
    let candidates: Vec<CalendarCandidate> = {
        let mut stmt = store
            .conn()
            .prepare(
                "SELECT m.id, f.name, m.uid, m.subject, m.message_id
                 FROM messages m
                 JOIN folders f ON f.id = m.folder_id
                 WHERE m.account_id = ?1
                   AND m.body_text IS NULL AND m.body_html IS NULL
                   AND COALESCE(m.date_recv, m.date_sent, 0) >= ?2
                   AND COALESCE(f.role, '') NOT IN ('trash', 'junk', 'drafts')
                   AND NOT EXISTS (SELECT 1 FROM calendar_events ce WHERE ce.message_id = m.id)
                   AND (
                     LOWER(COALESCE(m.headers_json, '')) LIKE '%text/calendar%'
                     OR LOWER(COALESCE(m.headers_json, '')) LIKE '%multipart/mixed%'
                     OR LOWER(COALESCE(m.headers_json, '')) LIKE '%multipart/alternative%'
                     OR LOWER(COALESCE(m.headers_json, '')) LIKE '%multipart/related%'
                     OR LOWER(COALESCE(m.subject, '')) LIKE '%invitation%'
                     OR LOWER(COALESCE(m.subject, '')) LIKE '%invite%'
                     OR LOWER(COALESCE(m.subject, '')) LIKE '%meeting%'
                   )
                 ORDER BY COALESCE(m.date_recv, m.date_sent, 0) DESC
                 LIMIT 25",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![account_id, since], |r| {
                Ok(CalendarCandidate {
                    id: r.get(0)?,
                    folder: r.get(1)?,
                    uid: r.get::<_, i64>(2)? as u32,
                    subject: r.get(3)?,
                    message_id: r.get(4)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    let mut fetched = 0usize;
    let mut selected: Option<String> = None;
    for c in candidates {
        if selected.as_deref() != Some(c.folder.as_str()) {
            if t.select(&c.folder).is_err() {
                continue;
            }
            selected = Some(c.folder);
        }
        if let Ok(Some(body)) = t.fetch_body(c.uid) {
            if sync::store_fetched_body(
                store.conn(),
                c.id,
                c.uid,
                c.subject.as_deref(),
                c.message_id.as_deref(),
                &body,
            )
            .is_ok()
            {
                fetched += 1;
            }
        }
    }
    Ok(fetched)
}

/// Scans recent un-downloaded invite-like messages across enabled accounts,
/// fetches their bodies over IMAP, and ingests `.ics` invites (FR-38 Refresh).
#[tauri::command]
pub async fn calendar_refresh(state: State<'_, AppState>) -> CmdResult<usize> {
    let accounts = {
        let st = lock_store(&state)?;
        enabled_accounts(st.conn())
    };
    let profile_dir = state.inner().profile_dir();
    let total = tauri::async_runtime::spawn_blocking(move || -> Result<usize, String> {
        let store = Store::open(&profile_dir, crate::store::dek::DEFAULT_DEK_TARGET)
            .map_err(|e| e.to_string())?;
        let now = dao::now_ms();
        let mut fetched = 0usize;
        for acc in accounts {
            if let Ok(mut t) = connect(&acc) {
                fetched += refresh_calendar_for_account(&mut t, &store, acc.id, now).unwrap_or(0);
            }
        }
        Ok(fetched)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(total)
}

/// Invite card in the reader: events carried by one message.
#[tauri::command]
pub async fn message_invites(
    state: State<'_, AppState>,
    message_id: i64,
) -> CmdResult<Vec<crate::calendar::EventRow>> {
    let st = lock_store(&state)?;
    crate::calendar::events_for_message(st.conn(), message_id).map_err(|e| e.to_string())
}

/// RSVP (FR-38): sends an iMIP REPLY (RFC 5546/6047) to the organizer from
/// the invited account, then records our answer. Returns the PARTSTAT sent.
#[tauri::command]
pub async fn calendar_rsvp(
    state: State<'_, AppState>,
    event_id: i64,
    choice: String,
) -> CmdResult<String> {
    let partstat = crate::calendar::reply::partstat_for(&choice).ok_or("unknown RSVP choice")?;
    let (src, acc, summary, endpoint) = {
        let st = lock_store(&state)?;
        let src = crate::calendar::rsvp_source(st.conn(), event_id)
            .map_err(|e| e.to_string())?
            .ok_or("event not found")?;
        let acc = st
            .conn()
            .query_row(
                &format!("SELECT {ACCOUNT_COLS} FROM accounts WHERE id = ?1"),
                [src.account_id],
                map_account_row,
            )
            .map_err(|e| e.to_string())?;
        let summary: Option<String> = st
            .conn()
            .query_row(
                "SELECT summary FROM calendar_events WHERE id = ?1",
                [event_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let endpoint = crate::mail::smtp::smtp_endpoint_of(st.conn(), src.account_id)
            .map_err(|e| e.to_string())?;
        (src, acc, summary, endpoint)
    };
    let organizer = crate::calendar::reply::organizer_of(&src.raw_ics, &src.uid)
        .ok_or("this invite has no organizer to reply to")?;
    let dtstamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let ics = crate::calendar::reply::build_reply(
        &src.raw_ics,
        &src.uid,
        &src.account_email,
        partstat,
        &dtstamp,
    )
    .ok_or("could not build the reply for this invite")?;
    let title = summary.unwrap_or_else(|| "Invitation".into());
    let verb = match partstat {
        "ACCEPTED" => "accepted",
        "TENTATIVE" => "tentatively accepted",
        _ => "declined",
    };
    let text = format!("{} has {verb} this invitation: {title}", src.account_email);
    let subject = format!(
        "{}: {title}",
        match partstat {
            "ACCEPTED" => "Accepted",
            "TENTATIVE" => "Tentative",
            _ => "Declined",
        }
    );
    let from = src.account_email.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let raw = crate::mail::smtp::compose_imip_reply(&from, &organizer, &subject, &text, &ics)
            .map_err(|e| e.to_string())?;
        let secret = providers::get_account_secret(&acc.credential_ref)
            .map_err(|e| format!("credential read failed: {e}"))?;
        let user = acc
            .smtp_username
            .clone()
            .unwrap_or_else(|| acc.email.clone());
        if acc.auth_type == "oauth" {
            let token = refresh_oauth_access(&acc, &secret)?;
            crate::mail::smtp::submit(
                &endpoint.0,
                endpoint.1,
                &user,
                crate::mail::smtp::SmtpAuth::Xoauth2(token.expose_secret()),
                &from,
                &[organizer.as_str()],
                &raw,
            )
        } else {
            let pw = providers::normalize_app_password(&acc.provider, &secret);
            crate::mail::smtp::submit(
                &endpoint.0,
                endpoint.1,
                &user,
                crate::mail::smtp::SmtpAuth::Password(&pw),
                &from,
                &[organizer.as_str()],
                &raw,
            )
        }
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    let st = lock_store(&state)?;
    crate::calendar::set_my_partstat(st.conn(), src.account_id, &src.uid, partstat)
        .map_err(|e| e.to_string())?;
    Ok(partstat.to_string())
}

/// Cached summary for an unchanged thread (A-3): shown instantly on reopen,
/// with Regenerate. `None` when absent or the thread changed since.
#[tauri::command]
pub async fn ai_summary_cached(
    state: State<'_, AppState>,
    thread_id: String,
) -> CmdResult<Option<queries::CachedSummary>> {
    let st = lock_store(&state)?;
    queries::cached_thread_summary(st.conn(), &thread_id).map_err(|e| e.to_string())
}

/// Drafts a reply from thread context + instruction (FR-22): streams into
/// the composer as editable text; nothing is ever sent automatically.
#[tauri::command]
pub async fn ai_draft_reply(
    state: State<'_, AppState>,
    thread_id: String,
    instruction: String,
    on_event: tauri::ipc::Channel<AiEvent>,
) -> CmdResult<()> {
    let (transcript, account_email, settings) = {
        let st = lock_store(&state)?;
        let transcript = thread_transcript(&st, &thread_id)?;
        let account_email = queries::thread_messages(st.conn(), &thread_id)
            .ok()
            .and_then(|m| m.first().map(|m| m.account_id))
            .and_then(|id| {
                st.conn()
                    .query_row("SELECT email FROM accounts WHERE id = ?1", [id], |r| {
                        r.get::<_, String>(0)
                    })
                    .ok()
            })
            .unwrap_or_default();
        (transcript, account_email, ai_settings_from_conn(st.conn()))
    };
    let ai = Arc::clone(state.inner().ai_ref());
    let data_dir = state.inner().data_dir.clone();
    let msgs = crate::ai::prompts::draft_messages(&transcript, &instruction, &account_email);
    tauri::async_runtime::spawn_blocking(move || {
        run_ai_task(&ai, &data_dir, &settings, true, &[msgs], false, &on_event)?;
        let _ = on_event.send(AiEvent::Done);
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(())
}

fn resolve_sender_email(store: &Store, account_id: Option<i64>) -> String {
    if let Some(id) = account_id {
        if let Ok(email) =
            store
                .conn()
                .query_row("SELECT email FROM accounts WHERE id = ?1", [id], |r| {
                    r.get::<_, String>(0)
                })
        {
            return email;
        }
    }
    store
        .conn()
        .query_row("SELECT email FROM accounts ORDER BY id LIMIT 1", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap_or_else(|_| "user".into())
}

/// Generates a fresh email body in the composer (no thread needed, FR-22).
#[tauri::command]
pub async fn ai_compose_draft(
    state: State<'_, AppState>,
    account_id: Option<i64>,
    instruction: String,
    subject: String,
    recipient: String,
    current_body: String,
    on_event: tauri::ipc::Channel<AiEvent>,
) -> CmdResult<()> {
    if instruction.trim().is_empty() {
        return Err("Enter an instruction for AI draft generation".into());
    }
    let (account_email, settings) = {
        let st = lock_store(&state)?;
        (
            resolve_sender_email(&st, account_id),
            ai_settings_from_conn(st.conn()),
        )
    };
    let ai = Arc::clone(state.inner().ai_ref());
    let data_dir = state.inner().data_dir.clone();
    let msgs = crate::ai::prompts::compose_draft_messages(
        &instruction,
        &subject,
        &recipient,
        &current_body,
        &account_email,
    );
    tauri::async_runtime::spawn_blocking(move || {
        run_ai_task(&ai, &data_dir, &settings, true, &[msgs], false, &on_event)?;
        let _ = on_event.send(AiEvent::Done);
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(())
}

/// Rewrites existing composer text in a chosen mode (`shorter`, `formal`,
/// `friendlier`, `fix_grammar`, or `polish`).
#[tauri::command]
pub async fn ai_rewrite_text(
    state: State<'_, AppState>,
    account_id: Option<i64>,
    text: String,
    mode: String,
    on_event: tauri::ipc::Channel<AiEvent>,
) -> CmdResult<()> {
    if text.trim().is_empty() {
        return Err("Write some text in the message body first".into());
    }
    let (account_email, settings) = {
        let st = lock_store(&state)?;
        (
            resolve_sender_email(&st, account_id),
            ai_settings_from_conn(st.conn()),
        )
    };
    let ai = Arc::clone(state.inner().ai_ref());
    let data_dir = state.inner().data_dir.clone();
    let msgs = crate::ai::prompts::rewrite_text_messages(&text, &mode, &account_email);
    tauri::async_runtime::spawn_blocking(move || {
        run_ai_task(&ai, &data_dir, &settings, true, &[msgs], false, &on_event)?;
        let _ = on_event.send(AiEvent::Done);
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(())
}

// --------------------------------------------------------------------- MCP

/// Returns the running executable path and resolved config paths for MCP clients
/// so Settings -> MCP can build an accurate Universal Default Subagent Prompt.
#[tauri::command]
pub async fn mcp_info(state: State<'_, AppState>) -> CmdResult<serde_json::Value> {
    let _ = state;
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(serde_json::json!({
        "exe_path": exe,
        "clients": crate::mcp::register::all_config_paths(),
    }))
}

/// One-click registration into an MCP client's config (FR-26): .bak backup,
/// unknown keys preserved. The client needs a restart to pick it up.
#[tauri::command]
pub async fn mcp_register(state: State<'_, AppState>, client: String) -> CmdResult<String> {
    let client = crate::mcp::register::Client::parse(&client)
        .ok_or_else(|| format!("unknown client {client}"))?;
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .to_string();
    let path = crate::mcp::register::register(client, &exe)?;
    let st = lock_store(&state)?;
    dao::audit(
        st.conn(),
        "user",
        "mcp_register",
        serde_json::json!({ "client": client.label(), "path": path }),
    )
    .map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

/// One audit trail row: (id, at, actor, action, detail json).
pub type AuditTailRow = (i64, i64, String, String, String);

/// Audit tail for Settings → MCP (FR-27 AC).
#[tauri::command]
pub async fn mcp_audit_tail(
    state: State<'_, AppState>,
    limit: Option<i64>,
) -> CmdResult<Vec<AuditTailRow>> {
    let st = lock_store(&state)?;
    dao::audit_tail(st.conn(), limit.unwrap_or(100)).map_err(|e| e.to_string())
}

// -------------------------------------------------------------- diagnostics

#[derive(serde::Serialize)]
pub struct AccountUnreadDiagView {
    pub account_id: i64,
    pub email: String,
    pub local_unread: i64,
    pub server_unseen: Option<i64>,
    pub server_messages: Option<i64>,
    pub idle_active: bool,
}

#[tauri::command]
pub async fn diagnostics_unread(
    state: State<'_, AppState>,
) -> CmdResult<Vec<AccountUnreadDiagView>> {
    let rows = {
        let st = lock_store(&state)?;
        queries::diagnostics_unread(st.conn()).map_err(|e| e.to_string())?
    };
    let active = state
        .inner()
        .idle_active
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();
    Ok(rows
        .into_iter()
        .map(|r| AccountUnreadDiagView {
            idle_active: active.contains(&r.account_id),
            account_id: r.account_id,
            email: r.email,
            local_unread: r.local_unread,
            server_unseen: r.server_unseen,
            server_messages: r.server_messages,
        })
        .collect())
}

/// Session host list (FR-32 evidence): every remote host this process
/// contacted, in-process only (D-015: never leaves the machine).
#[tauri::command]
pub async fn diagnostics_hosts(state: State<'_, AppState>) -> CmdResult<Vec<String>> {
    let _ = state;
    Ok(crate::platform::netlog::hosts())
}

/// Storage usage (Phase-5 diagnostics): DB + models, in bytes.
#[derive(serde::Serialize)]
pub struct StorageUsage {
    pub db_bytes: u64,
    pub models_bytes: u64,
}

#[tauri::command]
pub async fn storage_usage(state: State<'_, AppState>) -> CmdResult<StorageUsage> {
    let dir = state.inner().data_dir.clone();
    let db = std::fs::metadata(dir.join("profile").join(crate::store::DB_FILE))
        .map(|m| m.len())
        .unwrap_or(0);
    let models = {
        let ai = state.inner().ai.lock().map_err(|_| "ai poisoned")?;
        crate::ai::manager::disk_usage(&ai.model_dir)
    };
    Ok(StorageUsage {
        db_bytes: db,
        models_bytes: models,
    })
}

/// One log-buffer row for the Diagnostics viewer (Phase 5, D-042).
#[derive(serde::Serialize)]
pub struct LogLine {
    pub ts: u64,
    pub level: &'static str,
    pub msg: String,
}

/// The in-app log ring buffer, oldest first (in-memory only, D-042).
#[tauri::command]
pub async fn diagnostics_logs() -> CmdResult<Vec<LogLine>> {
    Ok(crate::platform::applog::tail()
        .into_iter()
        .map(|(ts, level, msg)| LogLine { ts, level, msg })
        .collect())
}

/// Clears the in-app log buffer (user action from the Diagnostics viewer).
#[tauri::command]
pub async fn diagnostics_clear_logs() -> CmdResult<()> {
    crate::platform::applog::clear();
    Ok(())
}

/// Cache prune (Phase 5): deletes partial model downloads (`.part` — the
/// resumable prefixes of interrupted downloads, spec §11). Returns bytes
/// reclaimed. The encrypted mail DB is the offline cache and is never
/// pruned from the UI (D-043).
#[tauri::command]
pub async fn prune_cache(state: State<'_, AppState>) -> CmdResult<u64> {
    let dir = {
        let ai = state.inner().ai.lock().map_err(|_| "ai poisoned")?;
        ai.model_dir.clone()
    };
    let freed = crate::ai::manager::prune_partials(&dir);
    if freed > 0 {
        crate::platform::applog::record(
            "info",
            format!("pruned {freed} bytes of partial downloads"),
        );
    }
    Ok(freed)
}

// -------------------------------------------------- Phase D: templates, rules, block/screener

#[tauri::command]
pub fn list_templates(
    state: State<'_, AppState>,
    account_id: Option<i64>,
) -> CmdResult<Vec<dao::TemplateRow>> {
    let st = lock_store(&state)?;
    dao::list_templates(st.conn(), account_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn upsert_template(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<i64>,
    account_id: Option<i64>,
    name: String,
    subject: String,
    body_text: String,
) -> CmdResult<i64> {
    let tid = {
        let st = lock_store(&state)?;
        dao::upsert_template(st.conn(), id, account_id, &name, &subject, &body_text)
            .map_err(|e| e.to_string())?
    };
    let _ = app.emit("store-changed", ());
    Ok(tid)
}

#[tauri::command]
pub fn delete_template(app: AppHandle, state: State<'_, AppState>, id: i64) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        dao::delete_template(st.conn(), id).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("store-changed", ());
    Ok(())
}

#[tauri::command]
pub fn list_rules(
    state: State<'_, AppState>,
    account_id: Option<i64>,
) -> CmdResult<Vec<dao::RuleRow>> {
    let st = lock_store(&state)?;
    dao::list_rules(st.conn(), account_id).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn upsert_rule(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<i64>,
    account_id: Option<i64>,
    name: String,
    enabled: bool,
    match_json: String,
    action_json: String,
    position: Option<i64>,
) -> CmdResult<i64> {
    let _: crate::mail::rules::RuleMatch =
        serde_json::from_str(&match_json).map_err(|e| format!("invalid match_json: {e}"))?;
    let _: crate::mail::rules::RuleAction =
        serde_json::from_str(&action_json).map_err(|e| format!("invalid action_json: {e}"))?;
    let rid = {
        let st = lock_store(&state)?;
        dao::upsert_rule(
            st.conn(),
            id,
            account_id,
            &name,
            enabled,
            &match_json,
            &action_json,
            position.unwrap_or(0),
        )
        .map_err(|e| e.to_string())?
    };
    let _ = app.emit("store-changed", ());
    Ok(rid)
}

#[tauri::command]
pub fn delete_rule(app: AppHandle, state: State<'_, AppState>, id: i64) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        dao::delete_rule(st.conn(), id).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("store-changed", ());
    Ok(())
}

#[tauri::command]
pub fn test_rule_against_inbox(
    state: State<'_, AppState>,
    account_id: Option<i64>,
    match_json: String,
) -> CmdResult<Vec<crate::mail::rules::RulePreviewHit>> {
    let rule_match: crate::mail::rules::RuleMatch =
        serde_json::from_str(&match_json).map_err(|e| format!("invalid match_json: {e}"))?;
    let st = lock_store(&state)?;
    crate::mail::rules::test_rule_against_inbox(st.conn(), account_id, &rule_match, 25)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn block_sender(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: i64,
    email: String,
) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        dao::block_sender(st.conn(), account_id, &email).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("store-changed", ());
    Ok(())
}

#[tauri::command]
pub fn unblock_sender(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: i64,
    email: String,
) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        dao::unblock_sender(st.conn(), account_id, &email).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("store-changed", ());
    Ok(())
}

#[tauri::command]
pub fn screen_sender(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: i64,
    email: String,
    decision: i64,
) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        dao::screen_sender(st.conn(), account_id, &email, decision).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("store-changed", ());
    Ok(())
}

#[tauri::command]
pub fn list_blocked_senders(
    state: State<'_, AppState>,
    account_id: Option<i64>,
) -> CmdResult<Vec<dao::SenderPolicyRow>> {
    let st = lock_store(&state)?;
    dao::list_blocked_senders(st.conn(), account_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_screener_senders(
    state: State<'_, AppState>,
    account_id: Option<i64>,
) -> CmdResult<Vec<dao::SenderPolicyRow>> {
    let st = lock_store(&state)?;
    dao::list_screener_senders(st.conn(), account_id).map_err(|e| e.to_string())
}

// -------------------------------------------------- Phase G: local snooze

#[tauri::command]
pub fn snooze_thread(
    app: AppHandle,
    state: State<'_, AppState>,
    thrid: String,
    snoozed_until_ms: i64,
    return_on_reply: Option<bool>,
) -> CmdResult<()> {
    let now = dao::now_ms();
    if snoozed_until_ms <= now {
        return Err("Snooze time must be in the future".into());
    }
    {
        let st = lock_store(&state)?;
        dao::set_snooze(
            st.conn(),
            &thrid,
            snoozed_until_ms,
            return_on_reply.unwrap_or(true),
        )
        .map_err(|e| e.to_string())?;
    }
    let _ = app.emit("store-changed", ());
    Ok(())
}

#[tauri::command]
pub fn unsnooze_thread(app: AppHandle, state: State<'_, AppState>, thrid: String) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        dao::unsnooze_thread(st.conn(), &thrid).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("store-changed", ());
    Ok(())
}

#[tauri::command]
pub fn dismiss_snooze_chip(
    app: AppHandle,
    state: State<'_, AppState>,
    thrid: String,
) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        dao::dismiss_snooze_chip(st.conn(), &thrid).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("store-changed", ());
    Ok(())
}

// -------------------------------------------------- Phase E: data export, backup, default app

#[tauri::command]
pub fn export_mbox(
    state: State<'_, AppState>,
    account_id: Option<i64>,
    dest_path: String,
) -> CmdResult<usize> {
    let st = lock_store(&state)?;
    let mut stmt = st
        .conn()
        .prepare(
            "SELECT from_json, COALESCE(subject, ''), COALESCE(date_recv, date_sent, 0),
                    COALESCE(body_text, snippet, '')
             FROM messages
             WHERE (?1 IS NULL OR account_id = ?1)
             ORDER BY COALESCE(date_recv, date_sent, 0) ASC",
        )
        .map_err(|e| e.to_string())?;
    let mut out = String::new();
    let mut count = 0usize;
    let rows = stmt
        .query_map(rusqlite::params![account_id], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        let (from_json, subject, ts_ms, body) = row.map_err(|e| e.to_string())?;
        let sender = from_json
            .and_then(|j| serde_json::from_str::<Vec<dao::Addr>>(&j).ok())
            .and_then(|v| v.into_iter().next())
            .map(|a| a.email)
            .unwrap_or_else(|| "unknown@local".into());
        let dt = chrono::DateTime::from_timestamp_millis(ts_ms)
            .map(|d| d.to_rfc2822())
            .unwrap_or_else(|| "Thu, 01 Jan 1970 00:00:00 +0000".into());
        out.push_str(&format!(
            "From {sender} {dt}\nFrom: {sender}\nSubject: {subject}\nDate: {dt}\n\n"
        ));
        for line in body.lines() {
            if line.starts_with("From ") {
                out.push('>');
            }
            out.push_str(line);
            out.push('\n');
        }
        out.push('\n');
        count += 1;
    }
    std::fs::write(&dest_path, out).map_err(|e| e.to_string())?;
    Ok(count)
}

#[tauri::command]
pub fn backup_encrypted_db(state: State<'_, AppState>, dest_path: String) -> CmdResult<u64> {
    let dir = state.inner().data_dir.clone();
    let src = dir.join("profile").join(crate::store::DB_FILE);
    {
        let st = lock_store(&state)?;
        let _ = st.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }
    let bytes = std::fs::copy(&src, &dest_path).map_err(|e| e.to_string())?;
    Ok(bytes)
}

#[tauri::command]
pub fn open_windows_default_apps() -> CmdResult<()> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", "ms-settings:defaultapps"])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Esc handler in the panel webview (FR-28).
#[tauri::command]
pub async fn hide_panel(app: AppHandle) -> CmdResult<()> {
    crate::platform::shell::hide_panel(&app).map_err(|e| e.to_string())
}

// -------------------------------------------------------------------- seed

/// Demo data for `--e2e-seed` (V-3.1): a disabled account (the driver must
/// not try to reach a real server from tests) with deterministic threads
/// covering the important/other split, unread/starred mix, and one HTML body
/// that exercises the sanitize pipeline. Idempotent: the profile persists
/// across runs, so a second launch must not duplicate the demo account.
pub fn seed_demo(store: &Store) -> i64 {
    let conn = store.conn();
    if let Ok(existing) = conn.query_row(
        "SELECT id FROM accounts WHERE credential_ref = 'cracktivity.e2e.seed' LIMIT 1",
        [],
        |r| r.get::<_, i64>(0),
    ) {
        return existing;
    }
    let account = dao::add_account(
        conn,
        &dao::NewAccount {
            provider: "imap",
            email: "demo@example.com",
            display_name: Some("Demo Account"),
            auth_type: "app_password",
            credential_ref: "cracktivity.e2e.seed",
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
        },
    )
    .unwrap();
    conn.execute("UPDATE accounts SET enabled = 0 WHERE id = ?1", [account])
        .unwrap();
    let folder = dao::upsert_folder(
        conn,
        account,
        "INBOX",
        Some("inbox"),
        &dao::FolderUpsert {
            uidvalidity: 1,
            uidnext: 100,
            highestmodseq: None,
        },
    )
    .unwrap()
    .unwrap();

    let now = dao::now_ms();
    // (uid, thrid, subject, from name/email, to, unread, starred, importance,
    //  minutes ago, body text, html)
    type SeedRow = (
        u32,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        bool,
        bool,
        &'static str,
        i64,
        Option<&'static str>,
        Option<&'static str>,
    );
    let seed_rows: Vec<SeedRow> = vec![
        (
            1,
            "seed-personal",
            "Lunch on Friday?",
            "Priya",
            "priya@example.org",
            "demo@example.com",
            true,
            false,
            "important",
            8,
            Some("Same place as last time? 12:30 works for me."),
            None,
        ),
        (
            2,
            "seed-personal",
            "Re: Lunch on Friday?",
            "Demo",
            "demo@example.com",
            "priya@example.org",
            false,
            false,
            "important",
            5,
            Some("Perfect, see you there."),
            None,
        ),
        (
            3,
            "seed-newsletter",
            "This week in Rust",
            "Rust Weekly",
            "news@rust.example",
            "demo@example.com",
            true,
            false,
            "other",
            30,
            Some("Issue #900: async closures, crates, and jobs."),
            None,
        ),
        (
            4,
            "seed-receipt",
            "Your receipt from Grocer",
            "Grocer",
            "receipts@grocer.example",
            "demo@example.com",
            false,
            false,
            "other",
            120,
            Some("Order #12345 — $42.10. Thanks for shopping!"),
            None,
        ),
        (
            5,
            "seed-html",
            "Quarterly report attached",
            "Bank Statements",
            "statements@bank.example",
            "demo@example.com",
            true,
            true,
            "important",
            240,
            Some("Your quarterly statement is ready."),
            Some(
                r#"<p>Your <b>Q3 statement</b> is ready.</p><script>alert('evil')</script><img src="https://tracker.example/px.gif"><a href="https://bank.example/s?utm_source=mail&token=9">View statement</a>"#,
            ),
        ),
        (
            6,
            "seed-code",
            "Your sign-in code",
            "Service",
            "no-reply@service.example",
            "demo@example.com",
            true,
            false,
            "important",
            2,
            Some("Your verification code is 451902."),
            None,
        ),
    ];

    let batch: Vec<dao::NewMessage> = seed_rows
        .iter()
        .map(
            |(
                uid,
                thrid,
                subject,
                from_name,
                from_email,
                to,
                unread,
                starred,
                importance,
                mins_ago,
                _body,
                _html,
            )| {
                let mut flags = if *unread {
                    vec![]
                } else {
                    vec!["\\Seen".to_string()]
                };
                if *starred {
                    flags.push("\\Flagged".into());
                }
                dao::NewMessage {
                    uid: *uid,
                    message_id: Some(format!("<{uid}.demo@example.com>")),
                    in_reply_to: None,
                    references_raw: None,
                    subject: Some((*subject).into()),
                    from: Some(vec![dao::Addr {
                        name: Some((*from_name).into()),
                        email: (*from_email).into(),
                    }]),
                    to: Some(vec![dao::Addr {
                        name: None,
                        email: (*to).into(),
                    }]),
                    cc: None,
                    date_sent: Some(now - mins_ago * 60_000),
                    date_recv: Some(now - mins_ago * 60_000),
                    size: Some(2048),
                    flags,
                    list_unsubscribe: (*importance == "other")
                        .then(|| "<https://x.example/u>".into()),
                    list_unsub_post: None,
                    headers_json: None,
                    thrid: Some((*thrid).into()),
                    x_gm_msgid: None,
                    importance: Some((*importance).into()),
                    importance_reasons: vec!["seed".into()],
                }
            },
        )
        .collect();
    dao::insert_messages(conn, account, folder.id, &batch).unwrap();

    // Bodies land through the same lazy-body path the sync engine uses.
    for (uid, _, _, _, _, _, _, _, _, _, body, html) in &seed_rows {
        if body.is_some() || html.is_some() {
            if let Some(id) = dao::message_id_by_uid(conn, folder.id, *uid).unwrap() {
                let snippet = body.unwrap_or("");
                dao::set_body(
                    conn,
                    id,
                    *body,
                    *html,
                    &snippet.chars().take(160).collect::<String>(),
                )
                .unwrap();
            }
        }
    }

    // Seed Smart View special-use folders (`sent`, `drafts`, `archive`, `junk`,
    // `trash`) with isolated threads so Unified/Account folder views & search
    // scopes have offline fixture rows without altering Inbox counts (unread=4,
    // all=5, important=3).
    let special_seeds: &[(&str, &str, &str, &str, &str, &str, &str)] = &[
        (
            "Sent",
            "sent",
            "seed-sent-1",
            "Q4 engineering roadmap",
            "demo@example.com",
            "alex@example.org",
            "Sharing the updated milestone schedule for Q4.",
        ),
        (
            "Drafts",
            "drafts",
            "seed-draft-1",
            "Draft: Budget follow-up",
            "demo@example.com",
            "finance@example.org",
            "Working notes for tomorrow's budget sync.",
        ),
        (
            "Archive",
            "archive",
            "seed-archive-1",
            "2025 Tax Summary",
            "tax@advisor.example",
            "demo@example.com",
            "Archived annual summary statement for 2025.",
        ),
        (
            "Spam",
            "junk",
            "seed-spam-1",
            "Unclaimed sweepstakes alert",
            "promo@spam.example",
            "demo@example.com",
            "Suspicious offer automatically quarantined.",
        ),
        (
            "Trash",
            "trash",
            "seed-trash-1",
            "Expired weekend promo",
            "deals@shop.example",
            "demo@example.com",
            "Old newsletter moved to Trash.",
        ),
    ];
    for (idx, (fname, frole, thrid, subj, from_email, to_email, body_text)) in
        special_seeds.iter().enumerate()
    {
        let sf = dao::upsert_folder(
            conn,
            account,
            fname,
            Some(frole),
            &dao::FolderUpsert {
                uidvalidity: 10 + idx as u32,
                uidnext: 10,
                highestmodseq: None,
            },
        )
        .unwrap()
        .unwrap();
        let uid = (idx + 1) as u32;
        dao::insert_messages(
            conn,
            account,
            sf.id,
            &[dao::NewMessage {
                uid,
                message_id: Some(format!("<special-{idx}.demo@example.com>")),
                subject: Some((*subj).into()),
                from: Some(vec![dao::Addr {
                    name: None,
                    email: (*from_email).into(),
                }]),
                to: Some(vec![dao::Addr {
                    name: None,
                    email: (*to_email).into(),
                }]),
                date_sent: Some(now - (300 + idx as i64 * 30) * 60_000),
                date_recv: Some(now - (300 + idx as i64 * 30) * 60_000),
                size: Some(1024),
                flags: vec!["\\Seen".into()],
                thrid: Some((*thrid).into()),
                importance: Some("other".into()),
                importance_reasons: vec!["seed".into()],
                ..Default::default()
            }],
        )
        .unwrap();
        if let Some(id) = dao::message_id_by_uid(conn, sf.id, uid).unwrap() {
            dao::set_body(conn, id, Some(body_text), None, body_text).unwrap();
        }
    }
    account
}

/// Removes any synthetic `--e2e-seed` demo account (`credential_ref = 'cracktivity.e2e.seed'`)
/// and its cascaded folders/messages/threads so normal production runs never show
/// stock demo data even if `--e2e-seed` was previously run against the profile.
pub fn purge_demo(store: &Store) -> Result<usize, crate::store::StoreError> {
    let conn = store.conn();
    let deleted = conn.execute(
        "DELETE FROM accounts WHERE credential_ref = 'cracktivity.e2e.seed'",
        [],
    )?;
    Ok(deleted)
}

/// Removes temporary preview accounts (`credential_ref LIKE 'cracktivity.temp.%'`)
/// and all cascaded folders, emails, drafts, rules, templates, and sender stats.
pub fn clear_temp_preview(store: &Store) -> Result<usize, crate::store::StoreError> {
    let conn = store.conn();
    let deleted = conn.execute(
        "DELETE FROM accounts WHERE credential_ref LIKE 'cracktivity.temp.%'",
        [],
    )?;
    Ok(deleted)
}

/// Seeds 2 offline temporary preview accounts (`Personal (Temp)` + `Work (Temp)`)
/// with 6 rich Inbox emails (multi-message CC thread, HTML newsletter w/ tracker &
/// List-Unsubscribe, OTP security email, Screener sender, Incident postmortem,
/// HTML invoice), special folders, custom folders, Snooze, Waiting for reply, Draft,
/// Template, and Rule so every feature can be tested without connecting an account.
pub fn seed_temp_preview(store: &Store) -> Vec<i64> {
    let conn = store.conn();
    if let Ok(existing) = conn
        .prepare(
            "SELECT id FROM accounts WHERE credential_ref LIKE 'cracktivity.temp.%' ORDER BY id",
        )
        .and_then(|mut s| {
            s.query_map([], |r| r.get::<_, i64>(0))?
                .collect::<Result<Vec<_>, _>>()
        })
    {
        if !existing.is_empty() {
            return existing;
        }
    }

    let now = dao::now_ms();
    let personal = dao::add_account(
        conn,
        &dao::NewAccount {
            provider: "imap",
            email: "alex@temp.example",
            display_name: Some("Personal (Temp)"),
            auth_type: "app_password",
            credential_ref: "cracktivity.temp.personal",
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
        },
    )
    .unwrap();
    let work = dao::add_account(
        conn,
        &dao::NewAccount {
            provider: "imap",
            email: "alex.work@temp.example",
            display_name: Some("Work (Temp)"),
            auth_type: "app_password",
            credential_ref: "cracktivity.temp.work",
            imap_host: None,
            imap_port: None,
            smtp_host: None,
            smtp_port: None,
        },
    )
    .unwrap();

    for (acc_id, name, color, initials, sig) in [
        (
            personal,
            "Personal (Temp)",
            "#3b82f6",
            "PT",
            "—\nAlex · Temporary preview account",
        ),
        (
            work,
            "Work (Temp)",
            "#8b5cf6",
            "WT",
            "Best regards,\nAlex Thompson · Engineering (Temp)",
        ),
    ] {
        conn.execute("UPDATE accounts SET enabled = 0 WHERE id = ?1", [acc_id])
            .unwrap();
        let _ = dao::set_account_appearance(conn, acc_id, Some(name), Some(color), Some(initials));
        let _ = dao::set_account_signature(conn, acc_id, Some(sig));
    }

    let up = dao::FolderUpsert {
        uidvalidity: 1,
        uidnext: 100,
        highestmodseq: None,
    };
    let p_inbox = dao::upsert_folder(conn, personal, "INBOX", Some("inbox"), &up)
        .unwrap()
        .unwrap();
    let w_inbox = dao::upsert_folder(conn, work, "INBOX", Some("inbox"), &up)
        .unwrap()
        .unwrap();

    struct TempMsg<'a> {
        account: i64,
        folder: i64,
        uid: u32,
        thrid: &'a str,
        subject: &'a str,
        from_name: Option<&'a str>,
        from_email: &'a str,
        to: Vec<(&'a str, &'a str)>,
        cc: Vec<(&'a str, &'a str)>,
        in_reply_to: Option<&'a str>,
        msg_id: &'a str,
        unread: bool,
        starred: bool,
        importance: &'a str,
        mins_ago: i64,
        unsub: Option<&'a str>,
        text: &'a str,
        html: Option<&'a str>,
    }

    let msgs = vec![
        TempMsg {
            account: personal,
            folder: p_inbox.id,
            uid: 1,
            thrid: "temp-design-sync",
            subject: "Q4 Design Critique & Split View Notes",
            from_name: Some("Maya Lin"),
            from_email: "maya@design.example",
            to: vec![("Alex", "alex@temp.example")],
            cc: vec![("Sam Patel", "sam@team.example"), ("QA", "qa@team.example")],
            in_reply_to: None,
            msg_id: "<temp-1@design.example>",
            unread: false,
            starred: true,
            importance: "important",
            mins_ago: 65,
            unsub: None,
            text: "Hey Alex,\n\nQuick notes before today's review:\n- Dragging a thread or folder to an edge opens Split View.\n- Closing down to 1 pane returns to full-height normal mode.\n\nLet us know what you think!",
            html: Some(r#"<div style="font-family:Segoe UI,sans-serif;line-height:1.55"><p>Hey Alex,</p><p>Quick notes before today's review:</p><ul><li><strong>Split View:</strong> Drag any thread row, folder, or account to the window edge.</li><li><strong>Single Pane:</strong> Normal mode stays full height with zero extra chrome.</li></ul><p>Let us know what you think!</p></div>"#),
        },
        TempMsg {
            account: personal,
            folder: p_inbox.id,
            uid: 2,
            thrid: "temp-design-sync",
            subject: "Re: Q4 Design Critique & Split View Notes",
            from_name: Some("Sam Patel"),
            from_email: "sam@team.example",
            to: vec![("Maya Lin", "maya@design.example"), ("Alex", "alex@temp.example")],
            cc: vec![("QA", "qa@team.example")],
            in_reply_to: Some("<temp-1@design.example>"),
            msg_id: "<temp-2@team.example>",
            unread: true,
            starred: true,
            importance: "important",
            mins_ago: 12,
            unsub: None,
            text: "Agree with Maya — Reply All & CC chips look super crisp now. Ready to test dark-adapt and templates on this thread!",
            html: Some(r#"<div style="font-family:Segoe UI,sans-serif;line-height:1.55"><p>Agree with Maya &mdash; <strong>Reply All</strong> &amp; CC chips look super crisp now.</p><blockquote style="border-left:3px solid #3b82f6;padding-left:10px;color:#555;margin:8px 0">Dragging a thread or folder to an edge opens Split View.</blockquote><p>Ready to test dark-adapt, snooze, and templates on this thread!</p></div>"#),
        },
        TempMsg {
            account: personal,
            folder: p_inbox.id,
            uid: 3,
            thrid: "temp-digest-html",
            subject: "Weekly Product & CSS Architecture Digest #42",
            from_name: Some("Craft Digest"),
            from_email: "digest@news.example",
            to: vec![("Alex", "alex@temp.example")],
            cc: vec![],
            in_reply_to: None,
            msg_id: "<temp-3@news.example>",
            unread: true,
            starred: false,
            importance: "other",
            mins_ago: 90,
            unsub: Some("<https://news.example/unsubscribe?id=42>"),
            text: "Issue #42: Designing multi-pane desktop workspaces, flexbox height traps, and clean typography.",
            html: Some(r#"<div style="font-family:Segoe UI,sans-serif;max-width:560px"><div style="background:#eef4ff;border:1px solid #c7d9ff;border-radius:10px;padding:16px;margin-bottom:14px"><h2 style="margin:0 0 6px 0;font-size:18px;color:#1d4ed8">Craft Digest &middot; Issue #42</h2><p style="margin:0;color:#334155">Designing multi-pane workspaces without viewport height clipping.</p></div><table style="width:100%;border-collapse:collapse;margin-bottom:12px"><tr><td style="padding:8px;border:1px solid #e2e8f0"><strong>Spotlight</strong></td><td style="padding:8px;border:1px solid #e2e8f0">Container queries &amp; clean dark adaptation</td></tr><tr><td style="padding:8px;border:1px solid #e2e8f0"><strong>Privacy</strong></td><td style="padding:8px;border:1px solid #e2e8f0">Tracker pixels stripped cleanly before render</td></tr></table><img src="https://track.example/pixel.gif" width="1" height="1" alt=""><script>window.__blocked=1;</script><p><a href="https://news.example/article?utm_source=digest&ref=42">Read the full issue &rarr;</a></p></div>"#),
        },
        TempMsg {
            account: personal,
            folder: p_inbox.id,
            uid: 4,
            thrid: "temp-otp-alert",
            subject: "Your sign-in verification code: 739184",
            from_name: Some("CloudGuard Security"),
            from_email: "security@cloudguard.example",
            to: vec![("Alex", "alex@temp.example")],
            cc: vec![],
            in_reply_to: None,
            msg_id: "<temp-4@cloudguard.example>",
            unread: true,
            starred: false,
            importance: "important",
            mins_ago: 4,
            unsub: None,
            text: "Your one-time verification code is 739184. It expires in 10 minutes.",
            html: Some(r#"<div style="font-family:Segoe UI,sans-serif"><p>Use the code below to finish signing in:</p><div style="display:inline-block;padding:10px 18px;border-radius:8px;background:#f1f5f9;border:1px solid #cbd5e1;font-size:22px;font-weight:700;letter-spacing:4px">739184</div><p style="color:#64748b;font-size:12px">Temporary preview email &middot; expires in 10 minutes.</p></div>"#),
        },
        TempMsg {
            account: personal,
            folder: p_inbox.id,
            uid: 5,
            thrid: "temp-vendor-welcome",
            subject: "Supplier Onboarding Packet (First-time sender test)",
            from_name: Some("Jordan at Acme"),
            from_email: "jordan@vendor.example",
            to: vec![("Alex", "alex@temp.example")],
            cc: vec![],
            in_reply_to: None,
            msg_id: "<temp-5@vendor.example>",
            unread: true,
            starred: false,
            importance: "important",
            mins_ago: 180,
            unsub: None,
            text: "Hi Alex, attaching our supplier onboarding checklist so you can test Screener & Block Sender in Settings.",
            html: Some(r#"<div style="font-family:Segoe UI,sans-serif"><p>Hi Alex,</p><p>This first-time sender appears in <strong>Settings &rarr; Screener</strong> so you can test Allow / Block decisions and sender filtering.</p></div>"#),
        },
        TempMsg {
            account: work,
            folder: w_inbox.id,
            uid: 1,
            thrid: "temp-incident-postmortem",
            subject: "[Incident #408] Checkout Latency Postmortem & Action Items",
            from_name: Some("On-Call Bot"),
            from_email: "alerts@ops.example",
            to: vec![("Work", "alex.work@temp.example")],
            cc: vec![("Eng Leads", "eng-leads@ops.example")],
            in_reply_to: None,
            msg_id: "<temp-6@ops.example>",
            unread: true,
            starred: true,
            importance: "important",
            mins_ago: 24,
            unsub: None,
            text: "Summary: p99 checkout latency peaked at 1.8s between 09:10 and 09:22 UTC. Root cause mitigated.",
            html: Some(r#"<div style="font-family:Segoe UI,sans-serif"><h3>Incident #408 Summary</h3><table style="border-collapse:collapse;width:100%"><tr><th align="left" style="padding:6px;border-bottom:1px solid #cbd5e1">Metric</th><th align="left" style="padding:6px;border-bottom:1px solid #cbd5e1">Before</th><th align="left" style="padding:6px;border-bottom:1px solid #cbd5e1">After</th></tr><tr><td style="padding:6px">p99 Latency</td><td style="padding:6px">1,820 ms</td><td style="padding:6px">145 ms</td></tr><tr><td style="padding:6px">Error Rate</td><td style="padding:6px">2.1%</td><td style="padding:6px">0.0%</td></tr></table><p><strong>Next:</strong> Drag this Work thread to Split View side-by-side with Personal!</p></div>"#),
        },
        TempMsg {
            account: work,
            folder: w_inbox.id,
            uid: 2,
            thrid: "temp-cloud-invoice",
            subject: "Invoice #INV-2026-119 — $184.00 Paid",
            from_name: Some("CloudHost Billing"),
            from_email: "billing@cloudhost.example",
            to: vec![("Work", "alex.work@temp.example")],
            cc: vec![],
            in_reply_to: None,
            msg_id: "<temp-7@cloudhost.example>",
            unread: false,
            starred: false,
            importance: "other",
            mins_ago: 300,
            unsub: Some("<https://cloudhost.example/unsub>"),
            text: "Paid invoice #INV-2026-119 for $184.00. Compute cluster + storage snapshot.",
            html: Some(r#"<div style="font-family:Segoe UI,sans-serif"><h3>Receipt &middot; INV-2026-119</h3><p>Total paid: <strong>$184.00 USD</strong></p><p><a href="https://cloudhost.example/inv/119?utm_source=email">View printable invoice</a></p></div>"#),
        },
    ];

    for m in &msgs {
        let mut flags = if m.unread {
            vec![]
        } else {
            vec!["\\Seen".to_string()]
        };
        if m.starred {
            flags.push("\\Flagged".into());
        }
        dao::insert_messages(
            conn,
            m.account,
            m.folder,
            &[dao::NewMessage {
                uid: m.uid,
                message_id: Some(m.msg_id.into()),
                in_reply_to: m.in_reply_to.map(String::from),
                references_raw: None,
                subject: Some(m.subject.into()),
                from: Some(vec![dao::Addr {
                    name: m.from_name.map(String::from),
                    email: m.from_email.into(),
                }]),
                to: Some(
                    m.to.iter()
                        .map(|(n, e)| dao::Addr {
                            name: Some((*n).into()),
                            email: (*e).into(),
                        })
                        .collect(),
                ),
                cc: (!m.cc.is_empty()).then(|| {
                    m.cc.iter()
                        .map(|(n, e)| dao::Addr {
                            name: Some((*n).into()),
                            email: (*e).into(),
                        })
                        .collect()
                }),
                date_sent: Some(now - m.mins_ago * 60_000),
                date_recv: Some(now - m.mins_ago * 60_000),
                size: Some(2048),
                flags,
                list_unsubscribe: m.unsub.map(String::from),
                list_unsub_post: None,
                headers_json: None,
                thrid: Some(m.thrid.into()),
                x_gm_msgid: None,
                importance: Some(m.importance.into()),
                importance_reasons: vec!["temp_preview".into()],
            }],
        )
        .unwrap();
        if let Some(id) = dao::message_id_by_uid(conn, m.folder, m.uid).unwrap() {
            dao::set_body(
                conn,
                id,
                Some(m.text),
                m.html,
                &m.text.chars().take(160).collect::<String>(),
            )
            .unwrap();
        }
    }

    // Special folders + custom folders + 4-day unanswered Sent thread (Waiting for reply)
    struct TempExtra<'a>(
        i64,
        &'a str,
        Option<&'a str>,
        u32,
        &'a str,
        &'a str,
        &'a str,
        &'a str,
        i64,
        &'a str,
    );
    let extras: &[TempExtra<'_>] = &[
        TempExtra(
            personal,
            "Sent",
            Some("sent"),
            10,
            "temp-sent-followup",
            "Proposal follow-up: API partnership",
            "alex@temp.example",
            "partner@acme.example",
            4 * 24 * 60,
            "Checking in on the partnership proposal we sent earlier this week.",
        ),
        TempExtra(
            personal,
            "Drafts",
            Some("drafts"),
            11,
            "temp-draft-imap",
            "Draft: Q4 Hiring Sync Agenda",
            "alex@temp.example",
            "hr@temp.example",
            40,
            "Agenda bullets for Friday's hiring calibration.",
        ),
        TempExtra(
            personal,
            "Archive",
            Some("archive"),
            12,
            "temp-archive-1",
            "Archived: 2025 Annual Hardware Inventory",
            "it@temp.example",
            "alex@temp.example",
            5 * 24 * 60,
            "Archived inventory confirmation for FY2025.",
        ),
        TempExtra(
            personal,
            "Spam",
            Some("junk"),
            13,
            "temp-spam-1",
            "Urgent prize verification (temp test)",
            "promo@spam.example",
            "alex@temp.example",
            2 * 24 * 60,
            "Temporary spam fixture for testing Junk view and Delete.",
        ),
        TempExtra(
            personal,
            "Trash",
            Some("trash"),
            14,
            "temp-trash-1",
            "Expired webinar reminder",
            "events@webinar.example",
            "alex@temp.example",
            3 * 24 * 60,
            "Moved to Trash so Trash view has sample content.",
        ),
        TempExtra(
            work,
            "Projects/Launch",
            None,
            20,
            "temp-custom-launch",
            "Launch readiness sign-off checklist",
            "pm@ops.example",
            "alex.work@temp.example",
            150,
            "Custom folder item for testing nested folders and Split View drag.",
        ),
        TempExtra(
            work,
            "Receipts",
            None,
            21,
            "temp-custom-receipt",
            "Domain renewal confirmation",
            "registrar@domains.example",
            "alex.work@temp.example",
            600,
            "Annual renewal receipt archived into Receipts custom folder.",
        ),
    ];

    for (
        idx,
        TempExtra(acc_id, fname, role, uid, thrid, subj, from_email, to_email, mins_ago, body_text),
    ) in extras.iter().enumerate()
    {
        let sf = dao::upsert_folder(
            conn,
            *acc_id,
            fname,
            *role,
            &dao::FolderUpsert {
                uidvalidity: 20 + idx as u32,
                uidnext: 100,
                highestmodseq: None,
            },
        )
        .unwrap()
        .unwrap();
        dao::insert_messages(
            conn,
            *acc_id,
            sf.id,
            &[dao::NewMessage {
                uid: *uid,
                message_id: Some(format!("<temp-extra-{idx}@temp.example>")),
                subject: Some((*subj).into()),
                from: Some(vec![dao::Addr {
                    name: None,
                    email: (*from_email).into(),
                }]),
                to: Some(vec![dao::Addr {
                    name: None,
                    email: (*to_email).into(),
                }]),
                date_sent: Some(now - mins_ago * 60_000),
                date_recv: Some(now - mins_ago * 60_000),
                size: Some(1024),
                flags: vec!["\\Seen".into()],
                thrid: Some((*thrid).into()),
                importance: Some("other".into()),
                importance_reasons: vec!["temp_preview".into()],
                ..Default::default()
            }],
        )
        .unwrap();
        if let Some(id) = dao::message_id_by_uid(conn, sf.id, *uid).unwrap() {
            dao::set_body(conn, id, Some(body_text), None, body_text).unwrap();
        }
    }

    // One snoozed thread so the Snoozed folder is immediately testable
    let p_snooze = dao::upsert_folder(conn, personal, "INBOX", Some("inbox"), &up)
        .unwrap()
        .unwrap();
    dao::insert_messages(
        conn,
        personal,
        p_snooze.id,
        &[dao::NewMessage {
            uid: 99,
            message_id: Some("<temp-snoozed@travel.example>".into()),
            subject: Some("Flight itinerary for next Tuesday".into()),
            from: Some(vec![dao::Addr {
                name: Some("Skyline Air".into()),
                email: "itinerary@travel.example".into(),
            }]),
            to: Some(vec![dao::Addr {
                name: None,
                email: "alex@temp.example".into(),
            }]),
            date_sent: Some(now - 360 * 60_000),
            date_recv: Some(now - 360 * 60_000),
            size: Some(1024),
            flags: vec!["\\Seen".into()],
            thrid: Some("temp-snoozed-1".into()),
            importance: Some("important".into()),
            importance_reasons: vec!["temp_preview".into()],
            ..Default::default()
        }],
    )
    .unwrap();
    if let Some(id) = dao::message_id_by_uid(conn, p_snooze.id, 99).unwrap() {
        dao::set_body(
            conn,
            id,
            Some("Confirmation #SKY442 — Departs Tuesday at 09:30."),
            Some(
                r#"<p><strong>Confirmation #SKY442</strong> &mdash; Departs Tuesday at 09:30.</p>"#,
            ),
            "Confirmation #SKY442 — Departs Tuesday at 09:30.",
        )
        .unwrap();
    }
    let _ = dao::set_snooze(conn, "temp-snoozed-1", now + 2 * 24 * 3600 * 1000, true);

    // One local compose draft, one reusable Template, and one Mail Rule (cascaded by temp account)
    let _ = dao::add_draft(
        conn,
        &dao::NewDraft {
            account_id: personal,
            thread_id: None,
            to: &[dao::Addr {
                name: Some("HR Team".into()),
                email: "hr@temp.example".into(),
            }],
            cc: &[],
            subject: "Draft: Onboarding Notes",
            body_text: "Sharing initial notes for Friday's sync.",
            in_reply_to: None,
        },
    );
    let _ = dao::upsert_template(
        conn,
        None,
        Some(personal),
        "Quick Follow-up (Temp)",
        "Following up: {{subject}}",
        "Hi {{recipient_name}},\n\nJust following up on the note below — let me know if Tuesday works.\n\nBest,\nAlex",
    );
    let _ = dao::upsert_rule(
        conn,
        None,
        Some(personal),
        "Star Billing Receipts (Temp)",
        true,
        r#"{"from_contains":"billing@"}"#,
        r#"{"star":true,"importance":"other"}"#,
        0,
    );

    vec![personal, work]
}

#[tauri::command]
pub fn seed_temp_preview_cmd(app: AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    {
        let st = lock_store(&state)?;
        let _ = dao::set_setting(st.conn(), "temp.dismissed", &serde_json::json!(false));
        seed_temp_preview(&st);
    }
    let _ = app.emit("store-changed", ());
    Ok(())
}

#[tauri::command]
pub fn clear_temp_preview_cmd(app: AppHandle, state: State<'_, AppState>) -> CmdResult<usize> {
    let deleted = {
        let st = lock_store(&state)?;
        let _ = dao::set_setting(st.conn(), "temp.dismissed", &serde_json::json!(true));
        clear_temp_preview(&st).map_err(|e| e.to_string())?
    };
    let _ = app.emit("store-changed", ());
    Ok(deleted)
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    fn seeded_state() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let target = format!("cracktivity.test.app.{}.{}", std::process::id(), line!());
        let store = Store::open(dir.path(), &target).unwrap();
        seed_demo(&store);
        (dir, AppState::with_store(store))
        // DEK entry unique per test; left behind harmlessly on dev machines,
        // ephemeral on CI runners.
    }

    #[test]
    fn seed_demo_produces_the_expected_views() {
        let (_dir, state) = seeded_state();
        let st = state.store.lock().unwrap();

        let accounts = queries::list_accounts(st.conn()).unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].unread, 4, "uids 1,3,5,6 unread");

        let all =
            queries::thread_list(st.conn(), Scope::Unified, ImportanceFilter::All, 50, 0).unwrap();
        assert_eq!(all.len(), 5, "6 messages across 5 threads");

        let important = queries::thread_list(
            st.conn(),
            Scope::Unified,
            ImportanceFilter::Important,
            50,
            0,
        )
        .unwrap();
        assert_eq!(important.len(), 3);

        // FTS over seeded bodies.
        let hits = queries::search(st.conn(), "451902", 20).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].thrid.as_deref(), Some("seed-code"));
    }

    /// Body fetch + sanitize through the same code path the command uses.
    #[test]
    fn seeded_html_sanitizes_for_the_reader() {
        let (_dir, state) = seeded_state();
        let st = state.store.lock().unwrap();
        let id: i64 = st
            .conn()
            .query_row(
                "SELECT id FROM messages WHERE thrid = 'seed-html'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        // seed_demo stored the HTML body via the lazy-body path.
        let body = queries::message_body(st.conn(), id).unwrap().unwrap();
        let html = body.html.expect("seeded html body");
        assert!(html.contains("script"), "raw (unsanitized) in the cache");

        let rendered = crate::render::render_document(&html);
        assert!(!rendered.html.contains("script"));
        assert!(
            !rendered.html.contains(" src="),
            "no live remote src: {}",
            rendered.html
        );
        assert!(rendered.html.contains("Q3"));
        assert_eq!(rendered.blocked_images, 1);
    }

    /// Manual accounts without a host fail loudly (FR-1 honest error).
    #[test]
    fn manual_account_requires_host() {
        let acc = AccountRow {
            id: 1,
            provider: "imap".into(),
            email: "a@b.c".into(),
            auth_type: "app_password".into(),
            credential_ref: "x".into(),
            imap_host: None,
            imap_port: None,
            imap_tls: None,
            smtp_host: None,
            smtp_port: None,
            smtp_username: None,
        };
        assert!(endpoint_of(&acc).is_err());
    }

    /// L2 (D-018): the real command layer answers over the MockRuntime IPC
    /// path against a seeded encrypted store — the same surface the Fluent
    /// UI invokes (offline hydration, FR-8).
    #[test]
    fn commands_answer_over_mock_ipc() {
        use tauri::test::{mock_builder, mock_context, noop_assets};
        use tauri::webview::InvokeRequest;
        use tauri::Manager;

        let (_dir, state) = seeded_state();

        let app = mock_builder()
            .invoke_handler(tauri::generate_handler![
                super::list_accounts,
                super::thread_list,
                super::thread_messages,
                super::search_messages,
                super::unread_total,
                super::mark_read,
            ])
            .build(mock_context(noop_assets()))
            .expect("mock app");
        app.manage(state);
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();

        let invoke = |cmd: &str, body: serde_json::Value| {
            tauri::test::get_ipc_response(
                &webview,
                InvokeRequest {
                    cmd: cmd.into(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: "http://tauri.localhost".parse().unwrap(),
                    body: tauri::ipc::InvokeBody::Json(body),
                    headers: Default::default(),
                    invoke_key: tauri::test::INVOKE_KEY.to_string(),
                },
            )
            .map(|b| b.deserialize::<serde_json::Value>().unwrap())
            .expect("ipc response")
        };

        // Unified list returns the seeded threads (camelCase args in).
        let threads = invoke(
            "thread_list",
            serde_json::json!({ "accountId": null, "filter": "all", "limit": 50, "offset": 0 }),
        );
        let rows = threads.as_array().unwrap();
        assert_eq!(rows.len(), 5, "6 seeded messages in 5 threads");
        assert!(rows[0]["thrid"].as_str().is_some());

        // Important filter narrows to 3.
        let important = invoke("thread_list", serde_json::json!({ "filter": "important" }));
        assert_eq!(important.as_array().unwrap().len(), 3);

        // FTS search finds the seeded code mail.
        let hits = invoke("search_messages", serde_json::json!({ "query": "451902" }));
        assert_eq!(hits.as_array().unwrap().len(), 1);

        // Unread total then a mark_read round trip.
        let unread = invoke("unread_total", serde_json::json!({}));
        assert_eq!(unread.as_i64(), Some(4));
        let code_id: i64 = app
            .state::<AppState>()
            .store
            .lock()
            .unwrap()
            .conn()
            .query_row(
                "SELECT id FROM messages WHERE thrid = 'seed-code'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        invoke(
            "mark_read",
            serde_json::json!({ "messageId": code_id, "read": true }),
        );
        let unread = invoke("unread_total", serde_json::json!({}));
        assert_eq!(unread.as_i64(), Some(3), "local mirror applied at once");
    }

    #[test]
    fn purge_demo_removes_seeded_account_and_messages() {
        let (_dir, state) = seeded_state();
        let st = state.store.lock().unwrap();
        assert_eq!(queries::list_accounts(st.conn()).unwrap().len(), 1);
        let deleted = purge_demo(&st).expect("purge_demo must succeed");
        assert_eq!(deleted, 1);
        assert!(
            queries::list_accounts(st.conn()).unwrap().is_empty(),
            "demo account and cascaded messages must be removed on normal startup"
        );
        let all =
            queries::thread_list(st.conn(), Scope::Unified, ImportanceFilter::All, 50, 0).unwrap();
        assert!(all.is_empty());
    }

    #[test]
    fn validate_ai_endpoint_url_rejects_localhost_prefix_spoofing() {
        assert!(validate_ai_endpoint_url("http://localhost.attacker.example/v1", false).is_err());
        assert!(validate_ai_endpoint_url("http://127.0.0.1.attacker.example/v1", false).is_err());
        assert!(validate_ai_endpoint_url("http://remote.example.com/v1", false).is_err());
        assert!(
            validate_ai_endpoint_url("http://localhost:11434/v1", false)
                .unwrap()
                .1
        );
        assert!(
            validate_ai_endpoint_url("http://127.0.0.1:1234/v1", false)
                .unwrap()
                .1
        );
        assert!(
            !validate_ai_endpoint_url("https://api.openai.com/v1", false)
                .unwrap()
                .1
        );
    }

    /// A-5: plain HTTP to a public host only with the explicit opt-in.
    #[test]
    fn http_public_endpoint_needs_explicit_opt_in() {
        let err = validate_ai_endpoint_url("http://203.0.113.7:8000/v1", false).unwrap_err();
        assert!(err.contains("Allow unencrypted HTTP"), "{err}");
        let (_, key_optional) =
            validate_ai_endpoint_url("http://203.0.113.7:8000/v1", true).unwrap();
        assert!(key_optional);
        assert!(validate_ai_endpoint_url("ftp://203.0.113.7/v1", true).is_err());
        assert!(validate_ai_endpoint_url("http://localhost.attacker.example/v1", false).is_err());
    }

    #[test]
    fn external_urls_allow_http_https_mailto_only() {
        assert!(validate_external_url("https://c.gle/x").is_ok());
        assert!(validate_external_url("http://news.example/a").is_ok());
        assert!(validate_external_url("mailto:a@b.io").is_ok());
        for bad in [
            "file:///C:/Windows/system32/calc.exe",
            "javascript:alert(1)",
            "ms-settings:",
            "http://",
        ] {
            assert!(validate_external_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn generic_account_maps_to_imap_schema_and_resolves_custom_endpoints() {
        use tauri::test::{mock_builder, mock_context, noop_assets};
        use tauri::webview::InvokeRequest;
        use tauri::Manager;

        let (_dir, state) = seeded_state();
        let app = mock_builder()
            .invoke_handler(tauri::generate_handler![super::add_account])
            .build(mock_context(noop_assets()))
            .expect("mock app");
        app.manage(state);
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();

        let res = tauri::test::get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "add_account".into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: "http://tauri.localhost".parse().unwrap(),
                body: tauri::ipc::InvokeBody::Json(serde_json::json!({
                    "providerId": "generic",
                    "email": "iqbalmaarif@invosa.com",
                    "password": "test-app-password",
                    "imapHost": "imap.invosa.com",
                    "imapPort": 993,
                    "smtpHost": "smtp.invosa.com",
                    "smtpPort": 587,
                    "verifyConnection": false
                })),
                headers: Default::default(),
                invoke_key: tauri::test::INVOKE_KEY.to_string(),
            },
        )
        .expect("add_account generic must succeed against SQLCipher CHECK constraint")
        .deserialize::<serde_json::Value>()
        .unwrap();

        let acc_id = res["id"].as_i64().unwrap();
        assert_eq!(res["provider"].as_str(), Some("imap"));
        assert_eq!(res["email"].as_str(), Some("iqbalmaarif@invosa.com"));

        let app_state = app.state::<AppState>();
        let st = app_state.store.lock().unwrap();
        let smtp_ep = crate::mail::smtp::smtp_endpoint_of(st.conn(), acc_id).unwrap();
        assert_eq!(smtp_ep, ("smtp.invosa.com".to_string(), 587));
        let _ = providers::delete_account_secret(&providers::app_password_target(acc_id));
    }

    /// B-6: an `smtp.*` host entered as IMAP host is rejected before touching DNS/sockets.
    #[test]
    fn smtp_host_as_imap_host_is_config_error_without_network() {
        let (kind, msg) = validate_account_config("imap", Some("smtp.gmail.com"), Some(993))
            .expect_err("smtp.* must be flagged as a config error");
        assert!(matches!(kind, ErrorKind::Config));
        assert!(msg.contains("SMTP"), "{msg}");
        let res = resolve_endpoint_spec(
            "generic",
            "user@example.com",
            &EndpointOverrides {
                imap_host: Some("smtp.example.com"),
                imap_port: Some(993),
                imap_tls: None,
                smtp_host: Some("smtp.example.com"),
                smtp_port: Some(587),
                smtp_username: None,
            },
        );
        assert!(res.is_err());
    }

    /// O-1: calling oauth_connect_account without a configured client ID returns a setup hint.
    #[test]
    fn oauth_connect_without_client_returns_setup_hint() {
        let (_dir, state) = seeded_state();
        let err = tauri::async_runtime::block_on(super::oauth_connect_account_impl(
            None,
            &state,
            "outlook".to_string(),
            Some("person@outlook.com".to_string()),
            None,
            None,
        ))
        .expect_err("missing outlook client_id without env var should return hint");
        if std::env::var("CRACKTIVITY_OUTLOOK_CLIENT_ID").is_err() {
            assert!(err.contains("Advanced OAuth"), "{err}");
        }
    }

    /// B-6: disabling, updating endpoints, and removing an account updates SQLite & statuses cleanly.
    #[test]
    fn set_account_enabled_and_remove_account() {
        use tauri::test::{mock_builder, mock_context, noop_assets};
        use tauri::webview::InvokeRequest;
        use tauri::Manager;

        let (_dir, state) = seeded_state();
        let app = mock_builder()
            .invoke_handler(tauri::generate_handler![super::add_account])
            .build(mock_context(noop_assets()))
            .expect("mock app");
        app.manage(state);
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();

        let added = tauri::test::get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "add_account".into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: "http://tauri.localhost".parse().unwrap(),
                body: tauri::ipc::InvokeBody::Json(serde_json::json!({
                    "providerId": "generic",
                    "email": "b6@invosa.com",
                    "password": "secret",
                    "imapHost": "imap.invosa.com",
                    "imapPort": 993,
                    "smtpHost": "smtp.invosa.com",
                    "smtpPort": 587,
                    "verifyConnection": false
                })),
                headers: Default::default(),
                invoke_key: tauri::test::INVOKE_KEY.to_string(),
            },
        )
        .unwrap()
        .deserialize::<serde_json::Value>()
        .unwrap();
        let acc_id = added["id"].as_i64().unwrap();
        let app_state = app.state::<AppState>();

        super::set_account_enabled_impl(None, app_state.inner(), acc_id, false).unwrap();
        {
            let st = app_state.store.lock().unwrap();
            let accs = queries::list_accounts(st.conn()).unwrap();
            let row = accs.iter().find(|a| a.id == acc_id).unwrap();
            assert!(!row.enabled);
        }

        let updated = tauri::async_runtime::block_on(super::update_account_endpoints_impl(
            None,
            app_state.inner(),
            acc_id,
            Some("mail.invosa.com".to_string()),
            Some(993),
            None,
            Some("smtp.invosa.com".to_string()),
            Some(587),
            None,
            None,
            Some(false),
        ))
        .unwrap();
        assert_eq!(updated.imap_host.as_deref(), Some("mail.invosa.com"));

        super::remove_account_impl(None, app_state.inner(), acc_id, Some(true)).unwrap();
        let st = app_state.store.lock().unwrap();
        let accs = queries::list_accounts(st.conn()).unwrap();
        assert!(!accs.iter().any(|a| a.id == acc_id));
    }

    /// F-1 / F-2: account customization & notify mode persist in SQLite.
    #[test]
    fn set_account_appearance_and_notify_mode_persist() {
        let (_dir, state) = seeded_state();
        let updated = super::set_account_appearance_impl(
            None,
            &state,
            1,
            Some("Work Gmail".into()),
            Some("#3a6b94".into()),
            Some("wg".into()),
        )
        .unwrap();
        assert_eq!(updated.display_name.as_deref(), Some("Work Gmail"));
        assert_eq!(updated.color.as_deref(), Some("#3a6b94"));
        assert_eq!(updated.initials.as_deref(), Some("WG"));

        super::set_account_notify_mode_impl(None, &state, 1, "important").unwrap();
        assert!(super::set_account_notify_mode_impl(None, &state, 1, "bogus").is_err());
        let st = state.store.lock().unwrap();
        let row = queries::list_accounts(st.conn())
            .unwrap()
            .into_iter()
            .find(|a| a.id == 1)
            .unwrap();
        assert_eq!(row.notify_mode, "important");
    }

    /// E-2: muted threads disappear from Inbox until a newer unread arrives.
    #[test]
    fn mute_thread_hides_until_new_unread_arrives() {
        let (_dir, state) = seeded_state();
        let st = state.store.lock().unwrap();
        let thrid: String = st
            .conn()
            .query_row(
                "SELECT m.thrid FROM messages m
                 JOIN folders f ON f.id = m.folder_id
                 WHERE f.role = 'inbox' AND m.thrid IS NOT NULL
                 LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let before = queries::thread_list(
            st.conn(),
            queries::Scope::Unified,
            queries::ImportanceFilter::All,
            100,
            0,
        )
        .unwrap();
        assert!(before.iter().any(|t| t.thrid == thrid));

        queries::set_thread_muted(st.conn(), &thrid, true).unwrap();
        let muted_list = queries::thread_list(
            st.conn(),
            queries::Scope::Unified,
            queries::ImportanceFilter::All,
            100,
            0,
        )
        .unwrap();
        assert!(!muted_list.iter().any(|t| t.thrid == thrid));

        queries::set_thread_muted(st.conn(), &thrid, false).unwrap();
        let unmuted_list = queries::thread_list(
            st.conn(),
            queries::Scope::Unified,
            queries::ImportanceFilter::All,
            100,
            0,
        )
        .unwrap();
        assert!(unmuted_list.iter().any(|t| t.thrid == thrid));
    }

    #[test]
    fn default_from_account_respects_reply_scope_and_last_used() {
        let (_dir, state) = seeded_state();
        let (a1, a2) = {
            let st = lock_store(&state).unwrap();
            let a1 = queries::list_accounts(st.conn()).unwrap()[0].id;
            st.conn()
                .execute("UPDATE accounts SET enabled = 1 WHERE id = ?1", [a1])
                .unwrap();
            let a2 = dao::add_account(
                st.conn(),
                &dao::NewAccount {
                    provider: "imap",
                    email: "work@company.com",
                    display_name: None,
                    auth_type: "app_password",
                    credential_ref: "cracktivity.test",
                    imap_host: Some("imap.company.com"),
                    imap_port: Some(993),
                    smtp_host: Some("smtp.company.com"),
                    smtp_port: Some(587),
                },
            )
            .unwrap();
            (a1, a2)
        };
        let initial_default = default_from_account_impl(&state, None, None).unwrap();
        assert!(initial_default == Some(a1) || initial_default == Some(a2));
        // Scope selects the scoped account over default.
        assert_eq!(
            default_from_account_impl(&state, None, Some(a1)).unwrap(),
            Some(a1)
        );
        assert_eq!(
            default_from_account_impl(&state, None, Some(a2)).unwrap(),
            Some(a2)
        );
        // Reply beats scope and last_used.
        set_setting_value(&state, "compose.last_from_account", &serde_json::json!(a2)).unwrap();
        assert_eq!(
            default_from_account_impl(&state, Some(a1), Some(a2)).unwrap(),
            Some(a1)
        );
        // Outside scope falls back to last_used.
        assert_eq!(
            default_from_account_impl(&state, None, None).unwrap(),
            Some(a2)
        );
    }

    #[test]
    fn folder_counts_and_custom_folders_query() {
        let (_dir, state) = seeded_state();
        let st = lock_store(&state).unwrap();
        dao::upsert_folder(
            st.conn(),
            1,
            "[Gmail]/All Mail",
            Some("all"),
            &dao::FolderUpsert {
                uidvalidity: 1,
                uidnext: 1,
                highestmodseq: None,
            },
        )
        .unwrap();
        dao::upsert_folder(
            st.conn(),
            1,
            "Clients/Acme",
            None,
            &dao::FolderUpsert {
                uidvalidity: 1,
                uidnext: 1,
                highestmodseq: None,
            },
        )
        .unwrap();
        let counts = queries::folder_counts(st.conn(), Some(1)).unwrap();
        assert!(counts.iter().any(|c| c.role == "inbox"));
        assert!(counts.iter().any(|c| c.role == "snoozed"));
        let custom = queries::custom_folders(st.conn(), 1).unwrap();
        assert_eq!(custom.len(), 1);
        assert_eq!(custom[0].name, "Clients/Acme");
        assert_eq!(custom[0].path, vec!["Clients", "Acme"]);
    }

    #[test]
    fn ai_status_reports_engine_and_model_presence() {
        let (dir, state) = seeded_state();
        let s1 = ai_status_impl(&state).unwrap();
        assert_eq!(s1["engine_present"], false);
        assert_eq!(s1["model_downloaded"], false);

        // Creating the sidecar exe inside resource_dir toggles engine_present to true.
        let res_dir = dir.path().join("res");
        std::fs::create_dir_all(&res_dir).unwrap();
        std::fs::write(res_dir.join(crate::ai::models::LLAMA_SERVER_EXE), b"stub").unwrap();
        state.set_ai_resource_dir(&res_dir);
        let s2 = ai_status_impl(&state).unwrap();
        assert_eq!(s2["engine_present"], true);
    }

    #[test]
    fn calendar_refresh_fetches_and_ingests_ics_invite() {
        use crate::mail::mock::{MockMailbox, MockMessage, MockTransport};
        use crate::mail::transport::BodyData;
        use std::collections::BTreeMap;

        let dir = tempfile::tempdir().unwrap();
        let dek = format!("cracktivity.test.calref.{}.{}", std::process::id(), line!());
        let store = Store::open(dir.path(), &dek).unwrap();
        let acc = dao::add_account(
            store.conn(),
            &dao::NewAccount {
                provider: "gmail",
                email: "me@gmail.com",
                display_name: None,
                auth_type: "app_password",
                credential_ref: "cracktivity.test",
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
            },
        )
        .unwrap();
        let inbox = dao::upsert_folder(
            store.conn(),
            acc,
            "INBOX",
            Some("inbox"),
            &dao::FolderUpsert {
                uidvalidity: 1,
                uidnext: 78,
                highestmodseq: None,
            },
        )
        .unwrap()
        .unwrap();
        let now = dao::now_ms();
        dao::insert_messages(
            store.conn(),
            acc,
            inbox.id,
            &[dao::NewMessage {
                uid: 77,
                message_id: Some("<cal77@example.com>".into()),
                subject: Some("Invitation: Architecture Review".into()),
                date_recv: Some(now - 1000),
                headers_json: Some(r#"{"content-type":"multipart/mixed; boundary=b"}"#.into()),
                thrid: Some("t-cal77".into()),
                ..Default::default()
            }],
        )
        .unwrap();

        let ics = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:evt-77\r\nDTSTART:20261215T150000Z\r\nDTEND:20261215T160000Z\r\nSUMMARY:Architecture Review\r\nORGANIZER;CN=Lead:mailto:lead@example.com\r\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@gmail.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n".to_string();
        let mut mailbox = MockMailbox {
            name: "INBOX".into(),
            uidvalidity: 1,
            uidnext: 78,
            ..Default::default()
        };
        let mut headers = BTreeMap::new();
        headers.insert("message-id".into(), "<cal77@example.com>".into());
        headers.insert("subject".into(), "Invitation: Architecture Review".into());
        mailbox.messages.insert(
            77,
            MockMessage {
                uid: 77,
                flags: vec![],
                headers,
                thrid: Some("t-cal77".into()),
                body: BodyData {
                    text: Some("See invite".into()),
                    html: None,
                    message_id: Some("<cal77@example.com>".into()),
                    inline_parts: vec![],
                    calendars: vec![ics],
                },
                internaldate_ms: now - 1000,
                size: 512,
            },
        );
        let mut mock = MockTransport::new(mailbox);
        let fetched = refresh_calendar_for_account(&mut mock, &store, acc, now).unwrap();
        assert_eq!(fetched, 1);
        let events = crate::calendar::list_events(store.conn(), 0, i64::MAX).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].summary.as_deref(), Some("Architecture Review"));
        let _ = crate::platform::keyring::delete_secret(&dek);
    }

    #[test]
    fn message_body_auto_loads_remote_images_by_default_and_respects_setting() {
        let (_dir, state) = seeded_state();
        let msg_id = {
            let st = lock_store(&state).unwrap();
            let id: i64 = st
                .conn()
                .query_row("SELECT id FROM messages LIMIT 1", [], |r| r.get(0))
                .unwrap();
            dao::set_body(
                st.conn(),
                id,
                Some("Hello"),
                Some(r#"<p>Banner <img src="https://cdn.example.com/banner.png" width="400" height="200"></p>"#),
                "Hello",
            )
            .unwrap();
            id
        };

        // Default when setting is unset: remote non-tracker image is allowed and proxied.
        let default_body = message_body_impl(&state, msg_id, None).unwrap();
        assert_eq!(default_body.blocked_images, 0);
        let default_html = default_body.html.as_deref().unwrap_or("");
        assert!(
            default_html.contains("/img?t=")
                || default_html.contains("https://cdn.example.com/banner.png"),
            "expected proxied or direct image url, got: {default_html}"
        );

        // Disabling the setting blocks remote images until allowed explicitly.
        set_setting_value(
            &state,
            "mail.auto_load_remote_images",
            &serde_json::json!(false),
        )
        .unwrap();
        let blocked_body = message_body_impl(&state, msg_id, None).unwrap();
        assert_eq!(blocked_body.blocked_images, 1);
        assert!(!blocked_body
            .html
            .as_deref()
            .unwrap_or("")
            .contains("<img src=\"https://"));

        // Explicit Load images bypasses the setting.
        let explicit_body = message_body_impl(&state, msg_id, Some(true)).unwrap();
        assert_eq!(explicit_body.blocked_images, 0);
    }

    #[test]
    fn seed_temp_preview_populates_and_clears_without_touching_real_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let target = format!("cracktivity.test.temp.{}.{}", std::process::id(), line!());
        let store = Store::open(dir.path(), &target).unwrap();

        let ids = seed_temp_preview(&store);
        assert_eq!(ids.len(), 2);
        // Idempotent second call reuses existing temp accounts
        assert_eq!(seed_temp_preview(&store), ids);

        let accounts = queries::list_accounts(store.conn()).unwrap();
        assert_eq!(accounts.len(), 2);
        assert!(accounts.iter().all(|a| !a.enabled));

        let inbox =
            queries::thread_list(store.conn(), Scope::Unified, ImportanceFilter::All, 50, 0)
                .unwrap();
        assert_eq!(inbox.len(), 6);

        let deleted = clear_temp_preview(&store).unwrap();
        assert_eq!(deleted, 2);
        assert!(queries::list_accounts(store.conn()).unwrap().is_empty());
    }
}
