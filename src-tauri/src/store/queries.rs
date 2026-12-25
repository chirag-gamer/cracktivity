//! Read queries + local mutations for the UI layer (FR-8 offline hydration):
//! everything here answers from the local cache only — no transport, no
//! network. Shapes are `Serialize` so commands return them verbatim.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use super::dao::{self, Addr};
use super::StoreError;

#[derive(Debug, Clone, Serialize)]
pub struct AccountSummary {
    pub id: i64,
    pub provider: String,
    pub email: String,
    pub display_name: Option<String>,
    pub sync_state: String,
    pub enabled: bool,
    /// Unread messages across the account's inbox folders.
    pub unread: i64,
    pub color: Option<String>,
    pub initials: Option<String>,
    pub notify_mode: String,
    pub auth_type: String,
    pub last_ok_at: Option<i64>,
    pub imap_host: Option<String>,
    pub imap_port: Option<u16>,
    pub smtp_host: Option<String>,
    pub smtp_port: Option<u16>,
    pub signature: Option<String>,
}

pub fn list_accounts(conn: &Connection) -> Result<Vec<AccountSummary>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT a.id, a.provider, a.email, a.display_name, a.sync_state, a.enabled,
                (SELECT COUNT(*) FROM messages m
                 JOIN folders f ON f.id = m.folder_id AND f.role = 'inbox'
                 WHERE m.account_id = a.id AND m.unread = 1),
                a.color, a.initials, a.notify_mode, a.auth_type, a.last_full_sync_at,
                a.imap_host, a.imap_port, a.smtp_host, a.smtp_port, a.signature
         FROM accounts a ORDER BY a.ord, a.id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(AccountSummary {
                id: r.get(0)?,
                provider: r.get(1)?,
                email: r.get(2)?,
                display_name: r.get(3)?,
                sync_state: r.get(4)?,
                enabled: r.get(5)?,
                unread: r.get(6)?,
                color: r.get(7)?,
                initials: r.get(8)?,
                notify_mode: r.get(9)?,
                auth_type: r.get(10)?,
                last_ok_at: r.get(11)?,
                imap_host: r.get(12)?,
                imap_port: r.get(13)?,
                smtp_host: r.get(14)?,
                smtp_port: r.get(15)?,
                signature: r.get(16)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Which inbox the list shows. `Unified` = all accounts (FR-11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Unified,
    Account(i64),
}

/// Importance filter on the list view (FR-11 split views: Important + All).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportanceFilter {
    All,
    Important,
}

/// Which mailbox folder role the list/thread view renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderFilter {
    Inbox,
    Sent,
    Drafts,
    Archive,
    Junk,
    Trash,
    Snoozed,
}

impl FolderFilter {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("sent") => Self::Sent,
            Some("drafts") => Self::Drafts,
            Some("archive") => Self::Archive,
            Some("junk") | Some("spam") => Self::Junk,
            Some("trash") => Self::Trash,
            Some("snoozed") => Self::Snoozed,
            _ => Self::Inbox,
        }
    }

    pub fn as_role(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Sent => "sent",
            Self::Drafts => "drafts",
            Self::Archive => "archive",
            Self::Junk => "junk",
            Self::Trash => "trash",
            Self::Snoozed => "snoozed",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ThreadRow {
    pub thrid: String,
    pub account_id: i64,
    pub account_email: String,
    pub subject: String,
    pub snippet: String,
    pub from: Option<Addr>,
    pub last_date: i64,
    pub msg_count: i64,
    pub unread_count: i64,
    pub starred: bool,
    pub importance: Option<String>,
    pub muted: bool,
    pub snoozed_until: Option<i64>,
    pub returned_from_snooze: bool,
}

fn map_thread_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadRow> {
    let from_json: Option<String> = r.get(5)?;
    Ok(ThreadRow {
        thrid: r.get(0)?,
        account_id: r.get(1)?,
        account_email: r.get(2)?,
        subject: r.get(3)?,
        snippet: r.get(4)?,
        from: from_json
            .and_then(|j| serde_json::from_str::<Vec<Addr>>(&j).ok())
            .and_then(|mut v| {
                if v.is_empty() {
                    None
                } else {
                    Some(v.remove(0))
                }
            }),
        last_date: r.get(6)?,
        msg_count: r.get(7)?,
        unread_count: r.get(8)?,
        starred: r.get::<_, i64>(9)? != 0,
        importance: r.get(10)?,
        muted: r.get::<_, i64>(11)? != 0,
        snoozed_until: r.get(12)?,
        returned_from_snooze: r.get::<_, i64>(13)? != 0,
    })
}

const ARCHIVE_PREDICATE_M: &str = "(
  f.role = 'archive'
  OR (
    f.role = 'all'
    AND NOT EXISTS (
      SELECT 1 FROM folders af WHERE af.account_id = m.account_id AND af.role = 'archive'
    )
    AND (
      m.message_id IS NULL
      OR NOT EXISTS (
        SELECT 1 FROM messages mx
        JOIN folders fx ON fx.id = mx.folder_id
        WHERE mx.account_id = m.account_id
          AND mx.message_id = m.message_id
          AND fx.role IN ('inbox', 'trash', 'junk', 'drafts', 'sent')
      )
    )
    AND (
      m.thrid IS NULL
      OR NOT EXISTS (
        SELECT 1 FROM messages mx
        JOIN folders fx ON fx.id = mx.folder_id
        WHERE mx.account_id = m.account_id
          AND mx.thrid = m.thrid
          AND fx.role IN ('inbox', 'trash', 'junk', 'drafts')
      )
    )
  )
)";

/// Thread list for Inbox (kept for existing callers; delegates to
/// [`thread_list_in_folder`]).
pub fn thread_list(
    conn: &Connection,
    scope: Scope,
    filter: ImportanceFilter,
    limit: i64,
    offset: i64,
) -> Result<Vec<ThreadRow>, StoreError> {
    thread_list_in_folder(conn, scope, FolderFilter::Inbox, filter, limit, offset)
}

