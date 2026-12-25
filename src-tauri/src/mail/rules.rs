//! Local arrival rules and blocked-sender routing (FR-43, FR-44 / D-060).
//! Evaluates newly synced messages using safe, case-insensitive header/string
//! matches (no regex) and executes existing `mail::actions` when a transport
//! is present or offline DB fallbacks otherwise. Never hard-deletes mail.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::mail::{
    actions,
    transport::{MailTransport, SpecialRole},
};
use crate::store::{dao, Store, StoreError};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleCondition {
    /// One of `"from"`, `"to"`, `"subject"`, `"header"`.
    pub field: String,
    /// One of `"contains"`, `"equals"`.
    pub op: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleMatch {
    /// `true` = match all conditions (AND); `false` = match any condition (OR).
    #[serde(default = "default_true")]
    pub all: bool,
    #[serde(default)]
    pub conditions: Vec<RuleCondition>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleAction {
    #[serde(default)]
    pub mark_read: bool,
    #[serde(default)]
    pub star: bool,
    #[serde(default)]
    pub important: Option<bool>,
    #[serde(default)]
    pub archive: bool,
    #[serde(default)]
    pub trash: bool,
    #[serde(default)]
    pub move_to: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RulePreviewHit {
    pub message_id: i64,
    pub account_id: i64,
    pub subject: String,
    pub from: Vec<dao::Addr>,
}

pub struct MsgMatchRow {
    pub id: i64,
    pub account_id: i64,
    pub subject: String,
    pub from: Vec<dao::Addr>,
    pub to: Vec<dao::Addr>,
    pub headers_json: Option<String>,
}

fn match_op(op: &str, haystack: &str, needle: &str) -> bool {
    let n = needle.trim().to_ascii_lowercase();
    if n.is_empty() {
        return false;
    }
    let h = haystack.trim().to_ascii_lowercase();
    match op.trim().to_ascii_lowercase().as_str() {
        "equals" => h == n,
        _ => h.contains(&n),
    }
}

fn addrs_match(addrs: &[dao::Addr], op: &str, needle: &str) -> bool {
    addrs.iter().any(|a| {
        match_op(op, &a.email, needle)
            || a.name
                .as_deref()
                .is_some_and(|name| match_op(op, name, needle))
    })
}

pub fn matches_condition(cond: &RuleCondition, msg: &MsgMatchRow) -> bool {
    match cond.field.trim().to_ascii_lowercase().as_str() {
        "from" => addrs_match(&msg.from, &cond.op, &cond.value),
        "to" => addrs_match(&msg.to, &cond.op, &cond.value),
        "subject" => match_op(&cond.op, &msg.subject, &cond.value),
        "header" => msg
            .headers_json
            .as_deref()
            .is_some_and(|raw| match_op(&cond.op, raw, &cond.value)),
        _ => false,
    }
}

pub fn matches_rule(rule: &RuleMatch, msg: &MsgMatchRow) -> bool {
    if rule.conditions.is_empty() {
        return false;
    }
    if rule.all {
        rule.conditions.iter().all(|c| matches_condition(c, msg))
    } else {
        rule.conditions.iter().any(|c| matches_condition(c, msg))
    }
}

pub fn load_msg_match_row(
    conn: &Connection,
    message_id: i64,
) -> Result<Option<MsgMatchRow>, StoreError> {
    use rusqlite::OptionalExtension;
    Ok(conn
        .query_row(
            "SELECT id, account_id, COALESCE(subject, ''), from_json, to_json, headers_json
             FROM messages WHERE id = ?1",
            params![message_id],
            |r| {
                let from_raw: Option<String> = r.get(3)?;
                let to_raw: Option<String> = r.get(4)?;
                Ok(MsgMatchRow {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    subject: r.get(2)?,
                    from: from_raw
                        .and_then(|j| serde_json::from_str(&j).ok())
                        .unwrap_or_default(),
                    to: to_raw
                        .and_then(|j| serde_json::from_str(&j).ok())
                        .unwrap_or_default(),
                    headers_json: r.get(5)?,
                })
            },
        )
        .optional()?)
}

/// Tests a rule against recent inbox messages without mutating anything.
pub fn test_rule_against_inbox(
    conn: &Connection,
    account_id: Option<i64>,
    rule: &RuleMatch,
    limit: usize,
) -> Result<Vec<RulePreviewHit>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT m.id, m.account_id, COALESCE(m.subject, ''), m.from_json, m.to_json, m.headers_json
         FROM messages m
         JOIN folders f ON f.id = m.folder_id
         WHERE f.role = 'inbox'
           AND (?1 IS NULL OR m.account_id = ?1)
         ORDER BY COALESCE(m.date_recv, m.date_sent, 0) DESC
         LIMIT 500",
    )?;
    let rows = stmt
        .query_map(params![account_id], |r| {
            let from_raw: Option<String> = r.get(3)?;
            let to_raw: Option<String> = r.get(4)?;
            Ok(MsgMatchRow {
                id: r.get(0)?,
                account_id: r.get(1)?,
                subject: r.get(2)?,
                from: from_raw
                    .and_then(|j| serde_json::from_str(&j).ok())
                    .unwrap_or_default(),
                to: to_raw
                    .and_then(|j| serde_json::from_str(&j).ok())
                    .unwrap_or_default(),
                headers_json: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut hits = Vec::new();
    for m in rows {
        if matches_rule(rule, &m) {
            hits.push(RulePreviewHit {
                message_id: m.id,
                account_id: m.account_id,
                subject: m.subject,
                from: m.from,
            });
            if hits.len() >= limit {
                break;
            }
        }
    }
    Ok(hits)
}

fn local_move_to_role(
    conn: &Connection,
    account_id: i64,
    message_id: i64,
    roles: &[&str],
) -> Result<bool, StoreError> {
    for role in roles {
        let fid: Option<i64> = {
            use rusqlite::OptionalExtension;
            conn.query_row(
                "SELECT id FROM folders WHERE account_id = ?1 AND role = ?2 LIMIT 1",
                params![account_id, *role],
                |r| r.get(0),
            )
            .optional()?
        };
        if let Some(fid) = fid {
            conn.execute(
                "UPDATE messages SET folder_id = ?2, updated_at = ?3 WHERE id = ?1",
                params![message_id, fid, dao::now_ms()],
            )?;
            return Ok(true);
        }
    }
    Ok(false)
}

fn route_blocked_sender(
    transport: &mut Option<&mut dyn MailTransport>,
    store: &Store,
    account_id: i64,
    message_id: i64,
) {
    if let Some(t) = transport.as_deref_mut() {
        if actions::move_to_role(t, store, message_id, SpecialRole::Trash).is_ok()
            || actions::archive(t, store, message_id).is_ok()
        {
            return;
        }
    }
    let _ = local_move_to_role(store.conn(), account_id, message_id, &["trash", "archive"]);
}

fn apply_action(
    transport: &mut Option<&mut dyn MailTransport>,
    store: &Store,
    account_id: i64,
    message_id: i64,
    action: &RuleAction,
) {
    if action.mark_read {
        if let Some(t) = transport.as_deref_mut() {
            let _ = actions::mark_read(t, store, message_id, false);
        } else {
            let _ = store.conn().execute(
                "UPDATE messages SET unread = 0, updated_at = ?2 WHERE id = ?1",
                params![message_id, dao::now_ms()],
            );
        }
    }
    if action.star {
        if let Some(t) = transport.as_deref_mut() {
            let _ = actions::set_starred(t, store, message_id, true);
        } else {
            let _ = store.conn().execute(
                "UPDATE messages SET starred = 1, updated_at = ?2 WHERE id = ?1",
                params![message_id, dao::now_ms()],
            );
        }
    }
    if let Some(imp) = action.important {
        let _ = actions::set_importance(store, message_id, imp);
    }
    if let Some(ref folder) = action.move_to {
        let trimmed = folder.trim();
        if !trimmed.is_empty() {
            if let Some(t) = transport.as_deref_mut() {
                if actions::move_to_folder(t, store, message_id, trimmed).is_ok() {
                    return;
                }
            }
            let fid: Option<i64> = {
                use rusqlite::OptionalExtension;
                store
                    .conn()
                    .query_row(
                        "SELECT id FROM folders WHERE account_id = ?1 AND name = ?2 LIMIT 1",
                        params![account_id, trimmed],
                        |r| r.get(0),
                    )
                    .optional()
                    .ok()
                    .flatten()
            };
            if let Some(fid) = fid {
                let _ = store.conn().execute(
                    "UPDATE messages SET folder_id = ?2, updated_at = ?3 WHERE id = ?1",
                    params![message_id, fid, dao::now_ms()],
                );
            }
            return;
        }
    }
    if action.trash {
        if let Some(t) = transport.as_deref_mut() {
            if actions::move_to_role(t, store, message_id, SpecialRole::Trash).is_ok() {
                return;
            }
        }
        let _ = local_move_to_role(store.conn(), account_id, message_id, &["trash"]);
    } else if action.archive {
        if let Some(t) = transport.as_deref_mut() {
            if actions::archive(t, store, message_id).is_ok() {
                return;
            }
        }
        let _ = local_move_to_role(store.conn(), account_id, message_id, &["archive", "all"]);
    }
}

/// Evaluates blocked-sender routing and enabled local rules against newly synced
/// inbox messages. Returns the number of rule hits applied.
pub fn evaluate_new_messages(
    mut transport: Option<&mut dyn MailTransport>,
    store: &Store,
    account_id: i64,
    message_ids: &[i64],
) -> usize {
    if message_ids.is_empty() {
        return 0;
    }
    let rules = dao::list_rules(store.conn(), Some(account_id))
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.enabled)
        .filter_map(|r| {
            let m: RuleMatch = serde_json::from_str(&r.match_json).ok()?;
            let a: RuleAction = serde_json::from_str(&r.action_json).ok()?;
            Some((r.id, r.name, m, a))
        })
        .collect::<Vec<_>>();

    let mut applied = 0usize;
    for &msg_id in message_ids {
        let Ok(Some(msg)) = load_msg_match_row(store.conn(), msg_id) else {
            continue;
        };
        let sender_blocked = msg
            .from
            .iter()
            .any(|a| dao::is_sender_blocked(store.conn(), account_id, &a.email).unwrap_or(false));
        if sender_blocked {
            route_blocked_sender(&mut transport, store, account_id, msg_id);
            let _ = dao::audit(
                store.conn(),
                "user",
                "blocked_sender_routed",
                json!({ "account_id": account_id, "message_id": msg_id }),
            );
            continue;
        }
        for (rule_id, rule_name, rule_match, rule_action) in &rules {
            if matches_rule(rule_match, &msg) {
                apply_action(&mut transport, store, account_id, msg_id, rule_action);
                let _ = dao::audit(
                    store.conn(),
                    "user",
                    "rule_applied",
                    json!({
                        "rule_id": rule_id,
                        "rule_name": rule_name,
                        "account_id": account_id,
                        "message_id": msg_id,
                    }),
                );
                applied += 1;
            }
        }
    }
    applied
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::dao::{Addr, NewAccount, NewMessage};

    fn seed(name: &str) -> (tempfile::TempDir, Store, i64, i64, i64) {
        let dir = tempfile::tempdir().unwrap();
        let dek = format!("cracktivity.test.rules.{name}.{}", std::process::id());
        let store = Store::open(dir.path(), &dek).unwrap();
        let acc = dao::add_account(
            store.conn(),
            &NewAccount {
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
        let fup = dao::FolderUpsert {
            uidvalidity: 1,
            uidnext: 100,
            highestmodseq: None,
        };
        let inbox = dao::upsert_folder(store.conn(), acc, "INBOX", Some("inbox"), &fup)
            .unwrap()
            .unwrap()
            .id;
        let trash = dao::upsert_folder(store.conn(), acc, "Trash", Some("trash"), &fup)
            .unwrap()
            .unwrap()
            .id;
        (dir, store, acc, inbox, trash)
    }

    #[test]
    fn rule_matcher_supports_from_to_subject_header_contains_equals() {
        let msg = MsgMatchRow {
            id: 1,
            account_id: 1,
            subject: "Weekly Receipt #42".into(),
            from: vec![Addr {
                name: Some("Billing Bot".into()),
                email: "Receipts@Acme.com".into(),
            }],
            to: vec![Addr {
                name: None,
                email: "me@gmail.com".into(),
            }],
            headers_json: Some(r#"{"List-Id":"news.acme.com"}"#.into()),
        };

        assert!(matches_rule(
            &RuleMatch {
                all: true,
                conditions: vec![
                    RuleCondition {
                        field: "from".into(),
                        op: "equals".into(),
                        value: "receipts@acme.com".into(),
                    },
                    RuleCondition {
                        field: "subject".into(),
                        op: "contains".into(),
                        value: "receipt".into(),
                    },
                    RuleCondition {
                        field: "header".into(),
                        op: "contains".into(),
                        value: "news.acme.com".into(),
                    },
                ],
            },
            &msg,
        ));

        assert!(!matches_rule(
            &RuleMatch {
                all: true,
                conditions: vec![RuleCondition {
                    field: "to".into(),
                    op: "equals".into(),
                    value: "other@gmail.com".into(),
                }],
            },
            &msg,
        ));
    }

    #[test]
    fn blocked_sender_and_rules_route_new_messages_and_write_audit_log() {
        let (_dir, store, acc, inbox, trash) = seed("route");
        dao::upsert_rule(
            store.conn(),
            None,
            Some(acc),
            "Mark receipts read & star",
            true,
            &serde_json::to_string(&RuleMatch {
                all: true,
                conditions: vec![RuleCondition {
                    field: "subject".into(),
                    op: "contains".into(),
                    value: "invoice".into(),
                }],
            })
            .unwrap(),
            &serde_json::to_string(&RuleAction {
                mark_read: true,
                star: true,
                ..Default::default()
            })
            .unwrap(),
            0,
        )
        .unwrap();
        dao::block_sender(store.conn(), acc, "spammer@bad.example").unwrap();

        dao::insert_messages(
            store.conn(),
            acc,
            inbox,
            &[
                NewMessage {
                    uid: 10,
                    message_id: Some("<inv@x>".into()),
                    subject: Some("Your Invoice".into()),
                    from: Some(vec![Addr {
                        name: None,
                        email: "billing@good.example".into(),
                    }]),
                    flags: vec![],
                    ..Default::default()
                },
                NewMessage {
                    uid: 11,
                    message_id: Some("<spam@x>".into()),
                    subject: Some("Win a prize".into()),
                    from: Some(vec![Addr {
                        name: None,
                        email: "SPAMMER@bad.example".into(),
                    }]),
                    flags: vec![],
                    ..Default::default()
                },
            ],
        )
        .unwrap();

        let id1 = dao::message_id_by_uid(store.conn(), inbox, 10)
            .unwrap()
            .unwrap();
        let id2 = dao::message_id_by_uid(store.conn(), inbox, 11)
            .unwrap()
            .unwrap();

        let applied = evaluate_new_messages(None, &store, acc, &[id1, id2]);
        assert_eq!(applied, 1);

        let (unread1, starred1): (i64, i64) = store
            .conn()
            .query_row(
                "SELECT unread, starred FROM messages WHERE id = ?1",
                [id1],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((unread1, starred1), (0, 1));

        let spam_folder: i64 = store
            .conn()
            .query_row("SELECT folder_id FROM messages WHERE id = ?1", [id2], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(spam_folder, trash);

        let audit = dao::audit_tail(store.conn(), 10).unwrap();
        assert!(audit.iter().any(|(_, _, _, act, _)| act == "rule_applied"));
        assert!(audit
            .iter()
            .any(|(_, _, _, act, _)| act == "blocked_sender_routed"));
    }
}
