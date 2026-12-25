//! Sync engine (spec §4): header-only backfill in idempotent batches, new-mail
//! incremental fetch, expunge/flag reconciliation without QRESYNC, lazy body
//! fetch, JWZ threading and contact bookkeeping. Pure functions over
//! `MailTransport` + `Store` so the L3 mock drives every path.

use std::time::Duration;

use crate::mail::headers::{parse_address_list, parse_rfc2822_date};
use crate::mail::thread::assign_threads;
use crate::mail::transport::{
    FetchedMeta, IdleEvent, MailTransport, SearchField, TransportError, UidRange,
};
use crate::store::dao::{self, NewMessage};
use crate::store::Store;

pub const DEFAULT_BACKFILL_DAYS: i64 = 90;
pub const DEFAULT_BATCH_SIZE: usize = 500;
pub const BODY_PREFETCH_LIMIT: usize = 50;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("transport: {0}")]
    Transport(#[from] TransportError),
    #[error("store: {0}")]
    Store(#[from] crate::store::StoreError),
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
}

#[derive(Debug, Default, PartialEq)]
pub struct SyncOutcome {
    pub backfilled: usize,
    pub fetched_new: usize,
    pub flags_updated: usize,
    pub expunged: usize,
    pub rebaselined: bool,
    pub new_unread_inbox_ids: Vec<i64>,
}

#[derive(Debug, Clone)]
pub struct SyncOptions {
    pub backfill_days: i64,
    pub batch_size: usize,
}

impl Default for SyncOptions {
    fn default() -> Self {
        SyncOptions {
            backfill_days: DEFAULT_BACKFILL_DAYS,
            batch_size: DEFAULT_BATCH_SIZE,
        }
    }
}

fn meta_to_new_message(m: &FetchedMeta) -> NewMessage {
    let h = &m.headers;
    NewMessage {
        uid: m.uid,
        message_id: h.get("message-id").cloned(),
        in_reply_to: h.get("in-reply-to").cloned(),
        references_raw: h.get("references").cloned(),
        subject: h.get("subject").cloned(),
        from: h.get("from").map(|s| parse_address_list(s)),
        to: h.get("to").map(|s| parse_address_list(s)),
        cc: h.get("cc").map(|s| parse_address_list(s)),
        date_sent: h.get("date").and_then(|s| parse_rfc2822_date(s)),
        date_recv: Some(m.internaldate_ms),
        size: Some(m.size as i64),
        flags: m.flags.clone(),
        list_unsubscribe: h.get("list-unsubscribe").cloned(),
        list_unsub_post: h.get("list-unsubscribe-post").cloned(),
        headers_json: h
            .get("content-type")
            .map(|ct| serde_json::json!({ "content-type": ct }).to_string()),
        thrid: m.thrid.clone(),
        x_gm_msgid: m.x_gm_msgid.clone(),
        // Verdict filled in by store_batch (classification needs DB context).
        importance: None,
        importance_reasons: Vec::new(),
    }
}

/// Runs one full sync of `mailbox`: select, incremental fetch of new mail,
/// backfill when needed, reconciliation, threading and contact bookkeeping.
pub fn sync_folder(
    t: &mut dyn MailTransport,
    store: &Store,
    account_id: i64,
    mailbox: &str,
    opts: &SyncOptions,
) -> Result<SyncOutcome, SyncError> {
    let role = t
        .list_folders()?
        .into_iter()
        .find(|f| f.name == mailbox)
        .and_then(|f| f.role);
    sync_folder_with_role(t, store, account_id, mailbox, role, opts)
}

/// Same as [`sync_folder`], reusing an already-fetched [`SpecialRole`] so
/// multi-folder sync cycles issue only one `LIST` command per account.
pub fn sync_folder_with_role(
    t: &mut dyn MailTransport,
    store: &Store,
    account_id: i64,
    mailbox: &str,
    role: Option<crate::mail::transport::SpecialRole>,
    opts: &SyncOptions,
) -> Result<SyncOutcome, SyncError> {
    let mut outcome = SyncOutcome::default();
    let conn = store.conn();

    // Watermarks are read *before* upsert_folder writes the fresh SELECT data.
    let prior = dao::folder_state_by_name(conn, account_id, mailbox)?;
    // Query STATUS (MESSAGES UNSEEN) *before* SELECT per RFC 3501 §6.3.10 so we
    // never execute STATUS on the currently selected mailbox.
    let server_counts = t.status_unseen(mailbox).ok();

    let sel = t.select(mailbox)?;
    dao::upsert_folder(
        conn,
        account_id,
        mailbox,
        role.map(|r| r.as_str()),
        &dao::FolderUpsert {
            uidvalidity: sel.uidvalidity,
            uidnext: sel.uidnext,
            highestmodseq: sel.highestmodseq,
        },
    )?;
    let folder_id = dao::folder_state_by_name(conn, account_id, mailbox)?
        .expect("folder row exists after upsert")
        .id;
    if let Some((srv_msgs, srv_unseen)) = server_counts {
        let _ = dao::set_folder_server_counts(conn, folder_id, srv_unseen, srv_msgs);
    }

    let mut new_unread_uids: Vec<u32> = Vec::new();
    let mut new_all_uids: Vec<u32> = Vec::new();
    match (&prior, sel.uidvalidity) {
        // Fresh folder: backfill covers everything up to UIDNEXT.
        (None, _) => {
            outcome.backfilled += backfill(t, conn, account_id, folder_id, sel.uidnext, opts)?;
        }
        // UIDVALIDITY changed: upsert already dropped the folder's rows and
        // reset its watermarks — re-baseline by backfilling again (spec §4.2).
        (Some(_), _)
            if prior
                .as_ref()
                .is_some_and(|p| p.uidvalidity != sel.uidvalidity) =>
        {
            outcome.rebaselined = true;
            outcome.backfilled += backfill(t, conn, account_id, folder_id, sel.uidnext, opts)?;
        }
        // Steady state: new mail above the prior UIDNEXT watermark.
        (Some(prior_state), _) => {
            if sel.uidnext > prior_state.uidnext {
                let metas = t.uid_fetch_headers(UidRange::Interval {
                    from: prior_state.uidnext,
                    to: sel.uidnext - 1,
                })?;
                if role == Some(crate::mail::transport::SpecialRole::Inbox) {
                    new_all_uids = metas.iter().map(|m| m.uid).collect();
                    new_unread_uids = metas
                        .iter()
                        .filter(|m| !m.flags.iter().any(|f| f == "\\Seen"))
                        .map(|m| m.uid)
                        .collect();
                }
                outcome.fetched_new += store_batch(conn, account_id, folder_id, &metas)?;
            }
            if prior_state.highest_uid != 1 {
                outcome.backfilled += backfill(t, conn, account_id, folder_id, sel.uidnext, opts)?;
            }
        }
    }

    // Reconciliation without QRESYNC (spec §4.4).
    let (expunged, flags_updated) = reconcile(conn, t, folder_id)?;
    outcome.expunged = expunged;
    outcome.flags_updated = flags_updated;

    dao::set_account_sync_state(conn, account_id, "synced", Some(dao::now_ms()))?;
    rethread(store, account_id)?;

    if !new_all_uids.is_empty() {
        let mut arrived_ids = Vec::with_capacity(new_all_uids.len());
        for uid in &new_all_uids {
            if let Ok(Some(id)) = dao::message_id_by_uid(conn, folder_id, *uid) {
                arrived_ids.push(id);
            }
        }
        let _ = dao::clear_snooze_on_reply_for_messages(conn, account_id, &arrived_ids);
        let _ = crate::mail::rules::evaluate_new_messages(Some(t), store, account_id, &arrived_ids);
    }

    if !new_unread_uids.is_empty() {
        for uid in new_unread_uids {
            if let Ok(Some(id)) = dao::message_id_by_uid(conn, folder_id, uid) {
                outcome.new_unread_inbox_ids.push(id);
            }
        }
    }

    Ok(outcome)
}

/// Inserts fetched metas + classification + contact bookkeeping; returns
/// rows touched. Classification context loads once per batch (D-013: rules
/// only, instant, offline).
fn store_batch(
    conn: &rusqlite::Connection,
    account_id: i64,
    folder_id: i64,
    metas: &[FetchedMeta],
) -> Result<usize, SyncError> {
    if metas.is_empty() {
        return Ok(0);
    }
    let ctx = crate::classify::ClassifyContext {
        my_addresses: dao::account_addresses(conn, account_id)?,
        sender_overrides: dao::classification_overrides(conn, account_id)?
            .into_iter()
            .filter_map(|(k, v)| crate::classify::Importance::parse(&v).map(|i| (k, i)))
            .collect(),
        two_way_senders: dao::two_way_senders(conn)?,
    };
    let batch: Vec<NewMessage> = metas
        .iter()
        .map(|m| {
            let mut nm = meta_to_new_message(m);
            let verdict = crate::classify::classify(&nm, &ctx);
            nm.importance = Some(verdict.importance.as_str().to_string());
            nm.importance_reasons = verdict.reasons.into_iter().map(|r| r.to_string()).collect();
            nm
        })
        .collect();
    let froms: Vec<_> = batch
        .iter()
        .filter_map(|m| m.from.clone())
        .flatten()
        .collect();
    let n = dao::insert_messages(conn, account_id, folder_id, &batch)?;
    if !froms.is_empty() {
        dao::note_received(conn, account_id, &froms)?;
    }
    Ok(n)
}

/// Newest-first batched backfill; each batch commits together with the cursor
/// so a kill mid-backfill resumes without duplicates or loss (spec §4.3, V-2.3).
/// Cursor semantics on `folders.highest_uid`: lowest contiguous covered UID,
/// `1` = backfill complete.
fn backfill(
    t: &mut dyn MailTransport,
    conn: &rusqlite::Connection,
    account_id: i64,
    folder_id: i64,
    server_uidnext: u32,
    opts: &SyncOptions,
) -> Result<usize, SyncError> {
    let mut total = 0usize;
    let cutoff_ms = dao::now_ms() - opts.backfill_days * 86_400_000;
    loop {
        let cursor = folder_highest(conn, folder_id)?;
        let batch_end = match cursor {
            0 => server_uidnext.saturating_sub(1),
            1 => break, // already complete
            n => n - 1, // continue below the covered range
        };
        if batch_end == 0 {
            dao::set_folder_highest_uid(conn, folder_id, 1)?;
            break;
        }
        let batch_start = batch_end.saturating_sub(opts.batch_size as u32 - 1).max(1);
        let metas = t.uid_fetch_headers(UidRange::Interval {
            from: batch_start,
            to: batch_end,
        })?;
        if metas.is_empty() {
            if batch_start <= 1 {
                dao::set_folder_highest_uid(conn, folder_id, 1)?;
                break;
            }
            // Expunged ranges create empty UID windows above older mail; jump
            // directly to the highest UID below `batch_start` if any exists.
            let next_below = t
                .uid_search_all()?
                .into_iter()
                .filter(|&uid| uid < batch_start)
                .max();
            match next_below {
                Some(uid) if uid >= 1 => {
                    dao::set_folder_highest_uid(conn, folder_id, uid.saturating_add(1))?;
                    continue;
                }
                _ => {
                    dao::set_folder_highest_uid(conn, folder_id, 1)?;
                    break;
                }
            }
        }
        total += store_batch(conn, account_id, folder_id, &metas)?;
        // Cursor advances to the batch start only after the batch write; a
        // kill between the two replays the batch idempotently (upsert).
        dao::set_folder_highest_uid(conn, folder_id, batch_start)?;

        let oldest = metas.iter().map(|m| m.internaldate_ms).min().unwrap_or(0);
        if (oldest != 0 && oldest < cutoff_ms) || batch_start == 1 {
            dao::set_folder_highest_uid(conn, folder_id, 1)?;
            break;
        }
    }
    Ok(total)
}

fn folder_highest(conn: &rusqlite::Connection, folder_id: i64) -> Result<u32, SyncError> {
    Ok(conn.query_row(
        "SELECT highest_uid FROM folders WHERE id = ?1",
        [folder_id],
        |r| r.get(0),
    )?)
}

/// Expunge + flag reconciliation without QRESYNC (spec §4.4): UID SEARCH ALL
/// diff for vanishes, then a FLAGS snapshot diff for changes.
fn reconcile(
    conn: &rusqlite::Connection,
    t: &mut dyn MailTransport,
    folder_id: i64,
) -> Result<(usize, usize), SyncError> {
    let local = dao::folder_uids(conn, folder_id)?;
    if local.is_empty() {
        return Ok((0, 0));
    }
    let remote: std::collections::HashSet<u32> = t.uid_search_all()?.into_iter().collect();
    let expunged: Vec<u32> = local
        .iter()
        .copied()
        .filter(|u| !remote.contains(u))
        .collect();
    let removed = dao::delete_uids(conn, folder_id, &expunged)?;

    let mut flags_updated = 0usize;
    let local_flags = dao::message_flags(conn, folder_id, &local)?;
    let local_map: std::collections::HashMap<u32, Vec<String>> = local_flags.into_iter().collect();
    for (uid, remote_flags) in t.fetch_flags(UidRange::All)? {
        if let Some(local_flags) = local_map.get(&uid) {
            if local_flags.len() != remote_flags.len()
                || local_flags.iter().any(|f| !remote_flags.contains(f))
            {
                dao::update_flags(conn, folder_id, uid, &remote_flags)?;
                flags_updated += 1;
            }
        }
    }
    Ok((removed, flags_updated))
}

/// Recomputes JWZ threading for the account and persists it (D-010).
/// X-GM-THRID values were stored at insert time and flow through unmodified.
pub fn rethread(store: &Store, account_id: i64) -> Result<(), SyncError> {
    let conn = store.conn();
    let inputs = dao::thread_inputs(conn, account_id)?;
    if inputs.is_empty() {
        return Ok(());
    }
    let assignments = assign_threads(&inputs);
    dao::apply_threads(conn, account_id, &assignments)?;
    Ok(())
}

/// Background preview prefetch (spec §4.5, B-3): the newest messages of
/// `mailbox` that have no cached body, read or unread, `limit` per cycle so
/// every list row gets its own preview without a bandwidth spike. The
/// function SELECTs `mailbox` itself — it never trusts the caller's
/// selection (the pre-D-053 bug that poisoned 416 bodies, RC-6).
pub fn fetch_missing_bodies(
    t: &mut dyn MailTransport,
    store: &Store,
    mailbox: &str,
    folder_id: i64,
    limit: usize,
) -> Result<usize, SyncError> {
    let conn = store.conn();
    let targets: Vec<(i64, u32, Option<String>, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT id, uid, subject, message_id FROM messages
             WHERE folder_id = ?1 AND body_text IS NULL AND body_html IS NULL
             ORDER BY date_recv DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map([folder_id, limit as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<_, _>>()?;
        rows
    };
    if targets.is_empty() {
        return Ok(0);
    }
    t.select(mailbox)?;
    let mut fetched = 0usize;
    for (row_id, uid, subject, message_id) in targets {
        if fetch_and_store_body(
            t,
            conn,
            row_id,
            uid,
            subject.as_deref(),
            message_id.as_deref(),
        )? {
            fetched += 1;
        }
    }
    Ok(fetched)
}

/// Strips angle brackets/whitespace and lower-cases a Message-ID for
/// comparison (stored ids keep `<…>`, mail-parser returns the bare id).
fn norm_message_id(id: &str) -> String {
    id.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
        .to_ascii_lowercase()
}

/// Fetches one body by UID from the *currently selected* mailbox and stores
/// it, refusing a body whose Message-ID differs from the row's (RC-7 guard).
/// Returns whether a body was stored.
pub fn fetch_and_store_body(
    t: &mut dyn MailTransport,
    conn: &rusqlite::Connection,
    row_id: i64,
    uid: u32,
    subject: Option<&str>,
    expected_message_id: Option<&str>,
) -> Result<bool, SyncError> {
    let Some(body) = t.fetch_body(uid)? else {
        return Ok(false);
    };
    store_fetched_body(conn, row_id, uid, subject, expected_message_id, &body)
}

/// Store half of [`fetch_and_store_body`], usable after a network fetch done
/// without holding the store (fetch-on-open path).
pub fn store_fetched_body(
    conn: &rusqlite::Connection,
    row_id: i64,
    uid: u32,
    subject: Option<&str>,
    expected_message_id: Option<&str>,
    body: &crate::mail::transport::BodyData,
) -> Result<bool, SyncError> {
    if let (Some(want), Some(got)) = (expected_message_id, body.message_id.as_deref()) {
        if !want.trim().is_empty() && norm_message_id(want) != norm_message_id(got) {
            crate::platform::applog::record(
                "warn",
                format!("body fetch for uid {uid} returned a different message; not stored"),
            );
            return Ok(false);
        }
    }
    let snippet = snippet_from(
        body.text.as_deref(),
        body.html.as_deref(),
        subject.unwrap_or(""),
    );
    // Record an explicit empty string when a valid message has neither text nor
    // HTML body (e.g., attachment-only or empty message) so `has_body` flips to
    // true and fetch-on-open does not retry indefinitely.
    let stored_text = if body.text.is_none() && body.html.is_none() {
        Some("")
    } else {
        body.text.as_deref()
    };
    dao::set_body(conn, row_id, stored_text, body.html.as_deref(), &snippet)?;
    dao::set_inline_parts(conn, row_id, &body.inline_parts)?;
    crate::calendar::ingest_from_body(conn, row_id, &body.calendars)?;
    Ok(true)
}

/// Snippet = first plain-text characters of the body (HTML crudely stripped
/// for snippet purposes only; real sanitization is the Phase-3 render pipeline).
fn snippet_from(text: Option<&str>, html: Option<&str>, subject: &str) -> String {
    let raw = match (text, html) {
        (Some(t), _) => t.to_string(),
        (None, Some(h)) => h.to_string(),
        _ => subject.to_string(),
    };
    let stripped = if raw.contains('<') {
        let mut out = String::with_capacity(raw.len());
        let mut in_tag = false;
        for ch in raw.chars() {
            match ch {
                '<' => in_tag = true,
                '>' => in_tag = false,
                c if !in_tag => out.push(c),
                _ => {}
            }
        }
        out
    } else {
        raw
    };
    stripped
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(160)
        .collect()
}

/// Maps one IDLE round onto the store (spec §4.4 steady state); the async
/// driver loop calls this after each `idle_once`.
pub fn apply_idle_event(
    t: &mut dyn MailTransport,
    store: &Store,
    account_id: i64,
    folder_id: i64,
    event: IdleEvent,
) -> Result<SyncOutcome, SyncError> {
    let conn = store.conn();
    let mut outcome = SyncOutcome::default();
    let mut arrived_uids: Vec<u32> = Vec::new();
    match event {
        IdleEvent::Quiet => {}
        IdleEvent::Exists(_) => {
            let (n, uids) = fetch_new_above_watermark(t, conn, account_id, folder_id)?;
            outcome.fetched_new += n;
            arrived_uids = uids;
        }
        IdleEvent::FlagsChanged(uids) => {
            let (from, to) = uids
                .iter()
                .fold((u32::MAX, 0u32), |(lo, hi), u| (lo.min(*u), hi.max(*u)));
            for (uid, flags) in t.fetch_flags(UidRange::Interval { from, to })? {
                if uids.contains(&uid) {
                    dao::update_flags(conn, folder_id, uid, &flags)?;
                    outcome.flags_updated += 1;
                }
            }
        }
        IdleEvent::Expunged(uids) => {
            outcome.expunged += dao::delete_uids(conn, folder_id, &uids)?;
        }
    }
    rethread(store, account_id)?;
    if !arrived_uids.is_empty() {
        let folder_role: Option<String> = conn
            .query_row("SELECT role FROM folders WHERE id = ?1", [folder_id], |r| {
                r.get(0)
            })
            .ok()
            .flatten();
        if folder_role.as_deref() == Some("inbox") {
            let mut arrived_ids = Vec::with_capacity(arrived_uids.len());
            for uid in &arrived_uids {
                if let Ok(Some(id)) = dao::message_id_by_uid(conn, folder_id, *uid) {
                    arrived_ids.push(id);
                }
            }
            let _ = dao::clear_snooze_on_reply_for_messages(conn, account_id, &arrived_ids);
            let _ =
                crate::mail::rules::evaluate_new_messages(Some(t), store, account_id, &arrived_ids);
        }
    }
    Ok(outcome)
}

fn fetch_new_above_watermark(
    t: &mut dyn MailTransport,
    conn: &rusqlite::Connection,
    account_id: i64,
    folder_id: i64,
) -> Result<(usize, Vec<u32>), SyncError> {
    let mailbox: String =
        conn.query_row("SELECT name FROM folders WHERE id = ?1", [folder_id], |r| {
            r.get(0)
        })?;
    let stored_uidnext: u32 = conn.query_row(
        "SELECT uidnext FROM folders WHERE id = ?1",
        [folder_id],
        |r| r.get(0),
    )?;
    let sel = t.select(&mailbox)?;
    if sel.uidnext <= stored_uidnext {
        return Ok((0, Vec::new()));
    }
    let metas = t.uid_fetch_headers(UidRange::Interval {
        from: stored_uidnext,
        to: sel.uidnext - 1,
    })?;
    let uids: Vec<u32> = metas.iter().map(|m| m.uid).collect();
    let n = store_batch(conn, account_id, folder_id, &metas)?;
    dao::set_folder_uidnext(conn, folder_id, sel.uidnext)?;
    Ok((n, uids))
}

/// Reconnect backoff: 1 s doubling to a 60 s cap (spec §11).
pub fn backoff_delay(attempt: u32) -> Duration {
    let secs = 1u64.checked_shl(attempt.min(6)).unwrap_or(60);
    Duration::from_secs(secs.min(60))
}

/// Server-side search expansion (FR-9 completion): runs `UID SEARCH` on the
/// account's inbox and returns the matched header metas — network only, no
/// store access, so the caller can ingest them under a short lock. Caps the
/// expansion to keep the command snappy.
pub const SERVER_SEARCH_LIMIT: usize = 100;

pub fn server_search_fetch(
    t: &mut dyn MailTransport,
    field: SearchField,
    needle: &str,
) -> Result<Vec<FetchedMeta>, SyncError> {
    server_search_fetch_in(t, "INBOX", field, needle)
}

pub fn server_search_fetch_in(
    t: &mut dyn MailTransport,
    mailbox: &str,
    field: SearchField,
    needle: &str,
) -> Result<Vec<FetchedMeta>, SyncError> {
    let uids = t
        .select(mailbox)
        .and_then(|_| t.uid_search(field, needle))?;
    let uids: Vec<u32> = uids.into_iter().take(SERVER_SEARCH_LIMIT).collect();
    let mut metas = Vec::new();
    for uid in uids {
        metas.extend(t.uid_fetch_headers(UidRange::Interval { from: uid, to: uid })?);
    }
    Ok(metas)
}

/// Ingests fetched header metas into the cache (classification + persist +
/// rethread). Network-free; safe under the command-side lock.
pub fn ingest_headers(
    store: &Store,
    account_id: i64,
    folder_id: i64,
    metas: &[FetchedMeta],
) -> Result<usize, SyncError> {
    let n = store_batch(store.conn(), account_id, folder_id, metas)?;
    if n > 0 {
        rethread(store, account_id)?;
    }
    Ok(n)
}

#[cfg(test)]
mod tests;