/// Thread list for one Smart View / mailbox folder (`inbox`, `sent`, `drafts`,
/// `archive`, `junk`, `trash`), unified or scoped to one account. Handles Gmail
/// `\All` archive derivation and excludes duplicate `All Mail` / hidden copies.
pub fn thread_list_in_folder(
    conn: &Connection,
    scope: Scope,
    folder: FolderFilter,
    filter: ImportanceFilter,
    limit: i64,
    offset: i64,
) -> Result<Vec<ThreadRow>, StoreError> {
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
    // ?1 is always `now_ms` so snooze predicates can bind cleanly in every branch.
    args.push(Box::new(dao::now_ms()));

    let count_role_clause = if matches!(folder, FolderFilter::Junk | FolderFilter::Trash) {
        format!("COALESCE(xf.role, '') = '{}'", folder.as_role())
    } else {
        "COALESCE(xf.role, '') NOT IN ('junk', 'trash')".to_string()
    };

    let folder_predicate_m = match folder {
        FolderFilter::Archive => ARCHIVE_PREDICATE_M.to_string(),
        FolderFilter::Snoozed => "COALESCE(f.role, '') NOT IN ('junk', 'trash')
           AND EXISTS (
             SELECT 1 FROM thread_state ts_sn
             WHERE ts_sn.account_id = m.account_id
               AND ts_sn.thrid = m.thrid
               AND ts_sn.snoozed_until > ?1
           )"
        .to_string(),
        other => {
            args.push(Box::new(other.as_role().to_string()));
            format!("f.role = ?{}", args.len())
        }
    };

    let account_clause = if let Scope::Account(id) = scope {
        args.push(Box::new(id));
        format!(" AND m.account_id = ?{}", args.len())
    } else {
        String::new()
    };

    let important_clause =
        if matches!(filter, ImportanceFilter::Important) && folder == FolderFilter::Inbox {
            " AND r.importance = 'important'"
        } else {
            ""
        };

    let muted_clause = if folder == FolderFilter::Inbox {
        // Muted and actively snoozed threads stay out of the inbox (E-2 / FR-37).
        " AND NOT EXISTS (
            SELECT 1 FROM thread_state ts
            WHERE ts.account_id = r.account_id
              AND ts.thrid = r.thrid
              AND ts.muted = 1
              AND NOT (r.unread = 1 AND r.sort_date > ts.updated_at)
          )
          AND NOT EXISTS (
            SELECT 1 FROM thread_state ts_sn
            WHERE ts_sn.account_id = r.account_id
              AND ts_sn.thrid = r.thrid
              AND ts_sn.snoozed_until > ?1
          )"
    } else {
        ""
    };

    args.push(Box::new(limit));
    let limit_idx = args.len();
    args.push(Box::new(offset));
    let offset_idx = args.len();

    let sql = format!(
        "WITH ranked AS (
           SELECT m.thrid, m.account_id, a.email AS account_email,
                  COALESCE(m.subject, '') AS subject,
                  COALESCE(m.snippet, '') AS snippet,
                  m.from_json,
                  COALESCE(m.date_recv, m.date_sent, 0) AS sort_date,
                  m.importance,
                  m.unread,
                  ROW_NUMBER() OVER (
                    PARTITION BY m.thrid
                    ORDER BY COALESCE(m.date_recv, m.date_sent, 0) DESC, m.id DESC
                  ) AS rn
           FROM messages m
           JOIN folders f ON f.id = m.folder_id
           JOIN accounts a ON a.id = m.account_id
           WHERE m.thrid IS NOT NULL
             AND {folder_predicate_m}{account_clause}
         ),
         top_threads AS (
           SELECT r.thrid, r.account_id, r.account_email, r.subject, r.snippet,
                  r.from_json, r.sort_date, r.importance,
                  EXISTS(
                    SELECT 1 FROM thread_state ts
                    WHERE ts.account_id = r.account_id AND ts.thrid = r.thrid AND ts.muted = 1
                  ) AS muted,
                  (SELECT ts_s.snoozed_until FROM thread_state ts_s
                   WHERE ts_s.account_id = r.account_id AND ts_s.thrid = r.thrid AND ts_s.snoozed_until > ?1
                   LIMIT 1) AS snoozed_until,
                  EXISTS(
                    SELECT 1 FROM thread_state ts_r
                    WHERE ts_r.account_id = r.account_id AND ts_r.thrid = r.thrid AND ts_r.resurfaced_at IS NOT NULL
                  ) AS returned_from_snooze
           FROM ranked r
           WHERE r.rn = 1{important_clause}{muted_clause}
           ORDER BY r.sort_date DESC
           LIMIT ?{limit_idx} OFFSET ?{offset_idx}
         ),
         dedup_msgs AS (
           SELECT x.thrid,
                  COALESCE(NULLIF(x.x_gm_msgid, ''), NULLIF(x.message_id, ''), CAST(x.id AS TEXT)) AS msg_key,
                  MIN(x.id) AS min_id,
                  MAX(x.starred) AS is_starred
           FROM messages x
           JOIN folders xf ON xf.id = x.folder_id
           WHERE x.thrid IN (SELECT thrid FROM top_threads)
             AND {count_role_clause}
           GROUP BY x.thrid, msg_key
         ),
         agg AS (
           SELECT d.thrid,
                  COUNT(*) AS msg_count,
                  COALESCE(SUM(mx.unread), 0) AS unread_count,
                  COALESCE(MAX(d.is_starred), 0) AS starred
           FROM dedup_msgs d
           JOIN messages mx ON mx.id = d.min_id
           GROUP BY d.thrid
         )
         SELECT t.thrid, t.account_id, t.account_email, t.subject, t.snippet,
                t.from_json, t.sort_date,
                COALESCE(agg.msg_count, 0),
                COALESCE(agg.unread_count, 0),
                COALESCE(agg.starred, 0),
                t.importance,
                t.muted,
                t.snoozed_until,
                t.returned_from_snooze
         FROM top_threads t
         LEFT JOIN agg ON agg.thrid = t.thrid
         ORDER BY t.sort_date DESC"
    );

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(
            rusqlite::params_from_iter(args.iter().map(|b| b.as_ref())),
            map_thread_row,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageRow {
    pub id: i64,
    pub account_id: i64,
    pub folder_id: i64,
    pub uid: u32,
    pub subject: Option<String>,
    pub from: Vec<Addr>,
    pub to: Vec<Addr>,
    pub date: i64,
    pub unread: bool,
    pub starred: bool,
    pub snippet: String,
    pub has_body: bool,
    pub importance: Option<String>,
    pub message_id: Option<String>,
    pub cc: Vec<Addr>,
}

fn map_message_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MessageRow> {
    let from: Option<String> = r.get(5)?;
    let to: Option<String> = r.get(6)?;
    let cc: Option<String> = r.get(14)?;
    Ok(MessageRow {
        id: r.get(0)?,
        account_id: r.get(1)?,
        folder_id: r.get(2)?,
        uid: r.get::<_, i64>(3)? as u32,
        subject: r.get(4)?,
        from: from
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default(),
        to: to
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default(),
        date: r.get(7)?,
        unread: r.get::<_, i64>(8)? != 0,
        starred: r.get::<_, i64>(9)? != 0,
        snippet: r.get(10)?,
        has_body: r.get::<_, i64>(11)? != 0,
        importance: r.get(12)?,
        message_id: r.get(13)?,
        cc: cc
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default(),
    })
}

/// All messages of a thread, oldest first (FR-16 reading order).
/// `__msg-<id>` (the frontend's fallback for pre-threading search rows with
/// a null thrid) resolves to that single message.
pub fn thread_messages(conn: &Connection, thrid: &str) -> Result<Vec<MessageRow>, StoreError> {
    let mut stmt = if let Some(id) = thrid.strip_prefix("__msg-") {
        if let Ok(id) = id.parse::<i64>() {
            let mut stmt = conn.prepare_cached(
                "SELECT id, account_id, folder_id, uid, subject, from_json, to_json,
                        COALESCE(date_sent, date_recv, 0), unread, starred,
                        COALESCE(snippet, ''), body_text IS NOT NULL OR body_html IS NOT NULL,
                        importance, message_id, cc_json
                 FROM messages WHERE id = ?1",
            )?;
            let row = stmt.query_row(params![id], map_message_row).optional()?;
            return Ok(row.into_iter().collect());
        }
        conn.prepare_cached(
            "SELECT id, account_id, folder_id, uid, subject, from_json, to_json,
                    COALESCE(date_sent, date_recv, 0), unread, starred,
                    COALESCE(snippet, ''), body_text IS NOT NULL OR body_html IS NOT NULL,
                    importance, message_id, cc_json
             FROM messages WHERE thrid = ?1 ORDER BY COALESCE(date_sent, date_recv, 0)",
        )?
    } else {
        conn.prepare_cached(
            "SELECT id, account_id, folder_id, uid, subject, from_json, to_json,
                    COALESCE(date_sent, date_recv, 0), unread, starred,
                    COALESCE(snippet, ''), body_text IS NOT NULL OR body_html IS NOT NULL,
                    importance, message_id, cc_json
             FROM messages WHERE thrid = ?1 ORDER BY COALESCE(date_sent, date_recv, 0)",
        )?
    };
    let rows = stmt
        .query_map(params![thrid], map_message_row)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn role_priority(role: Option<&str>) -> u8 {
    match role {
        Some("inbox") => 0,
        Some("sent") => 1,
        Some("archive") => 2,
        Some("drafts") => 3,
        Some("all") => 4,
        Some("trash") => 5,
        Some("junk") => 6,
        _ => 7,
    }
}

/// Reader-facing thread fetch scoped by active folder view: excludes Trash/Junk
/// outside their own views and deduplicates Gmail `[Gmail]/All Mail` mirrors by
/// `(account_id, message_id)` so multi-label messages never render twice.
pub fn thread_messages_for_view(
    conn: &Connection,
    thrid: &str,
    folder: Option<FolderFilter>,
) -> Result<Vec<MessageRow>, StoreError> {
    if let Some(id_str) = thrid.strip_prefix("__msg-") {
        if let Ok(id) = id_str.parse::<i64>() {
            let mut stmt = conn.prepare_cached(
                "SELECT id, account_id, folder_id, uid, subject, from_json, to_json,
                        COALESCE(date_sent, date_recv, 0), unread, starred,
                        COALESCE(snippet, ''), body_text IS NOT NULL OR body_html IS NOT NULL,
                        importance, message_id, cc_json
                 FROM messages WHERE id = ?1",
            )?;
            let row = stmt.query_row(params![id], map_message_row).optional()?;
            return Ok(row.into_iter().collect());
        }
    }

    let hidden_only = matches!(folder, Some(FolderFilter::Junk | FolderFilter::Trash));
    let mut stmt = conn.prepare_cached(
        "SELECT m.id, m.account_id, m.folder_id, m.uid, m.subject, m.from_json, m.to_json,
                COALESCE(m.date_sent, m.date_recv, 0), m.unread, m.starred,
                COALESCE(m.snippet, ''), m.body_text IS NOT NULL OR m.body_html IS NOT NULL,
                m.importance, m.message_id, m.cc_json, m.x_gm_msgid, f.role
         FROM messages m
         JOIN folders f ON f.id = m.folder_id
         WHERE m.thrid = ?1
         ORDER BY COALESCE(m.date_sent, m.date_recv, 0) ASC, m.id ASC",
    )?;
    let raw = stmt
        .query_map(params![thrid], |r| {
            let msg = map_message_row(r)?;
            let msg_id = msg.message_id.clone();
            let gm_msgid: Option<String> = r.get(15)?;
            let role: Option<String> = r.get(16)?;
            Ok((msg, msg_id, gm_msgid, role))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut chosen: std::collections::HashMap<(i64, String), (u8, usize, MessageRow)> =
        std::collections::HashMap::new();
    for (idx, (msg, msg_id, gm_msgid, role)) in raw.into_iter().enumerate() {
        let role_str = role.as_deref();
        if hidden_only {
            if role_str != folder.map(FolderFilter::as_role) {
                continue;
            }
        } else if matches!(role_str, Some("junk") | Some("trash")) {
            continue;
        }
        let dedup_key = gm_msgid
            .filter(|s| !s.trim().is_empty())
            .or_else(|| msg_id.filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| format!("__id-{}", msg.id));
        let key = (msg.account_id, dedup_key);
        let prio = role_priority(role_str);
        match chosen.get(&key) {
            Some((existing_prio, _, _)) if *existing_prio <= prio => {}
            _ => {
                chosen.insert(key, (prio, idx, msg));
            }
        }
    }
    let mut out: Vec<(usize, MessageRow)> = chosen
        .into_values()
        .map(|(_, idx, msg)| (idx, msg))
        .collect();
    out.sort_by_key(|(idx, m)| (m.date, *idx));
    Ok(out.into_iter().map(|(_, m)| m).collect())
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountUnreadDiag {
    pub account_id: i64,
    pub email: String,
    pub local_unread: i64,
    pub server_unseen: Option<i64>,
    pub server_messages: Option<i64>,
}

/// Compares local Inbox unread counts vs the latest `STATUS (UNSEEN)` reported
/// by each enabled account's server (B-7 Diagnostics).
pub fn diagnostics_unread(conn: &Connection) -> Result<Vec<AccountUnreadDiag>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT a.id, a.email,
                COALESCE((SELECT SUM(m.unread) FROM messages m
                          JOIN folders f ON f.id = m.folder_id
                          WHERE f.account_id = a.id AND f.role = 'inbox'), 0),
                (SELECT f.server_unseen FROM folders f
                 WHERE f.account_id = a.id AND f.role = 'inbox' LIMIT 1),
                (SELECT f.server_messages FROM folders f
                 WHERE f.account_id = a.id AND f.role = 'inbox' LIMIT 1)
         FROM accounts a
         WHERE a.enabled = 1
         ORDER BY a.ord, a.id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(AccountUnreadDiag {
                account_id: r.get(0)?,
                email: r.get(1)?,
                local_unread: r.get(2)?,
                server_unseen: r.get(3)?,
                server_messages: r.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[derive(Debug, Clone, Serialize)]
pub struct BodyRow {
    pub text: Option<String>,
    pub html: Option<String>,
    pub snippet: String,
}

/// Cached body for one message (sanitization happens in the command layer,
/// spec §3: raw in the DB, sanitized at render).
pub fn message_body(conn: &Connection, message_id: i64) -> Result<Option<BodyRow>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT body_text, body_html, COALESCE(snippet, '') FROM messages WHERE id = ?1",
            params![message_id],
            |r| {
                Ok(BodyRow {
                    text: r.get(0)?,
                    html: r.get(1)?,
                    snippet: r.get(2)?,
                })
            },
        )
        .optional()?)
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchRow {
    pub message_id: i64,
    pub thrid: Option<String>,
    pub account_id: i64,
    pub subject: String,
    pub snippet: String,
    pub from: Option<Addr>,
    pub date: i64,
    pub unread: bool,
    /// False for server-search-expanded rows (headers only, FR-9 AC: the
    /// merged list marks uncached results).
    pub has_body: bool,
    /// Folder role of the winning copy (`inbox`, `sent`, `drafts`, `archive`,
    /// `junk`, `trash`, or `all`).
    pub folder_role: Option<String>,
}

/// Quotes each user token as an FTS5 prefix phrase so arbitrary input can
/// never be parsed as FTS query syntax (quotes doubled per FTS5 escaping).
pub fn fts_query(input: &str) -> String {
    input
        .split_whitespace()
        .take(8)
        .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Default)]
pub struct SearchFilters<'a> {
    pub query: &'a str,
    pub from: Option<&'a str>,
    pub unread_only: bool,
    pub important_only: bool,
    pub account_id: Option<i64>,
    /// Normalized folder scope: `"all"` (or `None`), `"email"` (inbox/sent/
    /// archive excl. junk/trash/drafts), or concrete role (`"inbox"`, `"sent"`,
    /// `"drafts"`, `"archive"`, `"junk"`, `"trash"`).
    pub folder_role: Option<&'a str>,
}

fn normalized_search_folder(raw: Option<&str>) -> Option<&'static str> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("inbox") => Some("inbox"),
        Some("sent") => Some("sent"),
        Some("drafts") => Some("drafts"),
        Some("archive") => Some("archive"),
        Some("junk") | Some("spam") => Some("junk"),
        Some("trash") => Some("trash"),
        Some("email") => Some("email"),
        Some("all") | None => None,
        _ => None,
    }
}

/// Local FTS5 + metadata filter search over cached mail (supports unified top
/// search tokens `#in:*`, `#from:`, `#unread`, `#important`, `#in:account`).
pub fn search_filtered(
    conn: &Connection,
    filters: &SearchFilters<'_>,
    limit: i64,
) -> Result<Vec<SearchRow>, StoreError> {
    let fts = fts_query(filters.query);
    let folder_scope = normalized_search_folder(filters.folder_role);
    let has_specific_folder = matches!(
        folder_scope,
        Some("inbox" | "sent" | "drafts" | "archive" | "junk" | "trash")
    );
    let has_meta_filter = filters.from.map(|s| !s.trim().is_empty()).unwrap_or(false)
        || filters.unread_only
        || filters.important_only
        || filters.account_id.is_some()
        || has_specific_folder;

    if fts.is_empty() && !has_meta_filter {
        return Ok(Vec::new());
    }

    let mut sql = String::from(
        "SELECT m.id, m.thrid, m.account_id, COALESCE(m.subject, ''),
                COALESCE(m.snippet, ''), m.from_json,
                COALESCE(m.date_recv, m.date_sent, 0), m.unread,
                m.body_text IS NOT NULL OR m.body_html IS NOT NULL,
                fo.role, m.message_id
         FROM ",
    );
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
    if fts.is_empty() {
        sql.push_str("messages m JOIN folders fo ON fo.id = m.folder_id WHERE 1=1");
    } else {
        sql.push_str(
            "messages_fts f JOIN messages m ON m.id = f.rowid JOIN folders fo ON fo.id = m.folder_id WHERE messages_fts MATCH ?",
        );
        args.push(Box::new(fts.clone()));
    }
    match folder_scope {
        Some("email") => {
            sql.push_str(" AND COALESCE(fo.role, 'inbox') NOT IN ('junk', 'trash', 'drafts')");
        }
        Some("archive") => {
            sql.push_str(
                " AND (
                    fo.role = 'archive'
                    OR (
                      fo.role = 'all'
                      AND NOT EXISTS (SELECT 1 FROM folders af WHERE af.account_id = m.account_id AND af.role = 'archive')
                      AND NOT EXISTS (
                        SELECT 1 FROM messages mx JOIN folders fx ON fx.id = mx.folder_id
                        WHERE mx.account_id = m.account_id AND fx.role IN ('inbox','trash','junk','drafts')
                          AND ((m.message_id IS NOT NULL AND mx.message_id = m.message_id) OR (m.thrid IS NOT NULL AND mx.thrid = m.thrid))
                      )
                      AND NOT EXISTS (
                        SELECT 1 FROM messages ms JOIN folders fs ON fs.id = ms.folder_id
                        WHERE ms.account_id = m.account_id AND fs.role = 'sent'
                          AND m.message_id IS NOT NULL AND ms.message_id = m.message_id
                      )
                    )
                  )",
            );
        }
        Some(role) => {
            sql.push_str(" AND fo.role = ?");
            args.push(Box::new(role.to_string()));
        }
        None => {}
    }
    if let Some(from) = filters.from.map(str::trim).filter(|s| !s.is_empty()) {
        sql.push_str(" AND INSTR(LOWER(COALESCE(m.from_json, '')), LOWER(?)) > 0");
        args.push(Box::new(from.to_string()));
    }
    if filters.unread_only {
        sql.push_str(" AND m.unread = 1");
    }
    if filters.important_only {
        sql.push_str(" AND m.importance = 'important'");
    }
    if let Some(acc_id) = filters.account_id {
        sql.push_str(" AND m.account_id = ?");
        args.push(Box::new(acc_id));
    }
    if fts.is_empty() {
        sql.push_str(" ORDER BY COALESCE(m.date_recv, m.date_sent, 0) DESC LIMIT ?");
    } else {
        sql.push_str(" ORDER BY rank LIMIT ?");
    }
    let fetch_limit = limit.saturating_mul(3).max(limit);
    args.push(Box::new(fetch_limit));

    let mut stmt = conn.prepare(&sql)?;
    let raw = stmt
        .query_map(
            rusqlite::params_from_iter(args.iter().map(|b| b.as_ref())),
            |r| {
                let from_json: Option<String> = r.get(5)?;
                let folder_role: Option<String> = r.get(9)?;
                let rfc_msg_id: Option<String> = r.get(10)?;
                Ok((
                    SearchRow {
                        message_id: r.get(0)?,
                        thrid: r.get(1)?,
                        account_id: r.get(2)?,
                        subject: r.get(3)?,
                        snippet: r.get(4)?,
                        from: from_json
                            .and_then(|j| serde_json::from_str::<Vec<Addr>>(&j).ok())
                            .and_then(|mut v| {
                                if v.is_empty() {
                                    None
                                } else {
                                    Some(v.remove(0))
                                }
                            }),
                        date: r.get(6)?,
                        unread: r.get::<_, i64>(7)? != 0,
                        has_body: r.get::<_, i64>(8)? != 0,
                        folder_role,
                    },
                    rfc_msg_id,
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;

    // Deduplicate cross-folder copies (Gmail [Gmail]/All Mail vs Inbox/Sent)
    // while keeping query sort order intact.
    let mut best_by_key: std::collections::HashMap<(i64, String), (u8, usize, SearchRow)> =
        std::collections::HashMap::new();
    for (idx, (row, rfc_msg_id)) in raw.into_iter().enumerate() {
        let dedup_key = (
            row.account_id,
            rfc_msg_id
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("__row-{}", row.message_id)),
        );
        let prio = role_priority(row.folder_role.as_deref());
        match best_by_key.get(&dedup_key) {
            Some((existing_prio, _, _)) if *existing_prio <= prio => {}
            Some((_, first_idx, _)) => {
                best_by_key.insert(dedup_key, (prio, *first_idx, row));
            }
            None => {
                best_by_key.insert(dedup_key, (prio, idx, row));
            }
        }
    }
    let mut ordered: Vec<(usize, SearchRow)> = best_by_key
        .into_values()
        .map(|(_, idx, row)| (idx, row))
        .collect();
    ordered.sort_by_key(|(idx, _)| *idx);
    Ok(ordered
        .into_iter()
        .take(limit.max(0) as usize)
        .map(|(_, r)| r)
        .collect())
}

/// Local FTS5 search over the cached mail (FR-9 v1 local-only path).
pub fn search(conn: &Connection, query: &str, limit: i64) -> Result<Vec<SearchRow>, StoreError> {
    search_filtered(
        conn,
        &SearchFilters {
            query,
            ..Default::default()
        },
        limit,
    )
}

// ------------------------------------------------------------ local mutations

pub fn set_message_read(
    conn: &Connection,
    message_id: i64,
    unread: bool,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE messages SET unread = ?2, updated_at = ?3 WHERE id = ?1",
        params![message_id, unread as i64, dao::now_ms()],
    )?;
    Ok(())
}

pub fn set_message_starred(
    conn: &Connection,
    message_id: i64,
    starred: bool,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE messages SET starred = ?2, updated_at = ?3 WHERE id = ?1",
        params![message_id, starred as i64, dao::now_ms()],
    )?;
    Ok(())
}

/// Locally applies a flag change coming back from the server (the action
/// layer updates the server first; this keeps the cache in step).
pub fn apply_server_flags(
    conn: &Connection,
    folder_id: i64,
    uid: u32,
    read: Option<bool>,
    starred: Option<bool>,
) -> Result<(), StoreError> {
    match (read, starred) {
        (None, None) => {}
        (Some(r), None) => {
            conn.execute(
                "UPDATE messages SET unread = ?3, updated_at = ?4
                 WHERE folder_id = ?1 AND uid = ?2",
                params![folder_id, uid, !r as i64, dao::now_ms()],
            )?;
        }
        (None, Some(s)) => {
            conn.execute(
                "UPDATE messages SET starred = ?3, updated_at = ?4
                 WHERE folder_id = ?1 AND uid = ?2",
                params![folder_id, uid, s as i64, dao::now_ms()],
            )?;
        }
        (Some(r), Some(s)) => {
            conn.execute(
                "UPDATE messages SET unread = ?3, starred = ?4, updated_at = ?5
                 WHERE folder_id = ?1 AND uid = ?2",
                params![folder_id, uid, !r as i64, s as i64, dao::now_ms()],
            )?;
        }
    }
    Ok(())
}

/// Removes rows after a successful server-side UID MOVE (archive): the
/// message lives on in the server's archive folder, which v1 does not sync.
pub fn delete_message_rows(conn: &Connection, ids: &[i64]) -> Result<usize, StoreError> {
    let mut total = 0;
    for chunk in ids.chunks(500) {
        let marks = chunk.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!("DELETE FROM messages WHERE id IN ({marks})");
        total += conn.execute(&sql, rusqlite::params_from_iter(chunk.iter()))?;
    }
    Ok(total)
}

/// What the action layer needs to address one message on the server.
#[derive(Debug, Clone)]
pub struct MessageAddress {
    pub account_id: i64,
    pub folder_id: i64,
    pub folder_name: String,
    pub uid: u32,
    pub sender_email: Option<String>,
}

pub fn message_address(
    conn: &Connection,
    message_id: i64,
) -> Result<Option<MessageAddress>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT m.account_id, m.folder_id, f.name, m.uid, m.from_json
             FROM messages m JOIN folders f ON f.id = m.folder_id
             WHERE m.id = ?1",
            params![message_id],
            |r| {
                let from_json: Option<String> = r.get(4)?;
                let sender = from_json
                    .and_then(|j| serde_json::from_str::<Vec<Addr>>(&j).ok())
                    .and_then(|v| v.into_iter().next())
                    .map(|a| a.email);
                Ok(MessageAddress {
                    account_id: r.get(0)?,
                    folder_id: r.get(1)?,
                    folder_name: r.get(2)?,
                    uid: r.get::<_, i64>(3)? as u32,
                    sender_email: sender,
                })
            },
        )
        .optional()?)
}

