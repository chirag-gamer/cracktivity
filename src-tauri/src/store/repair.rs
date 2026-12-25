//! One-shot data repairs that run inside migration 7 (D-055).
//!
//! * `repair_poisoned_bodies` — pre-D-053 body prefetch wrote the body of the
//!   wrong mailbox's highest UID into hundreds of rows (RC-6). A body shared
//!   by messages with different Message-IDs *and* different subjects cannot
//!   be theirs; clearing it makes lazy fetch re-download the right one.
//! * `repair_encoded_headers` — headers were stored without RFC 2047
//!   decoding (RC-8); decode subjects and display names in place.

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};

use super::dao::Addr;
use super::StoreError;
use crate::mail::headers::decode_encoded_words;

#[derive(Debug, Default, PartialEq)]
pub struct RepairReport {
    pub bodies_cleared: usize,
    pub headers_decoded: usize,
}

pub fn run_v7(conn: &Connection) -> Result<RepairReport, StoreError> {
    Ok(RepairReport {
        bodies_cleared: repair_poisoned_bodies(conn)?,
        headers_decoded: repair_encoded_headers(conn)?,
    })
}

#[derive(Default)]
struct Group {
    ids: Vec<i64>,
    message_ids: HashSet<String>,
    subjects: HashSet<String>,
}

pub fn repair_poisoned_bodies(conn: &Connection) -> Result<usize, StoreError> {
    let mut groups: HashMap<(i64, [u8; 32]), Group> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, account_id, COALESCE(message_id, ''), COALESCE(subject, ''),
                    COALESCE(body_html, ''), COALESCE(body_text, '')
             FROM messages WHERE body_html IS NOT NULL OR body_text IS NOT NULL",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let account: i64 = r.get(1)?;
            let mid: String = r.get(2)?;
            let subject: String = r.get(3)?;
            let html: String = r.get(4)?;
            let text: String = r.get(5)?;
            if html.is_empty() && text.is_empty() {
                continue;
            }
            let mut h = Sha256::new();
            h.update(html.as_bytes());
            h.update([0u8]);
            h.update(text.as_bytes());
            let g = groups.entry((account, h.finalize().into())).or_default();
            g.ids.push(id);
            if !mid.trim().is_empty() {
                g.message_ids.insert(mid.trim().to_ascii_lowercase());
            }
            g.subjects.insert(subject.trim().to_lowercase());
        }
    }
    let mut cleared = 0usize;
    for g in groups.values() {
        if g.message_ids.len() >= 2 && g.subjects.len() >= 2 {
            for id in &g.ids {
                cleared += conn.execute(
                    "UPDATE messages SET body_text = NULL, body_html = NULL, snippet = NULL
                     WHERE id = ?1",
                    params![id],
                )?;
                conn.execute(
                    "DELETE FROM inline_parts WHERE message_id = ?1",
                    params![id],
                )?;
            }
        }
    }
    Ok(cleared)
}

fn decode_addr_json(raw: &str) -> Option<String> {
    if !raw.contains("=?") {
        return None;
    }
    let mut addrs: Vec<Addr> = serde_json::from_str(raw).ok()?;
    for a in &mut addrs {
        if let Some(n) = a.name.as_deref().filter(|n| n.contains("=?")) {
            a.name = Some(decode_encoded_words(n));
        }
    }
    serde_json::to_string(&addrs).ok()
}

pub fn repair_encoded_headers(conn: &Connection) -> Result<usize, StoreError> {
    type Row = (
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<Row> = {
        let mut stmt = conn.prepare(
            "SELECT id, subject, from_json, to_json, cc_json FROM messages
             WHERE subject LIKE '%=?%' OR from_json LIKE '%=?%'
                OR to_json LIKE '%=?%' OR cc_json LIKE '%=?%'",
        )?;
        let out = stmt
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<_, _>>()?;
        out
    };
    let mut changed = 0usize;
    for (id, subject, from, to, cc) in rows {
        let new_subject = subject.as_deref().map(decode_encoded_words);
        let new_from = from.as_deref().and_then(decode_addr_json).or(from);
        let new_to = to.as_deref().and_then(decode_addr_json).or(to);
        let new_cc = cc.as_deref().and_then(decode_addr_json).or(cc);
        changed += conn.execute(
            "UPDATE messages SET subject = ?2, from_json = ?3, to_json = ?4, cc_json = ?5
             WHERE id = ?1",
            params![id, new_subject, new_from, new_to, new_cc],
        )?;
    }
    Ok(changed)
}
