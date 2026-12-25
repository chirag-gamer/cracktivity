//! Data access for the sync engine (spec §3/§4). Deliberately thin: SQL +
//! row mapping only; batching/resumability policy lives in `mail::sync`.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::StoreError;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn is_busy_store_err(e: &StoreError) -> bool {
    matches!(
        e,
        StoreError::Rusqlite(rusqlite::Error::SqliteFailure(err, _))
            if matches!(
                err.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            )
    )
}

fn retry_busy<T>(mut op: impl FnMut() -> Result<T, StoreError>) -> Result<T, StoreError> {
    let mut delay_ms = 25u64;
    for attempt in 0..8 {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) if attempt < 7 && is_busy_store_err(&e) => {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                delay_ms = (delay_ms * 2).min(200);
            }
            Err(e) => return Err(e),
        }
    }
    op()
}

struct ImmediateTx<'a> {
    conn: &'a Connection,
    committed: bool,
}

impl<'a> ImmediateTx<'a> {
    fn begin(conn: &'a Connection) -> Result<Self, StoreError> {
        retry_busy(|| Ok(conn.execute_batch("BEGIN IMMEDIATE;")?))?;
        Ok(Self {
            conn,
            committed: false,
        })
    }

    fn commit(mut self) -> Result<(), StoreError> {
        retry_busy(|| Ok(self.conn.execute_batch("COMMIT;")?))?;
        self.committed = true;
        Ok(())
    }
}

impl std::ops::Deref for ImmediateTx<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for ImmediateTx<'_> {
    fn drop(&mut self) {
        if !self.committed {
            let _ = self.conn.execute_batch("ROLLBACK;");
        }
    }
}

/// RFC 5322 address as stored in the `*_json` columns.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Addr {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub email: String,
}

/// One fetched message header-set ready to be persisted (spec §4 backfill).
#[derive(Debug, Clone, Default)]
pub struct NewMessage {
    pub uid: u32,
    pub message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references_raw: Option<String>,
    pub subject: Option<String>,
    pub from: Option<Vec<Addr>>,
    pub to: Option<Vec<Addr>>,
    pub cc: Option<Vec<Addr>>,
    pub date_sent: Option<i64>,
    pub date_recv: Option<i64>,
    pub size: Option<i64>,
    pub flags: Vec<String>,
    pub list_unsubscribe: Option<String>,
    pub list_unsub_post: Option<String>,
    pub headers_json: Option<String>,
    pub thrid: Option<String>,
    pub x_gm_msgid: Option<String>,
    /// Classification verdict (D-013); `None` leaves the row unclassified.
    pub importance: Option<String>,
    pub importance_reasons: Vec<String>,
}

impl NewMessage {
    pub fn unread(&self) -> bool {
        !self.flags.iter().any(|f| f == "\\Seen")
    }
}

pub struct FolderState {
    pub id: i64,
    pub uidvalidity: u32,
    pub uidnext: u32,
    pub highest_uid: u32,
}

pub fn folder_state_by_name(
    conn: &Connection,
    account_id: i64,
    name: &str,
) -> Result<Option<FolderState>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT id, uidvalidity, uidnext, highest_uid FROM folders
             WHERE account_id = ?1 AND name = ?2",
            params![account_id, name],
            |r| {
                Ok(FolderState {
                    id: r.get(0)?,
                    uidvalidity: r.get(1)?,
                    uidnext: r.get(2)?,
                    highest_uid: r.get(3)?,
                })
            },
        )
        .optional()?)
}

pub fn set_folder_uidnext(
    conn: &Connection,
    folder_id: i64,
    uidnext: u32,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE folders SET uidnext = ?2, updated_at = ?3 WHERE id = ?1",
        params![folder_id, uidnext, now_ms()],
    )?;
    Ok(())
}

/// Backfill cursor (spec §4.3 kill-safety): during backfill this holds the
/// lowest contiguous covered UID; `1` means backfill complete.
pub fn set_folder_highest_uid(
    conn: &Connection,
    folder_id: i64,
    highest: u32,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE folders SET highest_uid = ?2, updated_at = ?3 WHERE id = ?1",
        params![folder_id, highest, now_ms()],
    )?;
    Ok(())
}

pub fn set_account_sync_state(
    conn: &Connection,
    account_id: i64,
    sync_state: &str,
    full_sync_at: Option<i64>,
) -> Result<(), StoreError> {
    match full_sync_at {
        Some(ts) => {
            conn.execute(
                "UPDATE accounts SET sync_state = ?2, last_full_sync_at = ?3, updated_at = ?3
                 WHERE id = ?1",
                params![account_id, sync_state, ts],
            )?;
        }
        None => {
            conn.execute(
                "UPDATE accounts SET sync_state = ?2, updated_at = ?3 WHERE id = ?1",
                params![account_id, sync_state, now_ms()],
            )?;
        }
    }
    Ok(())
}

pub fn set_account_error_kind(
    conn: &Connection,
    account_id: i64,
    kind: Option<&str>,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE accounts SET last_error_kind = ?2, updated_at = ?3 WHERE id = ?1",
        params![account_id, kind, now_ms()],
    )?;
    Ok(())
}

pub fn set_account_enabled(
    conn: &Connection,
    account_id: i64,
    enabled: bool,
) -> Result<(), StoreError> {
    let n = conn.execute(
        "UPDATE accounts SET enabled = ?2, updated_at = ?3 WHERE id = ?1",
        params![account_id, enabled as i64, now_ms()],
    )?;
    if n == 0 {
        return Err(StoreError::NotFound);
    }
    Ok(())
}

pub fn set_account_appearance(
    conn: &Connection,
    account_id: i64,
    display_name: Option<&str>,
    color: Option<&str>,
    initials: Option<&str>,
) -> Result<(), StoreError> {
    let n = conn.execute(
        "UPDATE accounts SET display_name = ?2, color = ?3, initials = ?4, updated_at = ?5
         WHERE id = ?1",
        params![account_id, display_name, color, initials, now_ms()],
    )?;
    if n == 0 {
        return Err(StoreError::NotFound);
    }
    Ok(())
}

pub fn set_account_notify_mode(
    conn: &Connection,
    account_id: i64,
    mode: &str,
) -> Result<(), StoreError> {
    let n = conn.execute(
        "UPDATE accounts SET notify_mode = ?2, updated_at = ?3 WHERE id = ?1",
        params![account_id, mode, now_ms()],
    )?;
    if n == 0 {
        return Err(StoreError::NotFound);
    }
    Ok(())
}