/// Total unread across all accounts' inboxes (tray/panel badge input, FR-31).
pub fn total_unread(conn: &Connection) -> Result<i64, StoreError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM messages m
         JOIN folders f ON f.id = m.folder_id AND f.role = 'inbox'
         WHERE m.unread = 1",
        [],
        |r| r.get(0),
    )?)
}

/// MCP visibility gate (FR-27): Spam (`junk`) and Trash never appear in any
/// tool output — the GUI list views are already inbox-join gated, but the
/// search/thread helpers are cross-folder, so the MCP layer filters through
/// this check per message.
pub fn message_in_hidden_folder(conn: &Connection, message_id: i64) -> Result<bool, StoreError> {
    Ok(conn
        .query_row(
            "SELECT COUNT(*) FROM messages m
             JOIN folders f ON f.id = m.folder_id
             WHERE m.id = ?1 AND f.role IN ('junk','trash')",
            params![message_id],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n > 0)?)
}

// ------------------------------------------------------------------ opened latch

/// Latches the first reader open of one message and credits the sender's
/// engagement counter (FR-14 ranking input). Returns `true` when this call
/// performed the first open — later opens are no-ops.
pub fn mark_opened(conn: &Connection, message_id: i64) -> Result<bool, StoreError> {
    let now = dao::now_ms();
    let changed = conn.execute(
        "UPDATE messages SET opened_at = ?2, updated_at = ?2
         WHERE id = ?1 AND opened_at IS NULL",
        params![message_id, now],
    )?;
    if changed == 0 {
        return Ok(false);
    }
    conn.execute(
        "INSERT INTO sender_stats(account_id, sender_email, opened, created_at, updated_at)
         SELECT account_id, sender, 1, ?2, ?2 FROM (
           SELECT (SELECT account_id FROM messages WHERE id = ?1) AS account_id,
                  lower(json_extract((SELECT from_json FROM messages WHERE id = ?1),
                                     '$[0].email')) AS sender
         ) WHERE sender IS NOT NULL
         ON CONFLICT(account_id, sender_email) DO UPDATE SET
           opened = opened + 1, updated_at = excluded.updated_at",
        params![message_id, now],
    )?;
    Ok(true)
}

// --------------------------------------------------------------------- follow-ups

/// One "Waiting for Reply" row (FR-13): the thread's latest message is the
/// user's own (sent folder) and its age exceeds the follow-up threshold.
#[derive(Debug, Clone, Serialize)]
pub struct FollowupRow {
    pub thrid: String,
    pub account_id: i64,
    pub account_email: String,
    pub subject: String,
    pub snippet: String,
    /// Recipient of my sent message (who owes the reply).
    pub to: Option<Addr>,
    pub sent_date: i64,
    pub days_waiting: i64,
}

