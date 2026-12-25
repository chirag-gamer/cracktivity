//! 1-second background scheduler for Undo Send queued drafts (G-1). Runs over
//! its own SQLCipher WAL handle so foreground queries never stall behind
//! scheduled dispatches.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Duration;

use tauri::{AppHandle, Emitter};

use crate::app::DriverMsg;
use crate::store::{dao, Store};

pub struct SchedulerHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SchedulerHandle {
    pub fn spawn(profile_dir: PathBuf, driver_tx: mpsc::Sender<DriverMsg>, app: AppHandle) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("cracktivity-scheduler".into())
            .spawn(move || {
                let Ok(store) = Store::open(&profile_dir, crate::store::dek::DEFAULT_DEK_TARGET)
                else {
                    crate::platform::applog::record("error", "scheduler could not open store");
                    return;
                };
                // On startup, surface any leftover queued drafts immediately with toast note.
                run_tick(&store, &driver_tx, Some(&app), true);
                while !stop_flag.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(1));
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    run_tick(&store, &driver_tx, Some(&app), false);
                }
            })
            .ok();
        Self { stop, thread }
    }
}

impl Drop for SchedulerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.thread.take();
    }
}

pub fn run_tick(
    store: &Store,
    driver_tx: &mpsc::Sender<DriverMsg>,
    app: Option<&AppHandle>,
    on_startup: bool,
) {
    let _ = process_due_sends(store, driver_tx, app, on_startup);
    let _ = process_due_snoozes(store, app);
}

/// Resurfaces threads whose local snooze deadline has passed, marks them unread,
/// and emits a toast + `store-changed` refresh.
pub fn process_due_snoozes(store: &Store, app: Option<&AppHandle>) -> usize {
    let now = dao::now_ms();
    let due = match dao::claim_due_snoozes(store.conn(), now) {
        Ok(rows) => rows,
        Err(_) => return 0,
    };
    let count = due.len();
    if count > 0 {
        if let Some(app) = app {
            for (_account_id, thrid, subject) in due {
                let label = if subject.trim().is_empty() {
                    "Snoozed email returned".to_string()
                } else {
                    format!("Snoozed thread back: {subject}")
                };
                let _ = app.emit(
                    "toast",
                    serde_json::json!({ "kind": "snooze", "thrid": thrid, "message": label }),
                );
            }
            let _ = app.emit("store-changed", ());
        }
    }
    count
}

