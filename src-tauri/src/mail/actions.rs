//! User actions over the mail store (FR-30 keys e/u/s, FR-11 corrections):
//! every mutation goes to the server first when a transport is connected,
//! then mirrors locally, so flag reconciliation never fights the user.
//! Offline flag edits are intentionally rejected (v1 has no outbound queue);
//! reading/searching stay fully offline (FR-8).

use crate::mail::transport::MailTransport;
use crate::store::dao;
use crate::store::{queries, Store, StoreError};

#[derive(Debug, thiserror::Error)]
pub enum ActionError {
    #[error("offline — try again when the account is connected")]
    Offline,
    #[error("message not found")]
    NotFound,
    #[error("no archive folder on this account")]
    NoArchiveFolder,
    #[error("transport: {0}")]
    Transport(#[from] crate::mail::transport::TransportError),
    #[error("store: {0}")]
    Store(#[from] StoreError),
    #[error("db: {0}")]
    Db(#[from] rusqlite::Error),
}

fn address_of(store: &Store, message_id: i64) -> Result<queries::MessageAddress, ActionError> {
    queries::message_address(store.conn(), message_id)?.ok_or(ActionError::NotFound)
}

/// Marks one message read/unread: `UID STORE ±\Seen` then local mirror.
pub fn mark_read(
    t: &mut dyn MailTransport,
    store: &Store,
    message_id: i64,
    read: bool,
) -> Result<(), ActionError> {
    let addr = address_of(store, message_id)?;
    t.select(&addr.folder_name)?;
    if read {
        t.uid_store_add(&[addr.uid], &["\\Seen".into()])?;
    } else {
        t.uid_store_remove(&[addr.uid], &["\\Seen".into()])?;
    }
    queries::apply_server_flags(store.conn(), addr.folder_id, addr.uid, Some(read), None)?;
    Ok(())
}

/// Stars/unstars: `UID STORE ±\Flagged` then local mirror.
pub fn set_starred(
    t: &mut dyn MailTransport,
    store: &Store,
    message_id: i64,
    starred: bool,
) -> Result<(), ActionError> {
    let addr = address_of(store, message_id)?;
    t.select(&addr.folder_name)?;
    if starred {
        t.uid_store_add(&[addr.uid], &["\\Flagged".into()])?;
    } else {
        t.uid_store_remove(&[addr.uid], &["\\Flagged".into()])?;
    }
    queries::apply_server_flags(store.conn(), addr.folder_id, addr.uid, None, Some(starred))?;
    Ok(())
}

/// Where an archived message went (FR-14 Undo input): the server kept it,
/// so "undo" is a MOVE back into the origin folder. Round-trips the IPC
/// boundary (Serialize for the reply, Deserialize for the undo call).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ArchivedRef {
    pub account_id: i64,
    pub from_folder: String,
    pub to_folder: String,
    pub new_uid: u32,
}

/// Archives: `UID MOVE` to the account's archive folder (\Archive, falling
/// back to \All — Gmail has no \Archive; All Mail is its archive target),
/// then drops the local row. The message stays on the server; v1 does not
/// sync archive folders. Returns the undo reference for the caller.
pub fn archive(
    t: &mut dyn MailTransport,
    store: &Store,
    message_id: i64,
) -> Result<ArchivedRef, ActionError> {
    let addr = address_of(store, message_id)?;
    let folders = t.list_folders()?;
    let target = folders
        .iter()
        .find(|f| f.role == Some(crate::mail::transport::SpecialRole::Archive))
        .or_else(|| {
            folders
                .iter()
                .find(|f| f.role == Some(crate::mail::transport::SpecialRole::All))
        })
        .map(|f| f.name.clone())
        .ok_or(ActionError::NoArchiveFolder)?;
    t.select(&addr.folder_name)?;
    let new_uid = t.uid_move(&[addr.uid], &target)?;
    queries::delete_message_rows(store.conn(), &[message_id])?;
    Ok(ArchivedRef {
        account_id: addr.account_id,
        from_folder: addr.folder_name,
        to_folder: target,
        new_uid,
    })
}

/// Reverses one archive (FR-14 Undo AC): MOVE back from the archive folder
/// into the origin. The local row is not resurrected — the next inbox sync
/// re-fetches the message (fresh UIDs keep the cache honest).
pub fn restore_archived(
    t: &mut dyn MailTransport,
    from_folder: &str,
    uid: u32,
    to_folder: &str,
) -> Result<(), ActionError> {
    t.select(from_folder)?;
    t.uid_move(&[uid], to_folder)?;
    Ok(())
}

/// Moves one message to `target` folder on the server (`UID MOVE`), then mirrors
/// locally by switching `folder_id` to `target` if synced or dropping the row.
pub fn move_to_folder(
    t: &mut dyn MailTransport,
    store: &Store,
    message_id: i64,
    target_folder: &str,
) -> Result<(), ActionError> {
    let addr = address_of(store, message_id)?;
    if addr.folder_name == target_folder {
        return Ok(());
    }
    t.select(&addr.folder_name)?;
    let new_uid = t.uid_move(&[addr.uid], target_folder)?;
    let dest_folder_id: Option<i64> = store
        .conn()
        .query_row(
            "SELECT id FROM folders WHERE account_id = ?1 AND name = ?2 LIMIT 1",
            rusqlite::params![addr.account_id, target_folder],
            |r| r.get(0),
        )
        .ok();
    match dest_folder_id {
        Some(fid) if new_uid > 0 => {
            store.conn().execute(
                "UPDATE messages SET folder_id = ?2, uid = ?3, updated_at = ?4 WHERE id = ?1",
                rusqlite::params![message_id, fid, new_uid, dao::now_ms()],
            )?;
        }
        Some(fid) => {
            // Without COPYUID, avoid UID collisions in destination by dropping local row;
            // next sync brings it in cleanly under its real server UID, unless empty.
            let existing: i64 = store
                .conn()
                .query_row(
                    "SELECT COUNT(*) FROM messages WHERE folder_id = ?1 AND uid = ?2",
                    rusqlite::params![fid, addr.uid],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if existing == 0 {
                store.conn().execute(
                    "UPDATE messages SET folder_id = ?2, updated_at = ?3 WHERE id = ?1",
                    rusqlite::params![message_id, fid, dao::now_ms()],
                )?;
            } else {
                queries::delete_message_rows(store.conn(), &[message_id])?;
            }
        }
        None => {
            queries::delete_message_rows(store.conn(), &[message_id])?;
        }
    }
    Ok(())
}

/// Resolves a special-use role (`Trash` / `Junk` / `Archive`) via IMAP `LIST`
/// (with common fallback names for Trash/Junk) and moves `message_id` there.
pub fn move_to_role(
    t: &mut dyn MailTransport,
    store: &Store,
    message_id: i64,
    role: crate::mail::transport::SpecialRole,
) -> Result<(), ActionError> {
    use crate::mail::transport::SpecialRole;
    let folders = t.list_folders()?;
    let target = folders
        .iter()
        .find(|f| f.role == Some(role))
        .or_else(|| {
            if role == SpecialRole::Archive {
                folders.iter().find(|f| f.role == Some(SpecialRole::All))
            } else if role == SpecialRole::Trash {
                folders.iter().find(|f| {
                    matches!(
                        f.name.to_ascii_lowercase().as_str(),
                        "trash" | "deleted items" | "deleted messages" | "bin"
                    )
                })
            } else if role == SpecialRole::Junk {
                folders.iter().find(|f| {
                    matches!(
                        f.name.to_ascii_lowercase().as_str(),
                        "junk" | "spam" | "junk email"
                    )
                })
            } else {
                None
            }
        })
        .map(|f| f.name.clone())
        .ok_or(ActionError::NoArchiveFolder)?;
    move_to_folder(t, store, message_id, &target)
}

/// Moves a message between buckets and teaches the classifier (FR-11 AC:
/// a later similar message lands in the corrected bucket, D-013 overrides).
pub fn set_importance(store: &Store, message_id: i64, important: bool) -> Result<(), ActionError> {
    let addr = address_of(store, message_id)?;
    let value = if important { "important" } else { "other" };
    store.conn().execute(
        "UPDATE messages SET importance = ?2, updated_at = ?3 WHERE id = ?1",
        rusqlite::params![message_id, value, dao::now_ms()],
    )?;
    // Teach per-sender for future mail (the AC's "similar later message").
    if let Some(sender) = addr.sender_email.as_deref() {
        dao::set_classification_override(store.conn(), addr.account_id, sender, value)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::mock::{MockMailbox, MockMessage, MockTransport};
    use crate::mail::transport::{FolderInfo, SpecialRole};
    use crate::store::dao::{Addr, NewMessage};

    struct Fixture {
        _dir: tempfile::TempDir,
        store: Store,
        dek: String,
        transport: MockTransport,
    }

    fn fixture(name: &str) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let target = format!(
            "cracktivity.test.actions.{name}.{}.{}",
            std::process::id(),
            line!()
        );
        let store = Store::open(dir.path(), &target).unwrap();
        let account = dao::add_account(
            store.conn(),
            &dao::NewAccount {
                provider: "gmail",
                email: "me@example.com",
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
        let folder = dao::upsert_folder(
            store.conn(),
            account,
            "INBOX",
            Some("inbox"),
            &dao::FolderUpsert {
                uidvalidity: 1,
                uidnext: 2,
                highestmodseq: None,
            },
        )
        .unwrap()
        .unwrap();
        // Server and local rows share UID 1 so actions address both in step.
        let mut inbox = MockMailbox {
            name: "INBOX".into(),
            uidvalidity: 1,
            uidnext: 1,
            ..Default::default()
        };
        inbox.push(MockMessage {
            uid: 0,
            flags: vec![],
            headers: [
                ("subject".to_string(), "hello".to_string()),
                ("from".to_string(), "a@b.c".to_string()),
            ]
            .into_iter()
            .collect(),
            thrid: None,
            body: Default::default(),
            internaldate_ms: 1,
            size: 10,
        });
        dao::insert_messages(
            store.conn(),
            account,
            folder.id,
            &[NewMessage {
                uid: 1,
                thrid: Some("t1".into()),
                subject: Some("hello".into()),
                from: Some(vec![Addr {
                    name: None,
                    email: "a@b.c".into(),
                }]),
                to: Some(vec![Addr {
                    name: None,
                    email: "me@example.com".into(),
                }]),
                importance: Some("other".into()),
                ..Default::default()
            }],
        )
        .unwrap();
        let mut transport = MockTransport::new(inbox);
        transport.folders = vec![
            FolderInfo {
                name: "INBOX".into(),
                role: Some(SpecialRole::Inbox),
                subscribed: true,
            },
            FolderInfo {
                name: "[Gmail]/All Mail".into(),
                role: Some(SpecialRole::All),
                subscribed: true,
            },
        ];
        Fixture {
            _dir: dir,
            store,
            dek: target,
            transport,
        }
    }

    fn dek_cleanup(target: &str) {
        crate::platform::keyring::init();
        let _ = crate::platform::keyring::delete_secret(target);
    }

    fn first_message_id(store: &Store) -> i64 {
        store
            .conn()
            .query_row("SELECT id FROM messages LIMIT 1", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn mark_read_and_star_round_trip() {
        let mut f = fixture("flags");
        let id = first_message_id(&f.store);

        mark_read(&mut f.transport, &f.store, id, true).unwrap();
        assert!(
            !thread_msg(&f.store, id).0,
            "read message not unread locally"
        );
        assert!(
            f.transport.active_mailbox().messages[&1]
                .flags
                .contains(&"\\Seen".to_string()),
            "server saw \\Seen"
        );

        set_starred(&mut f.transport, &f.store, id, true).unwrap();
        assert!(thread_msg(&f.store, id).1);
        assert!(
            f.transport.active_mailbox().messages[&1]
                .flags
                .contains(&"\\Flagged".to_string()),
            "server saw \\Flagged"
        );

        mark_read(&mut f.transport, &f.store, id, false).unwrap();
        assert!(thread_msg(&f.store, id).0);
        dek_cleanup(&f.dek);
    }

    #[test]
    fn archive_moves_on_server_and_drops_local_row() {
        let mut f = fixture("archive");
        // The mock's uid_move needs the destination mailbox to exist.
        f.transport.mailboxes.push(MockMailbox {
            name: "[Gmail]/All Mail".into(),
            uidvalidity: 1,
            uidnext: 1,
            ..Default::default()
        });
        let id = first_message_id(&f.store);

        archive(&mut f.transport, &f.store, id).unwrap();
        assert!(thread_msg_opt(&f.store, id).is_none(), "local row dropped");
        assert!(
            f.transport.mailboxes[0].messages.is_empty(),
            "source mailbox empty"
        );
        assert_eq!(
            f.transport.mailboxes[1].messages.len(),
            1,
            "message landed in All Mail"
        );
        dek_cleanup(&f.dek);
    }

    #[test]
    fn archive_without_any_archive_folder_is_actionable() {
        let mut f = fixture("noarchive");
        f.transport
            .folders
            .retain(|fo| fo.role != Some(SpecialRole::All));
        let id = first_message_id(&f.store);
        let err = archive(&mut f.transport, &f.store, id).unwrap_err();
        assert!(matches!(err, ActionError::NoArchiveFolder), "got {err:?}");
        assert!(
            thread_msg_opt(&f.store, id).is_some(),
            "row untouched on failure"
        );
        dek_cleanup(&f.dek);
    }

    #[test]
    fn importance_correction_teaches_the_sender() {
        let f = fixture("correct");
        let id = first_message_id(&f.store);

        set_importance(&f.store, id, true).unwrap();
        assert_eq!(thread_importance(&f.store, id), "important");

        let overrides = dao::classification_overrides(f.store.conn(), 1).unwrap();
        assert_eq!(
            overrides.get("a@b.c").map(String::as_str),
            Some("important")
        );
        dek_cleanup(&f.dek);
    }

    fn thread_msg(store: &Store, id: i64) -> (bool, bool) {
        store
            .conn()
            .query_row(
                "SELECT unread, starred FROM messages WHERE id = ?1",
                [id],
                |r| Ok((r.get::<_, i64>(0)? != 0, r.get::<_, i64>(1)? != 0)),
            )
            .unwrap()
    }

    fn thread_msg_opt(store: &Store, id: i64) -> Option<i64> {
        store
            .conn()
            .query_row("SELECT id FROM messages WHERE id = ?1", [id], |r| r.get(0))
            .ok()
    }

    fn thread_importance(store: &Store, id: i64) -> String {
        store
            .conn()
            .query_row("SELECT importance FROM messages WHERE id = ?1", [id], |r| {
                r.get::<_, Option<String>>(0)
            })
            .unwrap()
            .unwrap()
    }

    #[test]
    fn move_to_role_trash_moves_server_and_clears_inbox() {
        let mut f = fixture("trash");
        let msg_id: i64 = f
            .store
            .conn()
            .query_row("SELECT id FROM messages LIMIT 1", [], |r| r.get(0))
            .unwrap();
        f.transport.folders.push(FolderInfo {
            name: "Trash".into(),
            role: Some(SpecialRole::Trash),
            subscribed: true,
        });
        f.transport.mailboxes.push(MockMailbox {
            name: "Trash".into(),
            uidvalidity: 1,
            uidnext: 1,
            ..Default::default()
        });
        move_to_role(&mut f.transport, &f.store, msg_id, SpecialRole::Trash).unwrap();
        assert!(thread_msg_opt(&f.store, msg_id).is_none());
        assert_eq!(f.transport.mailboxes[0].messages.len(), 0);
        assert_eq!(f.transport.mailboxes[1].messages.len(), 1);
    }
}