/// Threads awaiting a reply: the newest message of the thread lives in a
/// sent-role folder and is at least `days` old. `now` is injected so tests
/// wind the clock (V-4.2). Oldest-waiting first.
pub fn waiting_for_reply(
    conn: &Connection,
    scope: Scope,
    now: i64,
    days: i64,
    limit: i64,
) -> Result<Vec<FollowupRow>, StoreError> {
    let cutoff = now - days * 86_400_000;
    let mut sql = String::from(
        "SELECT m.thrid, m.account_id, a.email,
                COALESCE(m.subject, ''), COALESCE(m.snippet, ''), m.to_json,
                COALESCE(m.date_sent, m.date_recv, 0) AS sent_date
         FROM messages m
         JOIN folders f ON f.id = m.folder_id AND f.role = 'sent'
         JOIN accounts a ON a.id = m.account_id
         WHERE m.thrid IS NOT NULL
           AND COALESCE(m.date_sent, m.date_recv, 0) = (
             SELECT MAX(COALESCE(x.date_sent, x.date_recv, 0))
             FROM messages x WHERE x.thrid = m.thrid)
           AND sent_date <= ?1
           AND sent_date > 0",
    );
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(cutoff)];
    if let Scope::Account(id) = scope {
        sql.push_str(" AND m.account_id = ?");
        args.push(Box::new(id));
    }
    sql.push_str(" ORDER BY sent_date ASC LIMIT ?");
    args.push(Box::new(limit));

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(
            rusqlite::params_from_iter(args.iter().map(|b| b.as_ref())),
            |r| {
                let to_json: Option<String> = r.get(5)?;
                let sent_date: i64 = r.get(6)?;
                Ok(FollowupRow {
                    thrid: r.get(0)?,
                    account_id: r.get(1)?,
                    account_email: r.get(2)?,
                    subject: r.get(3)?,
                    snippet: r.get(4)?,
                    to: to_json
                        .and_then(|j| serde_json::from_str::<Vec<Addr>>(&j).ok())
                        .and_then(|mut v| {
                            if v.is_empty() {
                                None
                            } else {
                                Some(v.remove(0))
                            }
                        }),
                    sent_date,
                    days_waiting: (now - sent_date).max(0) / 86_400_000,
                })
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    // Same-millisecond ties can yield duplicate rows for one thread.
    let mut seen = std::collections::HashSet::new();
    Ok(rows
        .into_iter()
        .filter(|r| seen.insert(r.thrid.clone()))
        .collect())
}

// ------------------------------------------------------------- subscription cleanup

/// One sender row of the cleanup view (FR-14): messages carrying
/// List-Unsubscribe, ranked never-opened first.
#[derive(Debug, Clone, Serialize)]
pub struct SubscriptionRow {
    pub sender_email: String,
    pub sender_name: Option<String>,
    pub account_id: i64,
    pub received: i64,
    pub opened: i64,
    pub last_date: i64,
    /// Unsubscribe headers of the sender's newest message.
    pub list_unsubscribe: Option<String>,
    pub list_unsub_post: Option<String>,
}

/// Senders with unsubscribe-capable mail in the inbox folders, ranked:
/// lowest open rate first (never-opened first), then most mail first.
pub fn subscription_senders(conn: &Connection) -> Result<Vec<SubscriptionRow>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT sender, COUNT(*),
                SUM(CASE WHEN opened_at IS NOT NULL THEN 1 ELSE 0 END),
                MAX(COALESCE(date_recv, date_sent, 0)),
                (SELECT m2.list_unsubscribe FROM messages m2
                 WHERE m2.account_id = m.account_id
                   AND instr(lower(m2.from_json), sender) > 0
                   AND m2.list_unsubscribe IS NOT NULL
                 ORDER BY COALESCE(m2.date_recv, m2.date_sent, 0) DESC LIMIT 1),
                (SELECT m2.list_unsub_post FROM messages m2
                 WHERE m2.account_id = m.account_id
                   AND instr(lower(m2.from_json), sender) > 0
                   AND m2.list_unsub_post IS NOT NULL
                 ORDER BY COALESCE(m2.date_recv, m2.date_sent, 0) DESC LIMIT 1),
                m.account_id, (SELECT m3.from_json FROM messages m3
                 WHERE m3.account_id = m.account_id
                   AND instr(lower(m3.from_json), sender) > 0
                 ORDER BY COALESCE(m3.date_recv, m3.date_sent, 0) DESC LIMIT 1)
         FROM (
           SELECT m.account_id, lower(json_extract(m.from_json, '$[0].email')) AS sender,
                  m.opened_at, m.date_recv, m.date_sent
           FROM messages m
           JOIN folders f ON f.id = m.folder_id AND f.role = 'inbox'
           WHERE m.list_unsubscribe IS NOT NULL AND sender IS NOT NULL
         ) m
         GROUP BY m.account_id, sender
         ORDER BY (SUM(CASE WHEN opened_at IS NOT NULL THEN 1 ELSE 0 END) + 0.0) / COUNT(*) ASC,
                  COUNT(*) DESC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            let from_json: Option<String> = r.get(7)?;
            let name = from_json
                .and_then(|j| serde_json::from_str::<Vec<Addr>>(&j).ok())
                .and_then(|v| v.into_iter().next())
                .and_then(|a| a.name);
            Ok(SubscriptionRow {
                sender_email: r.get(0)?,
                sender_name: name,
                account_id: r.get(6)?,
                received: r.get(1)?,
                opened: r.get::<_, i64>(2)?.max(0),
                last_date: r.get(3)?,
                list_unsubscribe: r.get(4)?,
                list_unsub_post: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// All inbox message ids from one sender — the bulk-archive target set (FR-14).
pub fn sender_message_ids(conn: &Connection, sender_email: &str) -> Result<Vec<i64>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT m.id FROM messages m
         JOIN folders f ON f.id = m.folder_id AND f.role = 'inbox'
         WHERE lower(json_extract(m.from_json, '$[0].email')) = lower(?1)",
    )?;
    let rows = stmt
        .query_map(params![sender_email], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

// -------------------------------------------------------------- image allowlist

/// The per-sender remote-image decision (FR-15/19): `None` = undecided (ask
/// per message), `Some(bool)` = allowlist answer.
pub fn sender_show_images(conn: &Connection, message_id: i64) -> Result<Option<bool>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT ss.show_images FROM sender_stats ss
             JOIN messages m ON m.id = ?1
               AND ss.account_id = m.account_id
               AND ss.sender_email = lower(json_extract(m.from_json, '$[0].email'))",
            params![message_id],
            |r| r.get::<_, Option<i64>>(0).map(|v| v.map(|x| x != 0)),
        )
        .optional()?
        .flatten())
}

/// Persists "Always show images from this sender" (or the reversal).
pub fn set_sender_show_images(
    conn: &Connection,
    account_id: i64,
    sender_email: &str,
    allow: bool,
) -> Result<(), StoreError> {
    let now = dao::now_ms();
    conn.execute(
        "INSERT INTO sender_stats(account_id, sender_email, show_images, created_at, updated_at)
         VALUES (?1, lower(?2), ?3, ?4, ?4)
         ON CONFLICT(account_id, sender_email) DO UPDATE SET
           show_images = excluded.show_images, updated_at = excluded.updated_at",
        params![account_id, sender_email, allow as i64, now],
    )?;
    Ok(())
}

/// Caches the tracker count computed at render time (FR-15 badge source).
pub fn set_tracking_count(
    conn: &Connection,
    message_id: i64,
    tracking_count: usize,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE messages SET tracking_count = ?2, updated_at = ?3 WHERE id = ?1",
        params![message_id, tracking_count as i64, dao::now_ms()],
    )?;
    Ok(())
}

// ------------------------------------------------------------------ mute

/// Mutes or unmutes a thread (E-2): muted threads stay out of the inbox (unless
/// a new unread message arrives) and never emit desktop notifications.
pub fn set_thread_muted(conn: &Connection, thrid: &str, muted: bool) -> Result<(), StoreError> {
    let accounts: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT DISTINCT account_id FROM messages WHERE thrid = ?1")?;
        let rows = stmt
            .query_map(params![thrid], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        rows
    };
    let now = dao::now_ms();
    for acc in accounts {
        conn.execute(
            "INSERT INTO thread_state(account_id, thrid, muted, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(account_id, thrid) DO UPDATE SET
               muted = excluded.muted,
               updated_at = excluded.updated_at",
            params![acc, thrid, muted as i64, now],
        )?;
    }
    Ok(())
}