pub fn process_due_sends(
    store: &Store,
    driver_tx: &mpsc::Sender<DriverMsg>,
    app: Option<&AppHandle>,
    on_startup: bool,
) -> usize {
    let now = dao::now_ms();
    let due_ids = match dao::claim_due_sends(store.conn(), now) {
        Ok(ids) => ids,
        Err(_) => return 0,
    };
    let mut sent = 0usize;
    for draft_id in due_ids {
        let target_label = dao::draft_by_id(store.conn(), draft_id)
            .ok()
            .flatten()
            .map(|d| {
                d.to.first()
                    .map(|a| a.email.clone())
                    .unwrap_or_else(|| d.subject.unwrap_or_else(|| "recipient".into()))
            })
            .unwrap_or_else(|| "recipient".into());
        let (reply_tx, reply_rx) = mpsc::channel();
        if driver_tx
            .send(DriverMsg::SendDraft {
                draft_id,
                reply: reply_tx,
            })
            .is_err()
        {
            let _ = dao::set_draft_status(store.conn(), draft_id, "failed", Some("driver stopped"));
            continue;
        }
        match reply_rx.recv_timeout(Duration::from_secs(120)) {
            Ok(Ok(())) => {
                sent += 1;
                if let Some(app) = app {
                    let msg = if on_startup {
                        format!("Sent queued email to {target_label}")
                    } else {
                        format!("Sent to {target_label}")
                    };
                    let _ = app.emit(
                        "toast",
                        serde_json::json!({ "kind": "sent", "draft_id": draft_id, "message": msg }),
                    );
                    let _ = app.emit("store-changed", ());
                }
            }
            Ok(Err(e)) => {
                let _ = dao::set_draft_status(store.conn(), draft_id, "failed", Some(&e));
                if let Some(app) = app {
                    let _ = app.emit(
                        "toast",
                        serde_json::json!({ "kind": "error", "draft_id": draft_id, "message": format!("Send failed: {e}") }),
                    );
                    let _ = app.emit("store-changed", ());
                }
            }
            Err(_) => {
                let _ =
                    dao::set_draft_status(store.conn(), draft_id, "failed", Some("send timeout"));
            }
        }
    }
    sent
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::dao::{Addr, NewAccount, NewDraft};

    #[test]
    fn undo_send_cancel_stops_delivery_and_due_sends_once() {
        let dir = tempfile::tempdir().unwrap();
        let dek = format!("cracktivity.test.sched.{}.{}", std::process::id(), line!());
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

        let to = vec![Addr {
            name: None,
            email: "to@example.com".into(),
        }];
        let d1 = dao::add_draft(
            store.conn(),
            &NewDraft {
                account_id: acc,
                thread_id: None,
                to: &to,
                cc: &[],
                subject: "Canceled",
                body_text: "hello",
                in_reply_to: None,
            },
        )
        .unwrap();
        dao::queue_draft_send(store.conn(), d1, dao::now_ms() - 10).unwrap();
        assert!(dao::cancel_draft_send(store.conn(), d1).unwrap());
        assert_eq!(dao::pending_queued_count(store.conn()), 0);
        // Already-canceled draft will NOT be claimed
        assert!(dao::claim_due_sends(store.conn(), dao::now_ms())
            .unwrap()
            .is_empty());

        let d2 = dao::add_draft(
            store.conn(),
            &NewDraft {
                account_id: acc,
                thread_id: None,
                to: &to,
                cc: &[],
                subject: "Due",
                body_text: "hi",
                in_reply_to: None,
            },
        )
        .unwrap();
        dao::queue_draft_send(store.conn(), d2, dao::now_ms() - 10).unwrap();
        let (tx, rx) = mpsc::channel();
        let responder = std::thread::spawn(move || {
            if let Ok(DriverMsg::SendDraft { reply, .. }) = rx.recv() {
                let _ = reply.send(Ok(()));
            }
        });
        assert_eq!(process_due_sends(&store, &tx, None, false), 1);
        // Second pass never sends again
        assert_eq!(process_due_sends(&store, &tx, None, false), 0);
        // Cancel after claim returns false
        assert!(!dao::cancel_draft_send(store.conn(), d2).unwrap());
        let _ = responder.join();
    }

    #[test]
    fn snooze_scheduler_resurfaces_due_threads_and_clears_snooze() {
        let dir = tempfile::tempdir().unwrap();
        let dek = format!(
            "cracktivity.test.sched.sn.{}.{}",
            std::process::id(),
            line!()
        );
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
        let inbox = dao::upsert_folder(
            store.conn(),
            acc,
            "INBOX",
            Some("inbox"),
            &dao::FolderUpsert {
                uidvalidity: 1,
                uidnext: 100,
                highestmodseq: None,
            },
        )
        .unwrap()
        .unwrap()
        .id;
        dao::insert_messages(
            store.conn(),
            acc,
            inbox,
            &[dao::NewMessage {
                uid: 1,
                message_id: Some("<s1@x>".into()),
                thrid: Some("t-sn".into()),
                subject: Some("Follow up Monday".into()),
                flags: vec!["\\Seen".into()],
                ..Default::default()
            }],
        )
        .unwrap();

        let now = dao::now_ms();
        dao::set_snooze(store.conn(), "t-sn", now - 100, true).unwrap();
        assert_eq!(process_due_snoozes(&store, None), 1);
        // Second tick is idempotent.
        assert_eq!(process_due_snoozes(&store, None), 0);

        let (snoozed_until, resurfaced_at): (Option<i64>, Option<i64>) = store
            .conn()
            .query_row(
                "SELECT snoozed_until, resurfaced_at FROM thread_state WHERE thrid = 't-sn'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(snoozed_until.is_none());
        assert!(resurfaced_at.is_some());
    }
}