pub fn set_account_signature(
    conn: &Connection,
    account_id: i64,
    signature: Option<&str>,
) -> Result<(), StoreError> {
    let clean = signature
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let n = conn.execute(
        "UPDATE accounts SET signature = ?2, updated_at = ?3 WHERE id = ?1",
        params![account_id, clean, now_ms()],
    )?;
    if n == 0 {
        return Err(StoreError::NotFound);
    }
    Ok(())
}

/// Removes an account (CASCADE drops folders/messages/threads/drafts/calendar_events)
/// and returns its `credential_ref` so the caller can purge Credential Manager.
pub fn remove_account(conn: &Connection, account_id: i64) -> Result<Option<String>, StoreError> {
    let cred: Option<String> = conn
        .query_row(
            "SELECT credential_ref FROM accounts WHERE id = ?1",
            params![account_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(cred) = cred else {
        return Err(StoreError::NotFound);
    };
    conn.execute("DELETE FROM accounts WHERE id = ?1", params![account_id])?;
    Ok((!cred.is_empty()).then_some(cred))
}

pub fn set_folder_server_counts(
    conn: &Connection,
    folder_id: i64,
    server_unseen: u32,
    server_messages: u32,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE folders SET server_unseen = ?2, server_messages = ?3, updated_at = ?4
         WHERE id = ?1",
        params![folder_id, server_unseen, server_messages, now_ms()],
    )?;
    Ok(())
}

// ---------------------------------------------------------------- threading

/// Header fields JWZ needs, for every message of the account.
pub fn thread_inputs(
    conn: &Connection,
    account_id: i64,
) -> Result<Vec<crate::mail::thread::ThreadInput>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, message_id, in_reply_to, references_raw, subject,
                from_json, to_json, cc_json, COALESCE(date_recv, date_sent, 0), thrid
         FROM messages WHERE account_id = ?1",
    )?;
    let parse_addrs = |raw: Option<String>| -> Vec<String> {
        let Some(j) = raw else { return Vec::new() };
        serde_json::from_str::<Vec<Addr>>(&j)
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.email.trim().to_ascii_lowercase())
            .filter(|e| !e.is_empty())
            .collect()
    };
    let rows = stmt
        .query_map(params![account_id], |r| {
            let mut participants = parse_addrs(r.get(5)?);
            participants.extend(parse_addrs(r.get(6)?));
            participants.extend(parse_addrs(r.get(7)?));
            participants.sort();
            participants.dedup();
            let existing_thrid: Option<String> = r.get(9)?;
            let gm_thrid = existing_thrid.filter(|t| t.starts_with("gm:"));
            Ok(crate::mail::thread::ThreadInput {
                id: r.get(0)?,
                message_id: r.get(1)?,
                in_reply_to: r.get(2)?,
                references_raw: r.get(3)?,
                subject: r.get(4)?,
                participants,
                date_ms: r.get(8)?,
                gm_thrid,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Writes JWZ assignments back: messages.thrid + threads/thread_msgs rows.
pub fn apply_threads(
    conn: &Connection,
    account_id: i64,
    assignments: &[crate::mail::thread::ThreadAssignment],
) -> Result<(), StoreError> {
    let now = now_ms();
    let tx = ImmediateTx::begin(conn)?;
    {
        let mut upd_thrid =
            tx.prepare_cached("UPDATE messages SET thrid = ?2, updated_at = ?3 WHERE id = ?1")?;
        let mut find_thread = tx.prepare_cached(
            "SELECT t.id FROM threads t
             JOIN thread_msgs tm ON tm.thread_id = t.id
             JOIN messages m ON m.id = tm.message_id
             WHERE m.account_id = ?1 AND m.thrid = ?2 LIMIT 1",
        )?;
        let mut insert_thread = tx.prepare_cached(
            "INSERT INTO threads(account_id, subject_norm, participants_json, last_activity,
                                 created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        )?;
        let mut link_tm = tx.prepare_cached(
            "INSERT OR IGNORE INTO thread_msgs(thread_id, message_id) VALUES (?1, ?2)",
        )?;
        let mut upd_thread = tx.prepare_cached(
            "UPDATE threads SET participants_json = ?2, last_activity = ?3, updated_at = ?3
             WHERE id = ?1",
        )?;

        for a in assignments {
            upd_thrid.execute(params![a.id, a.thrid, now])?;
        }
        // Group by final thrid and refresh each thread's denormalized fields.
        let mut by_thrid: std::collections::HashMap<
            &str,
            Vec<&crate::mail::thread::ThreadAssignment>,
        > = std::collections::HashMap::new();
        for a in assignments {
            by_thrid.entry(a.thrid.as_str()).or_default().push(a);
        }
        for (thrid, group) in &by_thrid {
            let ids: Vec<i64> = group.iter().map(|a| a.id).collect();
            // ids are internal row ids — safe to inline as integers.
            let id_list = ids
                .iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "SELECT COALESCE(group_concat(from_json, ','), '[]'),
                        COALESCE(MAX(COALESCE(date_recv, date_sent)), 0)
                 FROM messages WHERE account_id = {account_id} AND id IN ({id_list})"
            );
            let (participants, last_activity): (String, i64) =
                tx.query_row(&sql, [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let subject_norm = group
                .iter()
                .find_map(|a| a.subject_norm.clone())
                .unwrap_or_default();

            let existing: Option<i64> = find_thread
                .query_row(params![account_id, thrid], |r| r.get(0))
                .optional()?;
            let thread_id = match existing {
                Some(id) => {
                    upd_thread.execute(params![id, participants, last_activity])?;
                    id
                }
                None => {
                    insert_thread.execute(params![
                        account_id,
                        subject_norm,
                        participants,
                        last_activity,
                        now
                    ])?;
                    tx.last_insert_rowid()
                }
            };
            for id in ids {
                link_tm.execute(params![thread_id, id])?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}

// ---------------------------------------------------------------- accounts

/// Fields for a new accounts row (spec §3). SMTP endpoints (V4): presets
/// resolve theirs from `providers::ALL`; manual accounts store their own.
pub struct NewAccount<'a> {
    pub provider: &'a str,
    pub email: &'a str,
    pub display_name: Option<&'a str>,
    pub auth_type: &'a str,
    pub credential_ref: &'a str,
    pub imap_host: Option<&'a str>,
    pub imap_port: Option<u16>,
    pub smtp_host: Option<&'a str>,
    pub smtp_port: Option<u16>,
}

pub fn add_account(conn: &Connection, acc: &NewAccount<'_>) -> Result<i64, StoreError> {
    let NewAccount {
        provider,
        email,
        display_name,
        auth_type,
        credential_ref,
        imap_host,
        imap_port,
        smtp_host,
        smtp_port,
    } = acc;
    let now = now_ms();
    conn.execute(
        "INSERT INTO accounts(provider, email, display_name, auth_type, credential_ref,
                              imap_host, imap_port, smtp_host, smtp_port, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
        params![
            provider,
            email,
            display_name,
            auth_type,
            credential_ref,
            imap_host,
            imap_port,
            smtp_host,
            smtp_port,
            now
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn set_account_transport_options(
    conn: &Connection,
    account_id: i64,
    imap_tls: Option<&str>,
    smtp_username: Option<&str>,
) -> Result<(), StoreError> {
    let now = now_ms();
    conn.execute(
        "UPDATE accounts
         SET imap_tls = ?1, smtp_username = ?2, updated_at = ?3
         WHERE id = ?4",
        params![imap_tls, smtp_username, now, account_id],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn update_account_endpoints(
    conn: &Connection,
    account_id: i64,
    imap_host: Option<&str>,
    imap_port: Option<u16>,
    imap_tls: Option<&str>,
    smtp_host: Option<&str>,
    smtp_port: Option<u16>,
    smtp_username: Option<&str>,
) -> Result<(), StoreError> {
    let n = conn.execute(
        "UPDATE accounts
         SET imap_host = ?2,
             imap_port = ?3,
             imap_tls = ?4,
             smtp_host = ?5,
             smtp_port = ?6,
             smtp_username = ?7,
             last_error_kind = NULL,
             updated_at = ?8
         WHERE id = ?1",
        params![
            account_id,
            imap_host,
            imap_port,
            imap_tls,
            smtp_host,
            smtp_port,
            smtp_username,
            now_ms(),
        ],
    )?;
    if n == 0 {
        return Err(StoreError::NotFound);
    }
    Ok(())
}

// ----------------------------------------------------------------- folders

pub struct FolderUpsert {
    pub uidvalidity: u32,
    pub uidnext: u32,
    pub highestmodseq: Option<String>,
}

/// Creates or updates folder metadata. Returns `None` when UIDVALIDITY
/// changed — the caller must re-baseline: UID-keyed rows were dropped and
/// `highest_uid` reset (spec §4.2, FR-8 no-data-loss rule).
pub fn upsert_folder(
    conn: &Connection,
    account_id: i64,
    name: &str,
    role: Option<&str>,
    st: &FolderUpsert,
) -> Result<Option<FolderState>, StoreError> {
    let now = now_ms();
    let existing: Option<(i64, u32, u32)> = conn
        .query_row(
            "SELECT id, uidvalidity, highest_uid FROM folders
             WHERE account_id = ?1 AND name = ?2",
            params![account_id, name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;

    match existing {
        Some((id, old_uv, old_highest)) if old_uv == st.uidvalidity => {
            conn.execute(
                "UPDATE folders SET role = COALESCE(?2, role), uidnext = ?3,
                        highestmodseq = COALESCE(?4, highestmodseq), updated_at = ?5
                 WHERE id = ?1",
                params![id, role, st.uidnext, st.highestmodseq, now],
            )?;
            Ok(Some(FolderState {
                id,
                uidvalidity: old_uv,
                uidnext: st.uidnext,
                highest_uid: old_highest,
            }))
        }
        Some((id, _old_uv, _)) => {
            conn.execute("DELETE FROM messages WHERE folder_id = ?1", params![id])?;
            conn.execute(
                "UPDATE folders SET role = COALESCE(?2, role), uidvalidity = ?3, uidnext = ?4,
                        highestmodseq = COALESCE(?5, highestmodseq), highest_uid = 0,
                        updated_at = ?6
                 WHERE id = ?1",
                params![id, role, st.uidvalidity, st.uidnext, st.highestmodseq, now],
            )?;
            Ok(None)
        }
        None => {
            conn.execute(
                "INSERT INTO folders(account_id, name, role, uidvalidity, uidnext,
                                     highestmodseq, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                params![
                    account_id,
                    name,
                    role,
                    st.uidvalidity,
                    st.uidnext,
                    st.highestmodseq,
                    now
                ],
            )?;
            Ok(Some(FolderState {
                id: conn.last_insert_rowid(),
                uidvalidity: st.uidvalidity,
                uidnext: st.uidnext,
                highest_uid: 0,
            }))
        }
    }
}

// ---------------------------------------------------------------- messages

/// Inserts a batch in one transaction (spec §4.3: writes of 500). Idempotent
/// per (account_id, folder_id, uid) so a killed mid-batch sync can replay.
pub fn insert_messages(
    conn: &Connection,
    account_id: i64,
    folder_id: i64,
    batch: &[NewMessage],
) -> Result<usize, StoreError> {
    let now = now_ms();
    let mut inserted = 0usize;
    let tx = ImmediateTx::begin(conn)?;
    {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO messages(account_id, folder_id, uid, message_id, in_reply_to,
                  references_raw, subject, from_json, to_json, cc_json, date_sent, date_recv,
                  size, flags, list_unsubscribe, list_unsub_post, headers_json, thrid, x_gm_msgid, unread,
                  importance, importance_reasons_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?23)
             ON CONFLICT(account_id, folder_id, uid) DO UPDATE SET
               message_id = excluded.message_id,
               in_reply_to = excluded.in_reply_to,
               references_raw = excluded.references_raw,
               subject = excluded.subject,
               from_json = excluded.from_json,
               to_json = excluded.to_json,
               cc_json = excluded.cc_json,
               date_sent = excluded.date_sent,
               date_recv = excluded.date_recv,
               size = excluded.size,
               flags = excluded.flags,
               list_unsubscribe = excluded.list_unsubscribe,
               list_unsub_post = excluded.list_unsub_post,
               headers_json = COALESCE(excluded.headers_json, messages.headers_json),
               thrid = excluded.thrid,
               x_gm_msgid = COALESCE(excluded.x_gm_msgid, messages.x_gm_msgid),
               unread = excluded.unread,
               importance = COALESCE(excluded.importance, messages.importance),
               importance_reasons_json = COALESCE(excluded.importance_reasons_json, messages.importance_reasons_json),
               updated_at = excluded.updated_at",
        )?;
        for m in batch {
            let from = m
                .from
                .as_ref()
                .map(|a| serde_json::to_string(a).unwrap_or_default());
            let to =
                m.to.as_ref()
                    .map(|a| serde_json::to_string(a).unwrap_or_default());
            let cc =
                m.cc.as_ref()
                    .map(|a| serde_json::to_string(a).unwrap_or_default());
            let flags = serde_json::to_string(&m.flags).unwrap_or_else(|_| "[]".into());
            let reasons =
                serde_json::to_string(&m.importance_reasons).unwrap_or_else(|_| "[]".into());
            let n = stmt.execute(params![
                account_id,
                folder_id,
                m.uid,
                m.message_id,
                m.in_reply_to,
                m.references_raw,
                m.subject,
                from,
                to,
                cc,
                m.date_sent,
                m.date_recv,
                m.size,
                flags,
                m.list_unsubscribe,
                m.list_unsub_post,
                m.headers_json,
                m.thrid,
                m.x_gm_msgid,
                m.unread() as i64,
                m.importance,
                reasons,
                now,
            ])?;
            // execute returns 1 for insert, 1 for the update branch too; count
            // real inserts via changes() delta is unnecessary — report touched.
            let _ = n;
            inserted += 1;
        }
    }
    tx.commit()?;
    Ok(inserted)
}

/// Sets flags for one message (flag diff reconciliation, spec §4.4).
pub fn update_flags(
    conn: &Connection,
    folder_id: i64,
    uid: u32,
    flags: &[String],
) -> Result<(), StoreError> {
    let json = serde_json::to_string(flags)?;
    conn.execute(
        "UPDATE messages SET flags = ?3, unread = ?4, updated_at = ?5
         WHERE folder_id = ?1 AND uid = ?2",
        params![
            folder_id,
            uid,
            json,
            !flags.iter().any(|f| f == "\\Seen") as i64,
            now_ms()
        ],
    )?;
    Ok(())
}

/// Removes expunged UIDs for a folder (reconciliation without QRESYNC).
pub fn delete_uids(conn: &Connection, folder_id: i64, uids: &[u32]) -> Result<usize, StoreError> {
    let mut total = 0;
    for chunk in uids.chunks(500) {
        let marks = chunk.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql =
            format!("DELETE FROM messages WHERE folder_id = {folder_id} AND uid IN ({marks})");
        let mut stmt = conn.prepare_cached(&sql)?;
        total += stmt.execute(rusqlite::params_from_iter(chunk.iter()))?;
    }
    Ok(total)
}

pub fn folder_uids(conn: &Connection, folder_id: i64) -> Result<Vec<u32>, StoreError> {
    let mut stmt = conn.prepare_cached("SELECT uid FROM messages WHERE folder_id = ?1")?;
    let rows = stmt
        .query_map(params![folder_id], |r| r.get(0))?
        .collect::<Result<Vec<u32>, _>>()?;
    Ok(rows)
}

pub fn message_flags(
    conn: &Connection,
    folder_id: i64,
    uids: &[u32],
) -> Result<Vec<(u32, Vec<String>)>, StoreError> {
    let mut out = Vec::new();
    for chunk in uids.chunks(500) {
        let marks = chunk.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT uid, flags FROM messages WHERE uid IN ({marks}) AND folder_id = ?{}",
            chunk.len() + 1
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let int_values: Vec<i64> = chunk
            .iter()
            .map(|u| *u as i64)
            .chain(std::iter::once(folder_id))
            .collect();
        let rows = stmt.query_map(rusqlite::params_from_iter(int_values), |r| {
            let uid: u32 = r.get(0)?;
            let flags: String = r.get(1)?;
            Ok((uid, serde_json::from_str(&flags).unwrap_or_default()))
        })?;
        for row in rows {
            out.push(row?);
        }
    }
    Ok(out)
}

/// Stores a fetched body (lazy body fetch, spec §4.5).
pub fn set_body(
    conn: &Connection,
    message_id: i64,
    body_text: Option<&str>,
    body_html: Option<&str>,
    snippet: &str,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE messages SET body_text = ?2, body_html = ?3, snippet = ?4, updated_at = ?5
         WHERE id = ?1",
        params![message_id, body_text, body_html, snippet, now_ms()],
    )?;
    Ok(())
}

/// Replaces the cached `cid:` inline parts of one message (C-2).
pub fn set_inline_parts(
    conn: &Connection,
    message_id: i64,
    parts: &[crate::mail::transport::InlinePart],
) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM inline_parts WHERE message_id = ?1",
        params![message_id],
    )?;
    for p in parts {
        conn.execute(
            "INSERT OR REPLACE INTO inline_parts(message_id, cid, mime, data) VALUES (?1, ?2, ?3, ?4)",
            params![message_id, p.cid, p.mime, p.data],
        )?;
    }
    Ok(())
}

/// `cid → (mime, bytes)` for the renderer.
pub fn inline_parts(
    conn: &Connection,
    message_id: i64,
) -> Result<std::collections::HashMap<String, (String, Vec<u8>)>, StoreError> {
    let mut stmt =
        conn.prepare_cached("SELECT cid, mime, data FROM inline_parts WHERE message_id = ?1")?;
    let rows = stmt
        .query_map(params![message_id], |r| {
            Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?)))
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

pub fn message_id_by_uid(
    conn: &Connection,
    folder_id: i64,
    uid: u32,
) -> Result<Option<i64>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT id FROM messages WHERE folder_id = ?1 AND uid = ?2",
            params![folder_id, uid],
            |r| r.get(0),
        )
        .optional()?)
}

/// Full-text search over cached mail (FR-9 local path).
pub fn search(
    conn: &Connection,
    query: &str,
    limit: i64,
) -> Result<Vec<(i64, String, String)>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT m.id, COALESCE(m.subject, ''), COALESCE(m.from_json, '')
         FROM messages_fts f JOIN messages m ON m.id = f.rowid
         WHERE messages_fts MATCH ?1
         ORDER BY rank LIMIT ?2",
    )?;
    let rows = stmt
        .query_map(params![query, limit], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

// ---------------------------------------------------------------- contacts

/// Bookkeeping on receive (spec §4): sender contact + per-sender counter.
pub fn note_received(conn: &Connection, account_id: i64, from: &[Addr]) -> Result<(), StoreError> {
    let now = now_ms();
    for addr in from {
        // Lowercased: sender_stats keys are matched case-sensitively by the
        // opened-latch and allowlist upserts (P3-2 review fix).
        let addr = Addr {
            name: addr.name.clone(),
            email: addr.email.to_lowercase(),
        };
        conn.execute(
            "INSERT INTO contacts(account_id, email, name, recv_from, last_seen,
                                  created_at, updated_at)
             VALUES (?1, ?2, ?3, 1, ?4, ?4, ?4)
             ON CONFLICT(email) DO UPDATE SET
               recv_from = recv_from + 1, name = COALESCE(excluded.name, name),
               last_seen = excluded.last_seen, updated_at = excluded.updated_at",
            params![account_id, addr.email, addr.name, now],
        )?;
        conn.execute(
            "INSERT INTO sender_stats(account_id, sender_email, received, created_at, updated_at)
             VALUES (?1, ?2, 1, ?3, ?3)
             ON CONFLICT(account_id, sender_email) DO UPDATE SET
               received = received + 1, updated_at = excluded.updated_at",
            params![account_id, addr.email, now],
        )?;
    }
    Ok(())
}

/// Bookkeeping on send (used by the Phase-3 send path; listed here so the
/// counter lives next to `note_received`).
pub fn note_sent(conn: &Connection, to: &[Addr]) -> Result<(), StoreError> {
    let now = now_ms();
    retry_busy(|| {
        for addr in to {
            conn.execute(
                "INSERT INTO contacts(email, sent_to, last_seen, created_at, updated_at)
                 VALUES (?1, 1, ?2, ?2, ?2)
                 ON CONFLICT(email) DO UPDATE SET
                   sent_to = sent_to + 1, last_seen = excluded.last_seen,
                   updated_at = excluded.updated_at",
                params![addr.email, now],
            )?;
        }
        Ok(())
    })
}

// ---------------------------------------------------------------- settings

/// Per-sender classification corrections (D-013): JSON map
/// sender → 'important'|'other' in `sender_stats.classification_overrides`.
pub fn classification_overrides(
    conn: &Connection,
    account_id: i64,
) -> Result<std::collections::HashMap<String, String>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT sender_email, classification_overrides FROM sender_stats
         WHERE account_id = ?1 AND classification_overrides IN ('important','other')",
    )?;
    let rows = stmt
        .query_map(params![account_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<std::collections::HashMap<_, _>, _>>()?;
    Ok(rows)
}

pub fn set_classification_override(
    conn: &Connection,
    account_id: i64,
    sender_email: &str,
    importance: &str,
) -> Result<(), StoreError> {
    let now = now_ms();
    let sender_email = sender_email.to_lowercase();
    conn.execute(
        "INSERT INTO sender_stats(account_id, sender_email, classification_overrides,
                                  created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT(account_id, sender_email) DO UPDATE SET
           classification_overrides = excluded.classification_overrides,
           updated_at = excluded.updated_at",
        params![account_id, sender_email, importance, now],
    )?;
    Ok(())
}

/// The account's own address(es), lowercased — `ClassifyContext::my_addresses`.
pub fn account_addresses(conn: &Connection, account_id: i64) -> Result<Vec<String>, StoreError> {
    let email: Option<String> = conn
        .query_row(
            "SELECT email FROM accounts WHERE id = ?1",
            params![account_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(email.into_iter().map(|e| e.to_lowercase()).collect())
}

/// Senders the user has actually written to (`contacts.sent_to > 0`).
pub fn two_way_senders(conn: &Connection) -> Result<Vec<String>, StoreError> {
    let mut stmt = conn.prepare_cached("SELECT email FROM contacts WHERE sent_to > 0")?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<serde_json::Value>, StoreError> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?;
    Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
}

pub fn set_setting(
    conn: &Connection,
    key: &str,
    value: &serde_json::Value,
) -> Result<(), StoreError> {
    let now = now_ms();
    conn.execute(
        "INSERT INTO settings(key, value_json, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?3)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json,
           updated_at = excluded.updated_at",
        params![key, serde_json::to_string(value)?, now],
    )?;
    Ok(())
}

// ------------------------------------------------------------------- drafts

/// Fields for one compose draft (spec §3 `drafts`). `status` follows the
/// outbox lifecycle: draft → queued → sending → sent/deleted (FR-17/18).
#[derive(Debug, Clone)]
pub struct NewDraft<'a> {
    pub account_id: i64,
    pub thread_id: Option<i64>,
    pub to: &'a [Addr],
    pub cc: &'a [Addr],
    pub subject: &'a str,
    pub body_text: &'a str,
    pub in_reply_to: Option<&'a str>,
}

fn draft_conflict_or_not_found(conn: &Connection, draft_id: i64) -> StoreError {
    let status: Option<String> = conn
        .query_row(
            "SELECT status FROM drafts WHERE id = ?1",
            params![draft_id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    match status.as_deref() {
        Some("sending") => StoreError::Conflict("Draft is currently sending — please wait".into()),
        Some("queued") => StoreError::Conflict(
            "Draft is queued for sending — click Undo before editing it".into(),
        ),
        Some(other) => StoreError::Conflict(format!("Draft cannot be modified while {other}")),
        None => StoreError::NotFound,
    }
}

pub fn add_draft(conn: &Connection, d: &NewDraft<'_>) -> Result<i64, StoreError> {
    let now = now_ms();
    let to_s = serde_json::to_string(d.to)?;
    let cc_s = serde_json::to_string(d.cc)?;
    retry_busy(|| {
        conn.execute(
            "INSERT INTO drafts(account_id, thread_id, to_json, cc_json, subject, body_text,
                                in_reply_to, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'draft', ?8, ?8)",
            params![
                d.account_id,
                d.thread_id,
                to_s,
                cc_s,
                d.subject,
                d.body_text,
                d.in_reply_to,
                now
            ],
        )?;
        Ok(conn.last_insert_rowid())
    })
}

/// Updates a draft's editable fields (autosave). Editable rows are `'draft'` and
/// `'failed'` (re-editing or retrying a failed send resets status back to `'draft'`).
/// Queued or in-flight `'sending'` rows return `StoreError::Conflict`.
pub fn update_draft(
    conn: &Connection,
    draft_id: i64,
    to: &[Addr],
    cc: &[Addr],
    subject: &str,
    body_text: &str,
) -> Result<(), StoreError> {
    let to_s = serde_json::to_string(to)?;
    let cc_s = serde_json::to_string(cc)?;
    retry_busy(|| {
        let n = conn.execute(
            "UPDATE drafts
             SET to_json = ?2, cc_json = ?3, subject = ?4, body_text = ?5,
                 status = 'draft', error = NULL, send_after = NULL, updated_at = ?6
             WHERE id = ?1 AND status IN ('draft', 'failed')",
            params![draft_id, to_s, cc_s, subject, body_text, now_ms()],
        )?;
        if n == 0 {
            return Err(draft_conflict_or_not_found(conn, draft_id));
        }
        Ok(())
    })
}

/// Moves a draft into (or back from) a lifecycle state: queued (send
/// requested), sending, failed (+reason), or back to draft (retry).
pub fn set_draft_status(
    conn: &Connection,
    draft_id: i64,
    status: &str,
    error: Option<&str>,
) -> Result<(), StoreError> {
    retry_busy(|| {
        let n = conn.execute(
            "UPDATE drafts SET status = ?2, error = ?3, updated_at = ?4 WHERE id = ?1",
            params![draft_id, status, error, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    })
}

pub fn delete_draft(conn: &Connection, draft_id: i64) -> Result<(), StoreError> {
    retry_busy(|| {
        conn.execute("DELETE FROM drafts WHERE id = ?1", params![draft_id])?;
        Ok(())
    })
}

/// Atomically marks an editable/queued draft as queued for immediate SMTP dispatch,
/// refusing to re-queue a draft that is already `'sending'`.
pub fn queue_draft_for_immediate_send(conn: &Connection, draft_id: i64) -> Result<(), StoreError> {
    retry_busy(|| {
        let n = conn.execute(
            "UPDATE drafts SET status = 'queued', send_after = NULL, error = NULL, updated_at = ?2
             WHERE id = ?1 AND status IN ('draft','failed','queued')",
            params![draft_id, now_ms()],
        )?;
        if n == 0 {
            return Err(draft_conflict_or_not_found(conn, draft_id));
        }
        Ok(())
    })
}

/// Schedules a draft for delayed Undo Send (`send_after_ms` epoch ms).
pub fn queue_draft_send(
    conn: &Connection,
    draft_id: i64,
    send_after_ms: i64,
) -> Result<(), StoreError> {
    retry_busy(|| {
        let n = conn.execute(
            "UPDATE drafts SET status = 'queued', send_after = ?2, error = NULL, updated_at = ?3
             WHERE id = ?1 AND status IN ('draft','failed','queued')",
            params![draft_id, send_after_ms, now_ms()],
        )?;
        if n == 0 {
            return Err(draft_conflict_or_not_found(conn, draft_id));
        }
        Ok(())
    })
}

/// Reverts a queued draft back into editable `'draft'` state if not yet claimed
/// by the background sender. Returns `true` when successfully canceled.
pub fn cancel_draft_send(conn: &Connection, draft_id: i64) -> Result<bool, StoreError> {
    retry_busy(|| {
        let n = conn.execute(
            "UPDATE drafts SET status = 'draft', send_after = NULL, updated_at = ?2
             WHERE id = ?1 AND status = 'queued'",
            params![draft_id, now_ms()],
        )?;
        Ok(n > 0)
    })
}

/// Atomically claims queued drafts whose `send_after <= now_ms` (moving status
/// from `'queued'` -> `'sending'`) so a draft can never send twice even across
/// relaunches or manual flush (G-1).
pub fn claim_due_sends(conn: &Connection, now: i64) -> Result<Vec<i64>, StoreError> {
    retry_busy(|| {
        let candidates: Vec<i64> = {
            let mut stmt = conn.prepare_cached(
                "SELECT id FROM drafts
                 WHERE status = 'queued' AND (send_after IS NULL OR send_after <= ?1)
                 ORDER BY COALESCE(send_after, updated_at) ASC",
            )?;
            let rows = stmt
                .query_map(params![now], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };
        let mut claimed = Vec::new();
        for id in candidates {
            let updated = conn.execute(
                "UPDATE drafts SET status = 'sending', updated_at = ?2
                 WHERE id = ?1 AND status = 'queued'",
                params![id, now],
            )?;
            if updated > 0 {
                claimed.push(id);
            }
        }
        Ok(claimed)
    })
}

pub fn set_draft_account(
    conn: &Connection,
    draft_id: i64,
    account_id: i64,
) -> Result<(), StoreError> {
    retry_busy(|| {
        let n = conn.execute(
            "UPDATE drafts SET account_id = ?2, updated_at = ?3
             WHERE id = ?1 AND status IN ('draft', 'failed')",
            params![draft_id, account_id, now_ms()],
        )?;
        if n == 0 {
            return Err(draft_conflict_or_not_found(conn, draft_id));
        }
        Ok(())
    })
}

pub fn pending_queued_count(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM drafts WHERE status IN ('queued','sending')",
        [],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftRow {
    pub id: i64,
    pub account_id: i64,
    pub thread_id: Option<i64>,
    pub to: Vec<Addr>,
    pub cc: Vec<Addr>,
    pub subject: Option<String>,
    pub body_text: Option<String>,
    pub in_reply_to: Option<String>,
    /// draft | queued | sending | failed
    pub status: String,
    pub error: Option<String>,
    pub updated_at: i64,
    pub send_after: Option<i64>,
}

/// Outbox + drafts, newest-touched first. `only_pending` limits to the
/// outbox-shaped statuses (queued/sending/failed).
pub fn list_drafts(conn: &Connection, only_pending: bool) -> Result<Vec<DraftRow>, StoreError> {
    let sql = if only_pending {
        "SELECT id, account_id, thread_id, to_json, cc_json, subject, body_text, in_reply_to,
                status, error, updated_at, send_after
         FROM drafts WHERE status IN ('queued','sending','failed')
         ORDER BY updated_at DESC"
    } else {
        "SELECT id, account_id, thread_id, to_json, cc_json, subject, body_text, in_reply_to,
                status, error, updated_at, send_after
         FROM drafts ORDER BY updated_at DESC LIMIT 200"
    };
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt
        .query_map([], |r| {
            let to: Option<String> = r.get(3)?;
            let cc: Option<String> = r.get(4)?;
            Ok(DraftRow {
                id: r.get(0)?,
                account_id: r.get(1)?,
                thread_id: r.get(2)?,
                to: to
                    .and_then(|j| serde_json::from_str(&j).ok())
                    .unwrap_or_default(),
                cc: cc
                    .and_then(|j| serde_json::from_str(&j).ok())
                    .unwrap_or_default(),
                subject: r.get(5)?,
                body_text: r.get(6)?,
                in_reply_to: r.get(7)?,
                status: r.get(8)?,
                error: r.get(9)?,
                updated_at: r.get(10)?,
                send_after: r.get(11)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn draft_by_id(conn: &Connection, draft_id: i64) -> Result<Option<DraftRow>, StoreError> {
    Ok(list_drafts(conn, false)?
        .into_iter()
        .find(|d| d.id == draft_id))
}

// --------------------------------------------------------------- audit log

/// Appends one MCP audit row (FR-27: every mutating action is recorded,
/// append-only). `actor` is 'mcp' or 'user' per the schema check.
pub fn audit(
    conn: &Connection,
    actor: &str,
    action: &str,
    detail: serde_json::Value,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO audit_log(at, actor, action, detail_json) VALUES (?1, ?2, ?3, ?4)",
        params![now_ms(), actor, action, serde_json::to_string(&detail)?],
    )?;
    Ok(())
}

/// One audit trail row: (id, at, actor, action, detail json).
pub type AuditRow = (i64, i64, String, String, String);

pub fn audit_tail(conn: &Connection, limit: i64) -> Result<Vec<AuditRow>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, at, actor, action, COALESCE(detail_json, '')
         FROM audit_log ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = stmt
        .query_map(params![limit], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

// -------------------------------------------------- templates (D2)

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TemplateRow {
    pub id: i64,
    pub account_id: Option<i64>,
    pub name: String,
    pub subject: String,
    pub body_text: String,
    pub created_at: i64,
    pub updated_at: i64,
}

pub fn list_templates(
    conn: &Connection,
    account_id: Option<i64>,
) -> Result<Vec<TemplateRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, account_id, name, subject, body_text, created_at, updated_at
         FROM templates
         WHERE (?1 IS NULL OR account_id IS NULL OR account_id = ?1)
         ORDER BY name COLLATE NOCASE ASC, id ASC",
    )?;
    let rows = stmt
        .query_map(params![account_id], |r| {
            Ok(TemplateRow {
                id: r.get(0)?,
                account_id: r.get(1)?,
                name: r.get(2)?,
                subject: r.get(3)?,
                body_text: r.get(4)?,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn upsert_template(
    conn: &Connection,
    id: Option<i64>,
    account_id: Option<i64>,
    name: &str,
    subject: &str,
    body_text: &str,
) -> Result<i64, StoreError> {
    let now = now_ms();
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err(StoreError::NotFound);
    }
    if let Some(tid) = id {
        let n = conn.execute(
            "UPDATE templates
             SET account_id = ?2, name = ?3, subject = ?4, body_text = ?5, updated_at = ?6
             WHERE id = ?1",
            params![tid, account_id, clean_name, subject, body_text, now],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound);
        }
        return Ok(tid);
    }
    conn.execute(
        "INSERT INTO templates(account_id, name, subject, body_text, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![account_id, clean_name, subject, body_text, now],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn delete_template(conn: &Connection, id: i64) -> Result<(), StoreError> {
    conn.execute("DELETE FROM templates WHERE id = ?1", params![id])?;
    Ok(())
}

// -------------------------------------------------- rules (D4)

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleRow {
    pub id: i64,
    pub account_id: Option<i64>,
    pub name: String,
    pub enabled: bool,
    pub match_json: String,
    pub action_json: String,
    pub position: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

pub fn list_rules(conn: &Connection, account_id: Option<i64>) -> Result<Vec<RuleRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, account_id, name, enabled, match_json, action_json, position, created_at, updated_at
         FROM rules
         WHERE (?1 IS NULL OR account_id IS NULL OR account_id = ?1)
         ORDER BY position ASC, id ASC",
    )?;
    let rows = stmt
        .query_map(params![account_id], |r| {
            Ok(RuleRow {
                id: r.get(0)?,
                account_id: r.get(1)?,
                name: r.get(2)?,
                enabled: r.get::<_, i64>(3)? != 0,
                match_json: r.get(4)?,
                action_json: r.get(5)?,
                position: r.get(6)?,
                created_at: r.get(7)?,
                updated_at: r.get(8)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[allow(clippy::too_many_arguments)]
pub fn upsert_rule(
    conn: &Connection,
    id: Option<i64>,
    account_id: Option<i64>,
    name: &str,
    enabled: bool,
    match_json: &str,
    action_json: &str,
    position: i64,
) -> Result<i64, StoreError> {
    let now = now_ms();
    let clean_name = name.trim();
    if let Some(rid) = id {
        let n = conn.execute(
            "UPDATE rules
             SET account_id = ?2, name = ?3, enabled = ?4, match_json = ?5,
                 action_json = ?6, position = ?7, updated_at = ?8
             WHERE id = ?1",
            params![
                rid,
                account_id,
                clean_name,
                enabled as i64,
                match_json,
                action_json,
                position,
                now
            ],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound);
        }
        return Ok(rid);
    }
    conn.execute(
        "INSERT INTO rules(account_id, name, enabled, match_json, action_json, position, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![
            account_id,
            clean_name,
            enabled as i64,
            match_json,
            action_json,
            position,
            now
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn delete_rule(conn: &Connection, id: i64) -> Result<(), StoreError> {
    conn.execute("DELETE FROM rules WHERE id = ?1", params![id])?;
    Ok(())
}

// -------------------------------------------------- block & screener (D5)

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SenderPolicyRow {
    pub account_id: i64,
    pub sender_email: String,
    pub received: i64,
    pub blocked: bool,
    /// `0` = unscreened / first-time, `1` = approved, `-1` = screened out.
    pub screened: i64,
    pub updated_at: i64,
}

pub fn block_sender(conn: &Connection, account_id: i64, email: &str) -> Result<(), StoreError> {
    let now = now_ms();
    let norm = email.trim().to_ascii_lowercase();
    conn.execute(
        "INSERT INTO sender_stats(account_id, sender_email, blocked, screened, created_at, updated_at)
         VALUES (?1, ?2, 1, -1, ?3, ?3)
         ON CONFLICT(account_id, sender_email) DO UPDATE SET
           blocked = 1,
           screened = -1,
           updated_at = excluded.updated_at",
        params![account_id, norm, now],
    )?;
    Ok(())
}

pub fn unblock_sender(conn: &Connection, account_id: i64, email: &str) -> Result<(), StoreError> {
    let now = now_ms();
    let norm = email.trim().to_ascii_lowercase();
    conn.execute(
        "UPDATE sender_stats SET blocked = 0, screened = CASE WHEN screened = -1 THEN 0 ELSE screened END, updated_at = ?3
         WHERE account_id = ?1 AND sender_email = ?2",
        params![account_id, norm, now],
    )?;
    Ok(())
}

pub fn screen_sender(
    conn: &Connection,
    account_id: i64,
    email: &str,
    decision: i64,
) -> Result<(), StoreError> {
    let now = now_ms();
    let norm = email.trim().to_ascii_lowercase();
    let blocked = if decision < 0 { 1 } else { 0 };
    conn.execute(
        "INSERT INTO sender_stats(account_id, sender_email, blocked, screened, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)
         ON CONFLICT(account_id, sender_email) DO UPDATE SET
           blocked = excluded.blocked,
           screened = excluded.screened,
           updated_at = excluded.updated_at",
        params![account_id, norm, blocked, decision, now],
    )?;
    Ok(())
}

pub fn is_sender_blocked(
    conn: &Connection,
    account_id: i64,
    email: &str,
) -> Result<bool, StoreError> {
    let norm = email.trim().to_ascii_lowercase();
    let found: Option<i64> = conn
        .query_row(
            "SELECT blocked FROM sender_stats WHERE account_id = ?1 AND sender_email = ?2",
            params![account_id, norm],
            |r| r.get(0),
        )
        .optional()?;
    Ok(found.unwrap_or(0) != 0)
}

pub fn list_blocked_senders(
    conn: &Connection,
    account_id: Option<i64>,
) -> Result<Vec<SenderPolicyRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT account_id, sender_email, received, blocked, screened, updated_at
         FROM sender_stats
         WHERE blocked = 1 AND (?1 IS NULL OR account_id = ?1)
         ORDER BY updated_at DESC",
    )?;
    let rows = stmt
        .query_map(params![account_id], |r| {
            Ok(SenderPolicyRow {
                account_id: r.get(0)?,
                sender_email: r.get(1)?,
                received: r.get(2)?,
                blocked: r.get::<_, i64>(3)? != 0,
                screened: r.get(4)?,
                updated_at: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn list_screener_senders(
    conn: &Connection,
    account_id: Option<i64>,
) -> Result<Vec<SenderPolicyRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT account_id, sender_email, received, blocked, screened, updated_at
         FROM sender_stats
         WHERE screened = 0 AND blocked = 0 AND received > 0
           AND (?1 IS NULL OR account_id = ?1)
         ORDER BY updated_at DESC
         LIMIT 100",
    )?;
    let rows = stmt
        .query_map(params![account_id], |r| {
            Ok(SenderPolicyRow {
                account_id: r.get(0)?,
                sender_email: r.get(1)?,
                received: r.get(2)?,
                blocked: r.get::<_, i64>(3)? != 0,
                screened: r.get(4)?,
                updated_at: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

// -------------------------------------------------- snooze (Phase G)

pub fn set_snooze(
    conn: &Connection,
    thrid: &str,
    snoozed_until_ms: i64,
    return_on_reply: bool,
) -> Result<(), StoreError> {
    let accounts: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT DISTINCT account_id FROM messages WHERE thrid = ?1")?;
        let rows = stmt
            .query_map(params![thrid], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        rows
    };
    let now = now_ms();
    for acc in accounts {
        conn.execute(
            "INSERT INTO thread_state(account_id, thrid, snoozed_until, resurfaced_at, snooze_return_on_reply, updated_at)
             VALUES (?1, ?2, ?3, NULL, ?4, ?5)
             ON CONFLICT(account_id, thrid) DO UPDATE SET
               snoozed_until = excluded.snoozed_until,
               resurfaced_at = NULL,
               snooze_return_on_reply = excluded.snooze_return_on_reply,
               updated_at = excluded.updated_at",
            params![acc, thrid, snoozed_until_ms, return_on_reply as i64, now],
        )?;
    }
    Ok(())
}

pub fn unsnooze_thread(conn: &Connection, thrid: &str) -> Result<(), StoreError> {
    let now = now_ms();
    conn.execute(
        "UPDATE thread_state
         SET snoozed_until = NULL, resurfaced_at = NULL, updated_at = ?2
         WHERE thrid = ?1",
        params![thrid, now],
    )?;
    Ok(())
}

pub fn dismiss_snooze_chip(conn: &Connection, thrid: &str) -> Result<(), StoreError> {
    let now = now_ms();
    conn.execute(
        "UPDATE thread_state
         SET resurfaced_at = NULL, updated_at = ?2
         WHERE thrid = ?1 AND resurfaced_at IS NOT NULL",
        params![thrid, now],
    )?;
    Ok(())
}

/// Claims all due snoozes (`snoozed_until <= now_ms`), marks their inbox
/// messages unread, sets `resurfaced_at = now_ms`, and returns
/// `(account_id, thrid, subject)`.
pub fn claim_due_snoozes(
    conn: &Connection,
    now: i64,
) -> Result<Vec<(i64, String, String)>, StoreError> {
    let due: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT account_id, thrid FROM thread_state
             WHERE snoozed_until IS NOT NULL AND snoozed_until <= ?1",
        )?;
        let rows = stmt
            .query_map(params![now], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        rows
    };
    if due.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(due.len());
    for (account_id, thrid) in due {
        let changed = conn.execute(
            "UPDATE thread_state
             SET snoozed_until = NULL, resurfaced_at = ?3, updated_at = ?3
             WHERE account_id = ?1 AND thrid = ?2
               AND snoozed_until IS NOT NULL AND snoozed_until <= ?3",
            params![account_id, thrid, now],
        )?;
        if changed == 0 {
            continue;
        }
        conn.execute(
            "UPDATE messages SET unread = 1, updated_at = ?3
             WHERE account_id = ?1 AND thrid = ?2",
            params![account_id, thrid, now],
        )?;
        let subject: String = conn
            .query_row(
                "SELECT COALESCE(subject, '') FROM messages
                 WHERE account_id = ?1 AND thrid = ?2
                 ORDER BY COALESCE(date_recv, date_sent, 0) DESC LIMIT 1",
                params![account_id, thrid],
                |r| r.get(0),
            )
            .unwrap_or_default();
        out.push((account_id, thrid, subject));
    }
    Ok(out)
}

/// Wakes snoozed threads early when a new incoming message lands in them and
/// `snooze_return_on_reply = 1`.
pub fn clear_snooze_on_reply_for_messages(
    conn: &Connection,
    account_id: i64,
    message_ids: &[i64],
) -> Result<usize, StoreError> {
    if message_ids.is_empty() {
        return Ok(0);
    }
    let now = now_ms();
    let mut woken = 0usize;
    for &msg_id in message_ids {
        let thrid: Option<String> = conn
            .query_row(
                "SELECT thrid FROM messages WHERE id = ?1 AND account_id = ?2",
                params![msg_id, account_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        if let Some(thrid) = thrid {
            let n = conn.execute(
                "UPDATE thread_state
                 SET snoozed_until = NULL, resurfaced_at = ?3, updated_at = ?3
                 WHERE account_id = ?1 AND thrid = ?2
                   AND snoozed_until IS NOT NULL AND snooze_return_on_reply = 1",
                params![account_id, thrid, now],
            )?;
            woken += n;
        }
    }
    Ok(woken)
}