/// Message row ids belonging to `thrid` that are not already in `exclude_role`.
pub fn thread_message_ids_for_move(
    conn: &Connection,
    thrid: &str,
    exclude_role: Option<&str>,
) -> Result<Vec<i64>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT m.id FROM messages m
         JOIN folders f ON f.id = m.folder_id
         WHERE m.thrid = ?1
           AND (?2 IS NULL OR COALESCE(f.role, '') != ?2)",
    )?;
    let rows = stmt
        .query_map(params![thrid, exclude_role], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

// ------------------------------------------------------- Folder counts & custom folders

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FolderCount {
    pub role: String,
    pub unread: i64,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CustomFolderNode {
    pub id: i64,
    pub account_id: i64,
    pub name: String,
    pub path: Vec<String>,
    pub unread: i64,
    pub total: i64,
    pub is_gmail: bool,
}

fn role_count_for(
    conn: &Connection,
    account_id: Option<i64>,
    role: &str,
) -> Result<FolderCount, StoreError> {
    let (unread, total): (i64, i64) = match role {
        "inbox" => {
            let now = dao::now_ms();
            let unread: i64 = conn.query_row(
                "SELECT COUNT(DISTINCT COALESCE(NULLIF(m.x_gm_msgid, ''), NULLIF(m.message_id, ''), CAST(m.id AS TEXT)))
                 FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE f.role = 'inbox' AND m.unread = 1
                   AND (?1 IS NULL OR m.account_id = ?1)
                   AND NOT EXISTS (SELECT 1 FROM thread_state ts WHERE ts.account_id = m.account_id AND ts.thrid = m.thrid AND ts.muted = 1 AND NOT (m.unread = 1 AND COALESCE(m.date_recv, m.date_sent, 0) > ts.updated_at))
                   AND NOT EXISTS (SELECT 1 FROM thread_state ts_sn WHERE ts_sn.account_id = m.account_id AND ts_sn.thrid = m.thrid AND ts_sn.snoozed_until > ?2)",
                params![account_id, now],
                |r| r.get(0),
            )?;
            let total: i64 = conn.query_row(
                "SELECT COUNT(DISTINCT m.thrid)
                 FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE f.role = 'inbox' AND m.thrid IS NOT NULL
                   AND (?1 IS NULL OR m.account_id = ?1)
                   AND NOT EXISTS (SELECT 1 FROM thread_state ts_sn WHERE ts_sn.account_id = m.account_id AND ts_sn.thrid = m.thrid AND ts_sn.snoozed_until > ?2)",
                params![account_id, now],
                |r| r.get(0),
            )?;
            (unread, total)
        }
        "archive" => {
            let sql_u = format!(
                "SELECT COUNT(DISTINCT COALESCE(NULLIF(m.x_gm_msgid, ''), NULLIF(m.message_id, ''), CAST(m.id AS TEXT)))
                 FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE {ARCHIVE_PREDICATE_M} AND m.unread = 1 AND (?1 IS NULL OR m.account_id = ?1)"
            );
            let sql_t = format!(
                "SELECT COUNT(DISTINCT m.thrid)
                 FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE {ARCHIVE_PREDICATE_M} AND m.thrid IS NOT NULL AND (?1 IS NULL OR m.account_id = ?1)"
            );
            let unread: i64 = conn.query_row(&sql_u, params![account_id], |r| r.get(0))?;
            let total: i64 = conn.query_row(&sql_t, params![account_id], |r| r.get(0))?;
            (unread, total)
        }
        "drafts" => {
            let unread: i64 = conn.query_row(
                "SELECT COUNT(DISTINCT COALESCE(NULLIF(m.x_gm_msgid, ''), NULLIF(m.message_id, ''), CAST(m.id AS TEXT)))
                 FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE f.role = 'drafts' AND m.unread = 1 AND (?1 IS NULL OR m.account_id = ?1)",
                params![account_id],
                |r| r.get(0),
            )?;
            let remote_total: i64 = conn.query_row(
                "SELECT COUNT(DISTINCT m.thrid)
                 FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE f.role = 'drafts' AND m.thrid IS NOT NULL AND (?1 IS NULL OR m.account_id = ?1)",
                params![account_id],
                |r| r.get(0),
            )?;
            let local_drafts: i64 = conn.query_row(
                "SELECT COUNT(*) FROM drafts
                 WHERE status IN ('draft','queued','failed') AND (?1 IS NULL OR account_id = ?1)",
                params![account_id],
                |r| r.get(0),
            )?;
            (unread, remote_total + local_drafts)
        }
        _ => {
            let unread: i64 = conn.query_row(
                "SELECT COUNT(DISTINCT COALESCE(NULLIF(m.x_gm_msgid, ''), NULLIF(m.message_id, ''), CAST(m.id AS TEXT)))
                 FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE f.role = ?1 AND m.unread = 1 AND (?2 IS NULL OR m.account_id = ?2)",
                params![role, account_id],
                |r| r.get(0),
            )?;
            let total: i64 = conn.query_row(
                "SELECT COUNT(DISTINCT m.thrid)
                 FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE f.role = ?1 AND m.thrid IS NOT NULL AND (?2 IS NULL OR m.account_id = ?2)",
                params![role, account_id],
                |r| r.get(0),
            )?;
            (unread, total)
        }
    };
    Ok(FolderCount {
        role: role.to_string(),
        unread,
        total,
    })
}

/// Counts for the standard six folders plus Waiting for Reply (`None` = unified).
pub fn folder_counts(
    conn: &Connection,
    account_id: Option<i64>,
) -> Result<Vec<FolderCount>, StoreError> {
    let now = dao::now_ms();
    let mut out = Vec::with_capacity(7);
    for role in ["inbox", "drafts", "sent", "archive", "junk", "trash"] {
        out.push(role_count_for(conn, account_id, role)?);
    }
    let scope = match account_id {
        Some(id) => Scope::Account(id),
        None => Scope::Unified,
    };
    let followups_total = waiting_for_reply(conn, scope, now, 3, 200)?.len() as i64;
    out.push(FolderCount {
        role: "followups".into(),
        unread: 0,
        total: followups_total,
    });
    let snoozed_total: i64 = conn.query_row(
        "SELECT COUNT(*) FROM thread_state
         WHERE snoozed_until > ?1 AND (?2 IS NULL OR account_id = ?2)",
        params![now, account_id],
        |r| r.get(0),
    )?;
    out.push(FolderCount {
        role: "snoozed".into(),
        unread: 0,
        total: snoozed_total,
    });
    Ok(out)
}

/// Non-special, selectable custom folders/labels for `account_id`.
/// Excludes special-use roles and Gmail `[Gmail]/…` system folders.
pub fn custom_folders(
    conn: &Connection,
    account_id: i64,
) -> Result<Vec<CustomFolderNode>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT f.id, f.account_id, f.name, a.provider,
                (SELECT COUNT(*) FROM messages m WHERE m.folder_id = f.id AND m.unread = 1) AS unread,
                (SELECT COUNT(DISTINCT COALESCE(m.thrid, CAST(m.id AS TEXT))) FROM messages m WHERE m.folder_id = f.id) AS total
         FROM folders f
         JOIN accounts a ON a.id = f.account_id
         WHERE f.account_id = ?1
           AND f.role IS NULL
           AND LOWER(f.name) != 'inbox'
           AND LOWER(f.name) != '[gmail]'
           AND LOWER(f.name) NOT LIKE '[gmail]/%'
           AND LOWER(f.name) != '[google mail]'
           AND LOWER(f.name) NOT LIKE '[google mail]/%'
         ORDER BY LOWER(f.name) ASC",
    )?;
    let rows = stmt
        .query_map(params![account_id], |r| {
            let name: String = r.get(2)?;
            let provider: String = r.get(3)?;
            let sep = if name.contains('/') { '/' } else { '.' };
            let path = name
                .split(sep)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect::<Vec<_>>();
            let path = if path.is_empty() {
                vec![name.clone()]
            } else {
                path
            };
            Ok(CustomFolderNode {
                id: r.get(0)?,
                account_id: r.get(1)?,
                name,
                path,
                unread: r.get(4)?,
                total: r.get(5)?,
                is_gmail: provider == "gmail",
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Threads belonging to a specific non-special custom folder/label (`folder_id`).
pub fn thread_list_custom_folder(
    conn: &Connection,
    account_id: i64,
    folder_id: i64,
    limit: i64,
    offset: i64,
) -> Result<Vec<ThreadRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT m.thrid, m.account_id, a.email AS account_email,
                COALESCE(m.subject, ''), COALESCE(m.snippet, ''), m.from_json,
                COALESCE(m.date_recv, m.date_sent, 0) AS last_date,
                (SELECT COUNT(DISTINCT COALESCE(NULLIF(x.x_gm_msgid, ''), NULLIF(x.message_id, ''), CAST(x.id AS TEXT)))
                 FROM messages x WHERE x.folder_id = ?2 AND x.thrid = m.thrid) AS msg_count,
                (SELECT COALESCE(SUM(x.unread), 0)
                 FROM messages x WHERE x.folder_id = ?2 AND x.thrid = m.thrid
                   AND x.id IN (
                     SELECT MIN(x2.id) FROM messages x2 WHERE x2.folder_id = ?2 AND x2.thrid = m.thrid
                     GROUP BY COALESCE(NULLIF(x2.x_gm_msgid, ''), NULLIF(x2.message_id, ''), CAST(x2.id AS TEXT))
                   )) AS unread_count,
                (SELECT COALESCE(MAX(x.starred), 0)
                 FROM messages x WHERE x.folder_id = ?2 AND x.thrid = m.thrid) AS starred,
                m.importance,
                EXISTS(
                  SELECT 1 FROM thread_state ts
                  WHERE ts.account_id = m.account_id AND ts.thrid = m.thrid AND ts.muted = 1
                ) AS muted,
                (SELECT ts_s.snoozed_until FROM thread_state ts_s
                 WHERE ts_s.account_id = m.account_id AND ts_s.thrid = m.thrid AND ts_s.snoozed_until > ?5
                 LIMIT 1) AS snoozed_until,
                EXISTS(
                  SELECT 1 FROM thread_state ts_r
                  WHERE ts_r.account_id = m.account_id AND ts_r.thrid = m.thrid AND ts_r.resurfaced_at IS NOT NULL
                ) AS returned_from_snooze
         FROM messages m
         JOIN accounts a ON a.id = m.account_id
         WHERE m.account_id = ?1 AND m.folder_id = ?2 AND m.thrid IS NOT NULL
           AND COALESCE(m.date_recv, m.date_sent, 0) = (
             SELECT MAX(COALESCE(x.date_recv, x.date_sent, 0))
             FROM messages x WHERE x.folder_id = ?2 AND x.thrid = m.thrid
           )
         ORDER BY last_date DESC
         LIMIT ?3 OFFSET ?4",
    )?;
    let rows = stmt
        .query_map(
            params![account_id, folder_id, limit, offset, dao::now_ms()],
            map_thread_row,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    let mut seen = std::collections::HashSet::new();
    Ok(rows
        .into_iter()
        .filter(|r| seen.insert(r.thrid.clone()))
        .collect())
}

// ------------------------------------------------------- AI summary cache

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CachedSummary {
    pub summary: String,
    pub engine: String,
    pub model: Option<String>,
    pub created_at: i64,
}

/// `(account_id, fingerprint)` of a thread's current message set; the
/// fingerprint changes whenever a message is added, removed or re-dated, so a
/// cached summary is only reused for the exact same thread (A-3).
pub fn thread_summary_key(
    conn: &Connection,
    thrid: &str,
) -> Result<Option<(i64, String)>, StoreError> {
    use sha2::{Digest, Sha256};
    let msgs = thread_messages_for_view(conn, thrid, None)?;
    let Some(first) = msgs.first() else {
        return Ok(None);
    };
    let mut h = Sha256::new();
    for m in &msgs {
        h.update(format!("{}:{}|", m.id, m.date));
    }
    let digest: [u8; 32] = h.finalize().into();
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    Ok(Some((first.account_id, hex)))
}

pub fn save_thread_summary(
    conn: &Connection,
    account_id: i64,
    thrid: &str,
    fingerprint: &str,
    summary: &str,
    engine: &str,
    model: Option<&str>,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO thread_summaries(account_id, thrid, fingerprint, summary, engine, model, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(account_id, thrid) DO UPDATE SET fingerprint = excluded.fingerprint,
           summary = excluded.summary, engine = excluded.engine, model = excluded.model,
           created_at = excluded.created_at",
        params![account_id, thrid, fingerprint, summary, engine, model, dao::now_ms()],
    )?;
    Ok(())
}

pub fn cached_thread_summary(
    conn: &Connection,
    thrid: &str,
) -> Result<Option<CachedSummary>, StoreError> {
    let Some((account_id, fingerprint)) = thread_summary_key(conn, thrid)? else {
        return Ok(None);
    };
    Ok(conn
        .query_row(
            "SELECT summary, engine, model, created_at FROM thread_summaries
             WHERE account_id = ?1 AND thrid = ?2 AND fingerprint = ?3",
            params![account_id, thrid, fingerprint],
            |r| {
                Ok(CachedSummary {
                    summary: r.get(0)?,
                    engine: r.get(1)?,
                    model: r.get(2)?,
                    created_at: r.get(3)?,
                })
            },
        )
        .optional()?)
}

#[cfg(test)]
mod summary_cache_tests {
    use super::*;
    use crate::store::migrated_memory_conn;

    #[test]
    fn summary_cache_hit_until_thread_changes() {
        let conn = migrated_memory_conn();
        let acc = dao::add_account(
            &conn,
            &dao::NewAccount {
                provider: "imap",
                email: "me@x.io",
                display_name: None,
                auth_type: "app_password",
                credential_ref: "r",
                imap_host: Some("imap.x.io"),
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
            },
        )
        .unwrap();
        dao::upsert_folder(
            &conn,
            acc,
            "INBOX",
            Some("inbox"),
            &dao::FolderUpsert {
                uidvalidity: 1,
                uidnext: 9,
                highestmodseq: None,
            },
        )
        .unwrap();
        let folder = dao::folder_state_by_name(&conn, acc, "INBOX")
            .unwrap()
            .unwrap()
            .id;
        let mk = |uid: u32, mid: &str| dao::NewMessage {
            uid,
            message_id: Some(mid.into()),
            thrid: Some("t1".into()),
            date_recv: Some(1_000 + uid as i64),
            ..Default::default()
        };
        dao::insert_messages(&conn, acc, folder, &[mk(1, "<a@x>")]).unwrap();
        let (a, fp) = thread_summary_key(&conn, "t1").unwrap().unwrap();
        save_thread_summary(&conn, a, "t1", &fp, "Summary one", "openai", Some("m")).unwrap();
        assert_eq!(
            cached_thread_summary(&conn, "t1").unwrap().unwrap().summary,
            "Summary one"
        );
        dao::insert_messages(&conn, acc, folder, &[mk(2, "<b@x>")]).unwrap();
        assert!(
            cached_thread_summary(&conn, "t1").unwrap().is_none(),
            "new reply invalidates"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{dao::NewMessage, Store};

    fn test_dek_target(name: &str) -> String {
        format!(
            "cracktivity.test.queries.{name}.{}.{}",
            std::process::id(),
            line!()
        )
    }

    fn cleanup(target: &str) {
        crate::platform::keyring::init();
        let _ = crate::platform::keyring::delete_secret(target);
    }

    fn seed(name: &str) -> (tempfile::TempDir, Store, i64, String) {
        let dir = tempfile::tempdir().unwrap();
        let target = test_dek_target(name);
        let store = Store::open(dir.path(), &target).unwrap();
        let account = dao::add_account(
            store.conn(),
            &dao::NewAccount {
                provider: "gmail",
                email: "me@example.com",
                display_name: None,
                auth_type: "app_password",
                credential_ref: "cracktivity.account.test",
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
            },
        )
        .unwrap();
        let folder = dao::upsert_folder(
            store.conn(),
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
        .expect("folder state");
        let mk =
            |uid: u32, thrid: &str, subject: &str, from: &str, unread: bool, importance: &str| {
                NewMessage {
                    uid,
                    thrid: Some(thrid.into()),
                    subject: Some(subject.into()),
                    from: Some(vec![Addr {
                        name: Some("Sender".into()),
                        email: from.into(),
                    }]),
                    to: Some(vec![Addr {
                        name: None,
                        email: "me@example.com".into(),
                    }]),
                    date_recv: Some(1_700_000_000_000 + uid as i64 * 1000),
                    flags: if unread {
                        vec![]
                    } else {
                        vec!["\\Seen".into()]
                    },
                    importance: Some(importance.into()),
                    importance_reasons: vec!["test".into()],
                    ..Default::default()
                }
            };
        dao::insert_messages(
            store.conn(),
            account,
            folder.id,
            &[
                mk(1, "t-a", "Newsletter", "news@corp.com", true, "other"),
                mk(2, "t-a", "Re: Newsletter", "news@corp.com", false, "other"),
                mk(3, "t-b", "Lunch?", "friend@example.org", true, "important"),
                mk(4, "t-c", "Receipt", "shop@example.net", false, "other"),
            ],
        )
        .unwrap();
        // The tempdir+store outlive this fn; the caller cleans the DEK entry.
        (dir, store, account, target)
    }

    #[test]
    fn thread_list_groups_and_counts() {
        let (_dir, store, account, dek) = seed("threads");
        let rows = thread_list(store.conn(), Scope::Unified, ImportanceFilter::All, 50, 0).unwrap();
        assert_eq!(rows.len(), 3, "4 messages in 3 threads: {rows:?}");
        // Newest first: t-c (uid 4) before t-b before t-a.
        assert_eq!(rows[0].thrid, "t-c");
        assert_eq!(rows[2].thrid, "t-a");
        let t_a = &rows[2];
        assert_eq!(t_a.msg_count, 2);
        assert_eq!(t_a.unread_count, 1);
        assert_eq!(t_a.from.as_ref().unwrap().email, "news@corp.com");
        assert_eq!(t_a.account_id, account);

        let scoped = thread_list(
            store.conn(),
            Scope::Account(account),
            ImportanceFilter::All,
            50,
            0,
        )
        .unwrap();
        assert_eq!(scoped.len(), 3);

        let important = thread_list(
            store.conn(),
            Scope::Unified,
            ImportanceFilter::Important,
            50,
            0,
        )
        .unwrap();
        assert_eq!(important.len(), 1);
        assert_eq!(important[0].thrid, "t-b");
        cleanup(&dek);
    }

    #[test]
    fn thread_messages_and_body() {
        let (_dir, store, _account, dek) = seed("bodies");
        let msgs = thread_messages(store.conn(), "t-a").unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].uid, 1, "oldest first");
        assert!(msgs[0].unread);
        assert!(!msgs[1].unread);
        assert!(!msgs[0].has_body);

        dao::set_body(
            store.conn(),
            msgs[0].id,
            Some("hello body"),
            None,
            "hello body",
        )
        .unwrap();
        let body = message_body(store.conn(), msgs[0].id).unwrap().unwrap();
        assert_eq!(body.text.as_deref(), Some("hello body"));
        assert!(thread_messages(store.conn(), "t-a").unwrap()[0].has_body);
        cleanup(&dek);
    }

    #[test]
    fn search_finds_bodies_and_quotes_input() {
        let (_dir, store, _account, dek) = seed("search");
        let msgs = thread_messages(store.conn(), "t-a").unwrap();
        dao::set_body(
            store.conn(),
            msgs[0].id,
            Some("quarterly report inside"),
            None,
            "report",
        )
        .unwrap();

        let hits = search(store.conn(), "report", 20).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message_id, msgs[0].id);
        assert_eq!(hits[0].thrid.as_deref(), Some("t-a"));

        // FTS syntax from user input must be neutralized: bare "NEAR" is an
        // FTS5 operator, quoted phrase is not.
        assert_eq!(fts_query("a\"b NEAR ("), "\"a\"\"b\"* \"NEAR\"* \"(\"*");
        // Empty and whitespace-only queries return no rows, no error.
        assert!(search(store.conn(), "   ", 20).unwrap().is_empty());
        cleanup(&dek);
    }

    #[test]
    fn unread_and_mutations() {
        let (_dir, store, _account, dek) = seed("mutations");
        assert_eq!(total_unread(store.conn()).unwrap(), 2);

        let msgs = thread_messages(store.conn(), "t-b").unwrap();
        set_message_read(store.conn(), msgs[0].id, false).unwrap();
        assert_eq!(total_unread(store.conn()).unwrap(), 1);

        set_message_starred(store.conn(), msgs[0].id, true).unwrap();
        assert!(thread_messages(store.conn(), "t-b").unwrap()[0].starred);

        apply_server_flags(
            store.conn(),
            msgs[0].folder_id,
            msgs[0].uid,
            Some(true),
            None,
        )
        .unwrap();
        assert!(!thread_messages(store.conn(), "t-b").unwrap()[0].unread);

        let addr = message_address(store.conn(), msgs[0].id)
            .unwrap()
            .expect("address");
        assert_eq!(addr.folder_name, "INBOX");
        assert_eq!(addr.sender_email.as_deref(), Some("friend@example.org"));

        assert_eq!(delete_message_rows(store.conn(), &[msgs[0].id]).unwrap(), 1);
        assert!(thread_messages(store.conn(), "t-b").unwrap().is_empty());
        cleanup(&dek);
    }

    #[test]
    fn msg_fallback_resolves_single_row() {
        let (_dir, store, _account, dek) = seed("msgfallback");
        // A pre-threading row: thrid NULL (search rows fall back to __msg-<id>).
        let msgs = thread_messages(store.conn(), "t-b").unwrap();
        assert!(!msgs.is_empty());
        let id = msgs[0].id;
        store
            .conn()
            .execute("UPDATE messages SET thrid = NULL WHERE id = ?1", [id])
            .unwrap();

        let resolved = thread_messages(store.conn(), &format!("__msg-{id}")).unwrap();
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].id, id);
        assert_eq!(resolved[0].subject.as_deref(), Some("Lunch?"));
        assert!(thread_messages(store.conn(), "__msg-notanumber")
            .unwrap()
            .is_empty());
        cleanup(&dek);
    }

    #[test]
    fn accounts_carry_unread() {
        let (_dir, store, _account, dek) = seed("accounts");
        let accounts = list_accounts(store.conn()).unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].unread, 2);
        assert_eq!(accounts[0].provider, "gmail");
        cleanup(&dek);
    }

    // ---------------------------------------------------- Phase 4: store layer

    fn sent_folder(store: &Store, account: i64) -> i64 {
        dao::upsert_folder(
            store.conn(),
            account,
            "Sent",
            Some("sent"),
            &dao::FolderUpsert {
                uidvalidity: 1,
                uidnext: 1,
                highestmodseq: None,
            },
        )
        .unwrap()
        .unwrap()
        .id
    }

    #[allow(clippy::too_many_arguments)]
    fn insert(
        store: &Store,
        account: i64,
        folder_id: i64,
        uid: u32,
        thrid: Option<&str>,
        from: &str,
        to: &str,
        date: i64,
        unsub: Option<&str>,
    ) -> i64 {
        let mut m = NewMessage {
            uid,
            thrid: thrid.map(Into::into),
            subject: Some(format!("subject {uid}")),
            from: Some(vec![Addr {
                name: Some("Sender".into()),
                email: from.into(),
            }]),
            to: Some(vec![Addr {
                name: None,
                email: to.into(),
            }]),
            date_sent: Some(date),
            date_recv: Some(date),
            importance: Some("important".into()),
            importance_reasons: vec!["test".into()],
            list_unsubscribe: unsub.map(Into::into),
            ..Default::default()
        };
        if from == "me@example.com" {
            m.flags.push("\\Seen".into());
        }
        dao::insert_messages(store.conn(), account, folder_id, &[m]).unwrap();
        store
            .conn()
            .query_row(
                "SELECT id FROM messages WHERE folder_id = ?1 AND uid = ?2",
                [folder_id, uid as i64],
                |r| r.get(0),
            )
            .unwrap()
    }

    /// FR-14 ranking input: the first open latches and credits the sender
    /// exactly once; later opens are no-ops.
    #[test]
    fn opened_latch_credits_sender_once() {
        let (_dir, store, account, dek) = seed("opened");
        let folder = store
            .conn()
            .query_row("SELECT id FROM folders LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let day = 86_400_000i64;
        let id = insert(
            &store,
            account,
            folder,
            50,
            Some("t-open"),
            "news@bulk.example",
            "me@example.com",
            1_700_000_000_000,
            Some("<https://x/u>"),
        );

        assert!(mark_opened(store.conn(), id).unwrap(), "first open counts");
        assert!(
            !mark_opened(store.conn(), id).unwrap(),
            "re-open is a no-op"
        );

        let (opened_at, opened): (i64, i64) = store
            .conn()
            .query_row(
                "SELECT (SELECT opened_at FROM messages WHERE id = ?1) IS NOT NULL,
                        (SELECT COALESCE(MAX(opened), 0) FROM sender_stats
                         WHERE account_id = ?2 AND sender_email = 'news@bulk.example')",
                [id, account],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(opened_at, 1);
        assert_eq!(opened, 1);
        let _ = day;
        cleanup(&dek);
    }

    /// V-4.2 (plan): the follow-up clock is injected — winding `now` forward
    /// past the threshold surfaces the thread; a later reply clears it.
    #[test]
    fn followups_respect_injected_clock_and_clear_on_reply() {
        let (_dir, store, account, dek) = seed("followups");
        let inbox = store
            .conn()
            .query_row("SELECT id FROM folders WHERE role = 'inbox'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let sent = sent_folder(&store, account);
        let day = 86_400_000i64;
        let sent_at = 1_700_000_000_000;

        // I sent a message 5 days before the probe instant.
        insert(
            &store,
            account,
            sent,
            60,
            Some("t-wait"),
            "me@example.com",
            "them@example.org",
            sent_at,
            None,
        );

        // One day after sending: nothing is waiting (threshold 3).
        assert!(
            waiting_for_reply(store.conn(), Scope::Unified, sent_at + day, 3, 50)
                .unwrap()
                .is_empty()
        );
        // Five days after sending: the thread is waiting.
        let rows =
            waiting_for_reply(store.conn(), Scope::Unified, sent_at + 5 * day, 3, 50).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].thrid, "t-wait");
        assert_eq!(rows[0].days_waiting, 5);
        assert_eq!(rows[0].to.as_ref().unwrap().email, "them@example.org");

        // A newer incoming reply clears the wait (latest message is no longer mine).
        insert(
            &store,
            account,
            inbox,
            61,
            Some("t-wait"),
            "them@example.org",
            "me@example.com",
            sent_at + 6 * day,
            None,
        );
        assert!(
            waiting_for_reply(store.conn(), Scope::Unified, sent_at + 8 * day, 3, 50)
                .unwrap()
                .is_empty()
        );
        cleanup(&dek);
    }

    /// FR-14: senders rank never-opened first; per-sender archive targets
    /// resolve to inbox rows only.
    #[test]
    fn subscription_senders_rank_and_archive_targets_resolve() {
        let (_dir, store, account, dek) = seed("cleanup");
        let folder = store
            .conn()
            .query_row("SELECT id FROM folders WHERE role = 'inbox'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let day = 86_400_000i64;
        let t0 = 1_700_000_000_000;
        // Sender A: two messages, never opened. Sender B: one, opened.
        insert(
            &store,
            account,
            folder,
            70,
            Some("t-a1"),
            "a@bulk.example",
            "me@example.com",
            t0,
            Some("<https://a.example/u>"),
        );
        insert(
            &store,
            account,
            folder,
            71,
            Some("t-a2"),
            "a@bulk.example",
            "me@example.com",
            t0 + day,
            Some("<https://a.example/u>"),
        );
        let b_id = insert(
            &store,
            account,
            folder,
            72,
            Some("t-b1"),
            "b@bulk.example",
            "me@example.com",
            t0 + 2 * day,
            Some("<https://b.example/u>"),
        );
        mark_opened(store.conn(), b_id).unwrap();
        // Not subscribed (no List-Unsubscribe) — must never appear.
        insert(
            &store,
            account,
            folder,
            73,
            Some("t-c1"),
            "c@plain.example",
            "me@example.com",
            t0,
            None,
        );

        let rows = subscription_senders(store.conn()).unwrap();
        assert_eq!(rows.len(), 2, "only unsub-capable senders: {rows:?}");
        assert_eq!(rows[0].sender_email, "a@bulk.example", "never-opened first");
        assert_eq!(rows[0].received, 2);
        assert_eq!(rows[0].opened, 0);
        assert_eq!(rows[1].sender_email, "b@bulk.example");
        assert_eq!(rows[1].opened, 1);
        assert_eq!(rows[1].list_unsub_post, None);
        assert_eq!(
            rows[1].list_unsubscribe.as_deref(),
            Some("<https://b.example/u>")
        );

        let ids = sender_message_ids(store.conn(), "a@bulk.example").unwrap();
        assert_eq!(ids.len(), 2);
        cleanup(&dek);
    }

    /// Drafts round-trip through the outbox lifecycle (FR-17/18 seed).
    #[test]
    fn draft_lifecycle() {
        let (_dir, store, account, dek) = seed("drafts");
        let id = dao::add_draft(
            store.conn(),
            &dao::NewDraft {
                account_id: account,
                thread_id: None,
                to: &[Addr {
                    name: None,
                    email: "x@y.z".into(),
                }],
                cc: &[],
                subject: "Hi",
                body_text: "Body",
                in_reply_to: Some("<m@y.z>"),
            },
        )
        .unwrap();
        dao::update_draft(
            store.conn(),
            id,
            &[Addr {
                name: None,
                email: "x@y.z".into(),
            }],
            &[],
            "Hi!",
            "Body!",
        )
        .unwrap();
        dao::set_draft_status(store.conn(), id, "queued", None).unwrap();
        // A queued draft is no longer editable.
        assert!(dao::update_draft(store.conn(), id, &[], &[], "x", "y").is_err());
        let pending = dao::list_drafts(store.conn(), true).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].status, "queued");
        dao::set_draft_status(store.conn(), id, "failed", Some("smtp refused")).unwrap();
        assert_eq!(
            dao::draft_by_id(store.conn(), id)
                .unwrap()
                .unwrap()
                .error
                .as_deref(),
            Some("smtp refused")
        );
        // Editing a failed draft resets it cleanly back to editable 'draft' state.
        dao::update_draft(store.conn(), id, &[], &[], "Retry", "Edited").unwrap();
        let reset = dao::draft_by_id(store.conn(), id).unwrap().unwrap();
        assert_eq!(reset.status, "draft");
        assert!(reset.error.is_none());

        // An in-flight 'sending' draft rejects conflicting writes with Conflict (not NotFound).
        dao::set_draft_status(store.conn(), id, "sending", None).unwrap();
        let err = dao::update_draft(store.conn(), id, &[], &[], "x", "y").unwrap_err();
        assert!(matches!(err, crate::store::StoreError::Conflict(_)));
        let err_q = dao::queue_draft_for_immediate_send(store.conn(), id).unwrap_err();
        assert!(matches!(err_q, crate::store::StoreError::Conflict(_)));

        dao::delete_draft(store.conn(), id).unwrap();
        assert!(dao::draft_by_id(store.conn(), id).unwrap().is_none());
        cleanup(&dek);
    }

    #[test]
    fn search_filtered_applies_metadata_filters_without_text() {
        let (_dir, store, account, dek) = seed("search_filters");
        let unread = search_filtered(
            store.conn(),
            &SearchFilters {
                unread_only: true,
                ..Default::default()
            },
            20,
        )
        .unwrap();
        assert_eq!(unread.len(), 2);

        let imp_from = search_filtered(
            store.conn(),
            &SearchFilters {
                from: Some("friend@"),
                important_only: true,
                account_id: Some(account),
                ..Default::default()
            },
            20,
        )
        .unwrap();
        assert_eq!(imp_from.len(), 1);
        assert_eq!(imp_from[0].subject, "Lunch?");
        cleanup(&dek);
    }

    #[test]
    fn gmail_all_mail_derives_archive_and_dedups_threads_and_search() {
        let (_dir, store, account, dek) = seed("gmail_archive");
        let conn = store.conn();
        let all_mail = dao::upsert_folder(
            conn,
            account,
            "[Gmail]/All Mail",
            Some("all"),
            &dao::FolderUpsert {
                uidvalidity: 99,
                uidnext: 100,
                highestmodseq: None,
            },
        )
        .unwrap()
        .unwrap();
        let sent = dao::upsert_folder(
            conn,
            account,
            "[Gmail]/Sent Mail",
            Some("sent"),
            &dao::FolderUpsert {
                uidvalidity: 98,
                uidnext: 100,
                highestmodseq: None,
            },
        )
        .unwrap()
        .unwrap();
        let junk = dao::upsert_folder(
            conn,
            account,
            "[Gmail]/Spam",
            Some("junk"),
            &dao::FolderUpsert {
                uidvalidity: 97,
                uidnext: 100,
                highestmodseq: None,
            },
        )
        .unwrap()
        .unwrap();

        let inbox_id: i64 = conn
            .query_row(
                "SELECT id FROM folders WHERE account_id = ?1 AND role = 'inbox'",
                [account],
                |r| r.get(0),
            )
            .unwrap();
        dao::insert_messages(
            conn,
            account,
            inbox_id,
            &[
                dao::NewMessage {
                    uid: 50,
                    message_id: Some("<lunch1@x>".into()),
                    thrid: Some("t-lunch".into()),
                    subject: Some("Lunch?".into()),
                    date_recv: Some(1_000),
                    ..Default::default()
                },
                dao::NewMessage {
                    uid: 51,
                    message_id: Some("<lunch2@x>".into()),
                    thrid: Some("t-lunch".into()),
                    subject: Some("Re: Lunch?".into()),
                    date_recv: Some(2_000),
                    ..Default::default()
                },
            ],
        )
        .unwrap();

        // 1) Mirror of inbox <lunch1@x> inside [Gmail]/All Mail (active inbox, NOT archived)
        // 2) Purely archived received email <arch@x> inside [Gmail]/All Mail
        // 3) Standalone sent email <onlysent@x> in BOTH Sent and All Mail (stays Sent, NOT Archive)
        dao::insert_messages(
            conn,
            account,
            all_mail.id,
            &[
                dao::NewMessage {
                    uid: 10,
                    message_id: Some("<lunch1@x>".into()),
                    thrid: Some("t-lunch".into()),
                    subject: Some("Lunch?".into()),
                    date_recv: Some(1_000),
                    ..Default::default()
                },
                dao::NewMessage {
                    uid: 11,
                    message_id: Some("<arch@x>".into()),
                    thrid: Some("t-arch".into()),
                    subject: Some("Archived contract".into()),
                    from: Some(vec![Addr {
                        name: None,
                        email: "legal@partner.example".into(),
                    }]),
                    date_recv: Some(3_000),
                    ..Default::default()
                },
                dao::NewMessage {
                    uid: 12,
                    message_id: Some("<onlysent@x>".into()),
                    thrid: Some("t-sent".into()),
                    subject: Some("Outbound pitch".into()),
                    date_recv: Some(4_000),
                    ..Default::default()
                },
            ],
        )
        .unwrap();
        dao::insert_messages(
            conn,
            account,
            sent.id,
            &[dao::NewMessage {
                uid: 1,
                message_id: Some("<onlysent@x>".into()),
                thrid: Some("t-sent".into()),
                subject: Some("Outbound pitch".into()),
                date_recv: Some(4_000),
                ..Default::default()
            }],
        )
        .unwrap();
        dao::insert_messages(
            conn,
            account,
            junk.id,
            &[dao::NewMessage {
                uid: 1,
                message_id: Some("<spam@x>".into()),
                thrid: Some("t-spam".into()),
                subject: Some("Hidden spam pitch".into()),
                flags: vec!["\\Seen".into()],
                date_recv: Some(5_000),
                ..Default::default()
            }],
        )
        .unwrap();

        let archive_rows = thread_list_in_folder(
            conn,
            Scope::Unified,
            FolderFilter::Archive,
            ImportanceFilter::All,
            50,
            0,
        )
        .unwrap();
        assert_eq!(
            archive_rows.len(),
            1,
            "only <arch@x> is archived: {archive_rows:?}"
        );
        assert_eq!(archive_rows[0].thrid, "t-arch");

        // thread_messages_for_view deduplicates <lunch1@x> across INBOX + All Mail.
        let lunch_msgs =
            thread_messages_for_view(conn, "t-lunch", Some(FolderFilter::Inbox)).unwrap();
        assert_eq!(
            lunch_msgs.len(),
            2,
            "t-lunch has <lunch1@x> (deduped) + <lunch2@x>"
        );

        // Search scopes: #in:email excludes junk, #in:all includes junk & dedups copies, #in:spam finds junk.
        let email_hits = search_filtered(
            conn,
            &SearchFilters {
                query: "pitch",
                folder_role: Some("email"),
                ..Default::default()
            },
            20,
        )
        .unwrap();
        assert_eq!(email_hits.len(), 1);
        assert_eq!(email_hits[0].folder_role.as_deref(), Some("sent"));

        let all_hits = search_filtered(
            conn,
            &SearchFilters {
                query: "pitch",
                folder_role: Some("all"),
                ..Default::default()
            },
            20,
        )
        .unwrap();
        assert_eq!(all_hits.len(), 2);

        let spam_hits = search_filtered(
            conn,
            &SearchFilters {
                folder_role: Some("spam"),
                ..Default::default()
            },
            20,
        )
        .unwrap();
        assert_eq!(spam_hits.len(), 1);
        assert_eq!(spam_hits[0].folder_role.as_deref(), Some("junk"));

        // Confirm message_in_hidden_folder protects Spam from MCP (FR-27).
        assert!(message_in_hidden_folder(conn, spam_hits[0].message_id).unwrap());

        cleanup(&dek);
    }

    #[test]
    fn thread_messages_returns_message_id_and_cc_and_thread_list_returns_muted() {
        let (_dir, store, account, dek) = seed("a1_msg_id_cc");
        let conn = store.conn();
        let archive_folder = dao::upsert_folder(
            conn,
            account,
            "Archive",
            Some("archive"),
            &dao::FolderUpsert {
                uidvalidity: 1,
                uidnext: 1,
                highestmodseq: None,
            },
        )
        .unwrap()
        .unwrap();
        dao::insert_messages(
            conn,
            account,
            archive_folder.id,
            &[dao::NewMessage {
                uid: 1,
                message_id: Some("<msg-a1@example.com>".into()),
                thrid: Some("t-a1".into()),
                subject: Some("Phase A1".into()),
                from: Some(vec![Addr {
                    name: Some("Alice".into()),
                    email: "alice@example.com".into(),
                }]),
                cc: Some(vec![Addr {
                    name: Some("Bob".into()),
                    email: "bob@example.com".into(),
                }]),
                date_recv: Some(2_000),
                ..Default::default()
            }],
        )
        .unwrap();

        let msgs = thread_messages(conn, "t-a1").unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].message_id.as_deref(), Some("<msg-a1@example.com>"));
        assert_eq!(msgs[0].cc.len(), 1);
        assert_eq!(msgs[0].cc[0].email, "bob@example.com");

        let view_msgs =
            thread_messages_for_view(conn, "t-a1", Some(FolderFilter::Archive)).unwrap();
        assert_eq!(view_msgs.len(), 1);
        assert_eq!(
            view_msgs[0].message_id.as_deref(),
            Some("<msg-a1@example.com>")
        );
        assert_eq!(view_msgs[0].cc[0].email, "bob@example.com");

        set_thread_muted(conn, "t-a1", true).unwrap();
        let arch = thread_list_in_folder(
            conn,
            Scope::Unified,
            FolderFilter::Archive,
            ImportanceFilter::All,
            50,
            0,
        )
        .unwrap();
        assert_eq!(arch.len(), 1);
        assert!(arch[0].muted);

        cleanup(&dek);
    }

    #[test]
    fn thread_list_cte_matches_legacy_sql_and_avoids_full_table_scan_on_sort() {
        let (_dir, store, acc, _dek) = seed("b5_cte_parity");
        let conn = store.conn();
        let inbox_id: i64 = conn
            .query_row(
                "SELECT id FROM folders WHERE account_id = ?1 AND role = 'inbox'",
                [acc],
                |r| r.get(0),
            )
            .unwrap();
        let sent_folder = dao::upsert_folder(
            conn,
            acc,
            "Sent",
            Some("sent"),
            &dao::FolderUpsert {
                uidvalidity: 1,
                uidnext: 1,
                highestmodseq: None,
            },
        )
        .unwrap()
        .unwrap();

        dao::insert_messages(
            conn,
            acc,
            inbox_id,
            &[
                dao::NewMessage {
                    uid: 1,
                    message_id: Some("<p1@x>".into()),
                    thrid: Some("tp-1".into()),
                    subject: Some("First".into()),
                    date_recv: Some(1_000),
                    flags: vec![],
                    importance: Some("important".into()),
                    ..Default::default()
                },
                dao::NewMessage {
                    uid: 2,
                    message_id: Some("<p2@x>".into()),
                    thrid: Some("tp-1".into()),
                    subject: Some("Re: First".into()),
                    date_recv: Some(3_000),
                    flags: vec!["\\Seen".into()],
                    importance: Some("important".into()),
                    ..Default::default()
                },
                dao::NewMessage {
                    uid: 3,
                    message_id: Some("<p3@x>".into()),
                    thrid: Some("tp-2".into()),
                    subject: Some("Second".into()),
                    date_recv: Some(2_000),
                    flags: vec![],
                    importance: Some("other".into()),
                    ..Default::default()
                },
            ],
        )
        .unwrap();
        dao::insert_messages(
            conn,
            acc,
            sent_folder.id,
            &[dao::NewMessage {
                uid: 1,
                message_id: Some("<p4@x>".into()),
                thrid: Some("tp-1".into()),
                subject: Some("Re: First".into()),
                date_recv: Some(2_500),
                flags: vec!["\\Seen".into()],
                ..Default::default()
            }],
        )
        .unwrap();

        // Compare CTE thread_list_in_folder against legacy correlated SQL across filters.
        let cte_all = thread_list_in_folder(
            conn,
            Scope::Unified,
            FolderFilter::Inbox,
            ImportanceFilter::All,
            50,
            0,
        )
        .unwrap();
        let legacy_all: Vec<(String, i64, i64, i64)> = conn
            .prepare(
                "SELECT m.thrid,
                        (SELECT COUNT(DISTINCT COALESCE(NULLIF(x.x_gm_msgid, ''), NULLIF(x.message_id, ''), CAST(x.id AS TEXT)))
                         FROM messages x JOIN folders xf ON xf.id = x.folder_id
                         WHERE x.thrid = m.thrid AND COALESCE(xf.role, '') NOT IN ('junk', 'trash')),
                        (SELECT COALESCE(SUM(x.unread), 0)
                         FROM messages x JOIN folders xf ON xf.id = x.folder_id
                         WHERE x.thrid = m.thrid AND COALESCE(xf.role, '') NOT IN ('junk', 'trash')
                           AND x.id IN (
                             SELECT MIN(x2.id) FROM messages x2 JOIN folders xf2 ON xf2.id = x2.folder_id
                             WHERE x2.thrid = m.thrid AND COALESCE(xf2.role, '') NOT IN ('junk', 'trash')
                             GROUP BY COALESCE(NULLIF(x2.x_gm_msgid, ''), NULLIF(x2.message_id, ''), CAST(x2.id AS TEXT))
                           )),
                        COALESCE(m.date_recv, m.date_sent, 0) AS sort_date
                 FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE m.thrid IS NOT NULL AND f.role = 'inbox'
                   AND COALESCE(m.date_recv, m.date_sent, 0) = (
                     SELECT MAX(COALESCE(x.date_recv, x.date_sent, 0))
                     FROM messages x JOIN folders xf ON xf.id = x.folder_id
                     WHERE x.thrid = m.thrid AND xf.role = 'inbox'
                   )
                 ORDER BY sort_date DESC",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();

        let cte_tuples: Vec<(String, i64, i64, i64)> = cte_all
            .iter()
            .map(|r| (r.thrid.clone(), r.msg_count, r.unread_count, r.last_date))
            .collect();
        assert_eq!(cte_tuples, legacy_all);

        let cte_imp = thread_list_in_folder(
            conn,
            Scope::Unified,
            FolderFilter::Inbox,
            ImportanceFilter::Important,
            50,
            0,
        )
        .unwrap();
        assert_eq!(cte_imp.len(), 1);
        assert_eq!(cte_imp[0].thrid, "tp-1");

        let plan: Vec<String> = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT m.thrid, COALESCE(m.date_recv, m.date_sent, 0) AS sort_date
                 FROM messages m
                 WHERE m.folder_id = ?1
                 ORDER BY COALESCE(m.date_recv, m.date_sent, 0) DESC
                 LIMIT 50",
            )
            .unwrap()
            .query_map([inbox_id], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let joined = plan.join(" | ");
        assert!(
            joined.contains("idx_messages_folder_sort"),
            "expected idx_messages_folder_sort in EXPLAIN: {joined}"
        );
        assert!(
            !joined.contains("TEMP B-TREE"),
            "unexpected TEMP B-TREE in EXPLAIN: {joined}"
        );
    }

    #[test]
    fn snooze_hides_from_inbox_shows_in_snoozed_and_wakes_on_reply() {
        let (_dir, store, acc, _dek) = seed("snooze_q");
        let conn = store.conn();
        let inbox_id: i64 = conn
            .query_row(
                "SELECT id FROM folders WHERE account_id = ?1 AND role = 'inbox'",
                [acc],
                |r| r.get(0),
            )
            .unwrap();
        dao::insert_messages(
            conn,
            acc,
            inbox_id,
            &[NewMessage {
                uid: 100,
                message_id: Some("<sn1@x>".into()),
                thrid: Some("t-sn-q".into()),
                subject: Some("Snoozable".into()),
                date_recv: Some(10_000),
                flags: vec!["\\Seen".into()],
                ..Default::default()
            }],
        )
        .unwrap();

        let future = dao::now_ms() + 3_600_000;
        dao::set_snooze(conn, "t-sn-q", future, true).unwrap();

        let inbox_rows = thread_list_in_folder(
            conn,
            Scope::Unified,
            FolderFilter::Inbox,
            ImportanceFilter::All,
            50,
            0,
        )
        .unwrap();
        assert!(!inbox_rows.iter().any(|r| r.thrid == "t-sn-q"));

        let snoozed_rows = thread_list_in_folder(
            conn,
            Scope::Unified,
            FolderFilter::Snoozed,
            ImportanceFilter::All,
            50,
            0,
        )
        .unwrap();
        assert_eq!(snoozed_rows.len(), 1);
        assert_eq!(snoozed_rows[0].thrid, "t-sn-q");
        assert_eq!(snoozed_rows[0].snoozed_until, Some(future));

        // Simulate incoming reply waking it early when snooze_return_on_reply=1.
        dao::insert_messages(
            conn,
            acc,
            inbox_id,
            &[NewMessage {
                uid: 101,
                message_id: Some("<sn2@x>".into()),
                thrid: Some("t-sn-q".into()),
                subject: Some("Re: Snoozable".into()),
                date_recv: Some(20_000),
                flags: vec![],
                ..Default::default()
            }],
        )
        .unwrap();
        let reply_id = dao::message_id_by_uid(conn, inbox_id, 101)
            .unwrap()
            .unwrap();
        assert_eq!(
            dao::clear_snooze_on_reply_for_messages(conn, acc, &[reply_id]).unwrap(),
            1
        );

        let woken_inbox = thread_list_in_folder(
            conn,
            Scope::Unified,
            FolderFilter::Inbox,
            ImportanceFilter::All,
            50,
            0,
        )
        .unwrap();
        let woken = woken_inbox.iter().find(|r| r.thrid == "t-sn-q").unwrap();
        assert!(woken.returned_from_snooze);
        assert!(woken.snoozed_until.is_none());

        dao::dismiss_snooze_chip(conn, "t-sn-q").unwrap();
        let cleared = thread_list_in_folder(
            conn,
            Scope::Unified,
            FolderFilter::Inbox,
            ImportanceFilter::All,
            50,
            0,
        )
        .unwrap();
        assert!(
            !cleared
                .iter()
                .find(|r| r.thrid == "t-sn-q")
                .unwrap()
                .returned_from_snooze
        );
    }

    #[test]
    fn gmail_all_mail_archive_predicate_excludes_inbox_sent_and_keeps_archived() {
        let (_dir, store, acc, _dek) = seed("gmail_archive_q");
        let conn = store.conn();
        let fopts = dao::FolderUpsert {
            uidvalidity: 1,
            uidnext: 100,
            highestmodseq: None,
        };
        let inbox = dao::upsert_folder(conn, acc, "INBOX", Some("inbox"), &fopts)
            .unwrap()
            .unwrap()
            .id;
        let sent = dao::upsert_folder(conn, acc, "[Gmail]/Sent Mail", Some("sent"), &fopts)
            .unwrap()
            .unwrap()
            .id;
        let all = dao::upsert_folder(conn, acc, "[Gmail]/All Mail", Some("all"), &fopts)
            .unwrap()
            .unwrap()
            .id;

        // Clear any messages seeded by `seed(...)` so counts reflect only this scenario.
        conn.execute("DELETE FROM messages WHERE account_id = ?1", [acc])
            .unwrap();

        // Thread 1: exists in both INBOX and All Mail -> must NOT count as Archive.
        // Message 2: exists in Sent and All Mail (different thread) -> must NOT count as Archive.
        // Thread 3: exists ONLY in All Mail -> MUST count as Archive.
        dao::insert_messages(
            conn,
            acc,
            inbox,
            &[NewMessage {
                uid: 1,
                message_id: Some("<in@x>".into()),
                thrid: Some("t-in".into()),
                subject: Some("In Inbox".into()),
                date_recv: Some(1_000),
                flags: vec![],
                ..Default::default()
            }],
        )
        .unwrap();
        dao::insert_messages(
            conn,
            acc,
            sent,
            &[NewMessage {
                uid: 2,
                message_id: Some("<sent@x>".into()),
                thrid: Some("t-sent".into()),
                subject: Some("Sent".into()),
                date_recv: Some(2_000),
                flags: vec!["\\Seen".into()],
                ..Default::default()
            }],
        )
        .unwrap();
        dao::insert_messages(
            conn,
            acc,
            all,
            &[
                NewMessage {
                    uid: 10,
                    message_id: Some("<in@x>".into()),
                    thrid: Some("t-in".into()),
                    subject: Some("In Inbox".into()),
                    date_recv: Some(1_000),
                    flags: vec![],
                    ..Default::default()
                },
                NewMessage {
                    uid: 11,
                    message_id: Some("<sent@x>".into()),
                    thrid: Some("t-sent".into()),
                    subject: Some("Sent".into()),
                    date_recv: Some(2_000),
                    flags: vec!["\\Seen".into()],
                    ..Default::default()
                },
                NewMessage {
                    uid: 12,
                    message_id: Some("<arch@x>".into()),
                    thrid: Some("t-arch".into()),
                    subject: Some("Archived Only".into()),
                    date_recv: Some(3_000),
                    flags: vec![],
                    ..Default::default()
                },
            ],
        )
        .unwrap();

        let counts = folder_counts(conn, Some(acc)).unwrap();
        let arch_count = counts.iter().find(|c| c.role == "archive").unwrap();
        assert_eq!(arch_count.total, 1);
        assert_eq!(arch_count.unread, 1);

        let arch_threads = thread_list_in_folder(
            conn,
            Scope::Account(acc),
            FolderFilter::Archive,
            ImportanceFilter::All,
            50,
            0,
        )
        .unwrap();
        assert_eq!(arch_threads.len(), 1);
        assert_eq!(arch_threads[0].thrid, "t-arch");
    }
}
