//! Second-connection IMAP IDLE push watcher (spec §4.4, Phase 11 B-8).
//! Uses `io-imap`'s `watch_mailbox` stream on a dedicated socket so IDLE never
//! collides with foreground sync, flag updates, or on-demand body fetches.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use io_imap::client::ImapMailboxWatchStreamOptions;
use io_imap::types::mailbox::Mailbox;
use io_imap::types::response::Capability;

use crate::app::{build_imap_creds, AccountRow, DriverMsg};
use crate::mail::imap::connect_client;

const IDLE_DEBOUNCE: Duration = Duration::from_secs(2);
const IDLE_REISSUE_TIMEOUT: Duration = Duration::from_secs(25 * 60);
const SHUTDOWN_POLL: Duration = Duration::from_secs(1);

/// Coalesces rapid IMAP IDLE bursts (multiple arriving messages or flag writes)
/// into a single `SyncNow` trigger once 2 seconds pass cleanly.
#[derive(Debug, Default)]
pub struct IdleDebouncer {
    pending_since: Option<Instant>,
}

impl IdleDebouncer {
    pub fn note_event(&mut self, now: Instant) {
        self.pending_since = Some(now);
    }

    pub fn poll_due(&mut self, now: Instant) -> bool {
        if let Some(last) = self.pending_since {
            if now.duration_since(last) >= IDLE_DEBOUNCE {
                self.pending_since = None;
                return true;
            }
        }
        false
    }
}

pub fn next_idle_backoff(attempt: u32) -> Duration {
    match attempt {
        0 => Duration::from_secs(5),
        1 => Duration::from_secs(15),
        2 => Duration::from_secs(30),
        _ => Duration::from_secs(60),
    }
}

pub struct IdleHandle {
    account_id: i64,
    stop: Arc<AtomicBool>,
    active_set: Arc<Mutex<HashSet<i64>>>,
    thread: Option<JoinHandle<()>>,
}

impl IdleHandle {
    pub(crate) fn spawn(
        account: AccountRow,
        tx: mpsc::Sender<DriverMsg>,
        active_set: Arc<Mutex<HashSet<i64>>>,
    ) -> Self {
        let account_id = account.id;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        let active_clone = active_set.clone();

        let thread = std::thread::Builder::new()
            .name(format!("imap-idle-{account_id}"))
            .spawn(move || {
                idle_worker(account, tx, stop_flag, active_clone);
            })
            .ok();

        Self {
            account_id,
            stop,
            active_set,
            thread,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn shutdown(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut set) = self.active_set.lock() {
            set.remove(&self.account_id);
        }
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for IdleHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut set) = self.active_set.lock() {
            set.remove(&self.account_id);
        }
        // Detach on drop to avoid stalling shutdown if a socket is mid-backoff.
        let _ = self.thread.take();
    }
}

fn interruptible_sleep(stop: &AtomicBool, dur: Duration) {
    let deadline = Instant::now() + dur;
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(250)));
    }
}

fn set_active(set: &Arc<Mutex<HashSet<i64>>>, account_id: i64, on: bool) {
    if let Ok(mut g) = set.lock() {
        if on {
            g.insert(account_id);
        } else {
            g.remove(&account_id);
        }
    }
}

fn idle_worker(
    account: AccountRow,
    tx: mpsc::Sender<DriverMsg>,
    stop: Arc<AtomicBool>,
    active_set: Arc<Mutex<HashSet<i64>>>,
) {
    let mut attempt: u32 = 0;
    while !stop.load(Ordering::Relaxed) {
        let (url, auth) = match build_imap_creds(&account) {
            Ok(pair) => pair,
            Err((_, msg)) => {
                set_active(&active_set, account.id, false);
                crate::platform::applog::record(
                    "warn",
                    format!("IDLE skipped for {}: {msg}", account.email),
                );
                interruptible_sleep(&stop, Duration::from_secs(60));
                continue;
            }
        };

        let (client, caps) = match connect_client(&url, auth) {
            Ok(res) => res,
            Err(e) => {
                set_active(&active_set, account.id, false);
                crate::platform::applog::record(
                    "warn",
                    format!("IDLE connect failed for {}: {e}", account.email),
                );
                interruptible_sleep(&stop, next_idle_backoff(attempt));
                attempt = attempt.saturating_add(1);
                continue;
            }
        };

        let supports_idle = caps.iter().any(|c| matches!(c, Capability::Idle));
        if !supports_idle {
            set_active(&active_set, account.id, false);
            crate::platform::applog::record(
                "info",
                format!(
                    "IDLE unsupported by {} — keeping 60s poll cadence",
                    account.email
                ),
            );
            return;
        }

        let opts = ImapMailboxWatchStreamOptions {
            shutdown_poll: SHUTDOWN_POLL,
            idle_timeout: Some(IDLE_REISSUE_TIMEOUT),
            poll: None,
        };
        let stream = match client.watch_mailbox(Mailbox::Inbox, &caps, opts) {
            Ok(s) => s,
            Err(e) => {
                set_active(&active_set, account.id, false);
                crate::platform::applog::record(
                    "warn",
                    format!("IDLE watch start failed for {}: {e}", account.email),
                );
                interruptible_sleep(&stop, next_idle_backoff(attempt));
                attempt = attempt.saturating_add(1);
                continue;
            }
        };

        attempt = 0;
        set_active(&active_set, account.id, true);
        let mut debouncer = IdleDebouncer::default();

        loop {
            if stop.load(Ordering::Relaxed) {
                let _ = stream.close();
                set_active(&active_set, account.id, false);
                return;
            }
            match stream.recv_timeout(Duration::from_millis(500)) {
                Ok(Ok(_ev)) => {
                    debouncer.note_event(Instant::now());
                }
                Ok(Err(e)) => {
                    crate::platform::applog::record(
                        "warn",
                        format!("IDLE watch ended for {}: {e}", account.email),
                    );
                    let _ = stream.close();
                    set_active(&active_set, account.id, false);
                    break;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = stream.close();
                    set_active(&active_set, account.id, false);
                    break;
                }
            }
            if debouncer.poll_due(Instant::now()) {
                let _ = tx.send(DriverMsg::SyncNow(account.id));
            }
        }
        interruptible_sleep(&stop, next_idle_backoff(attempt));
        attempt = attempt.saturating_add(1);
    }
    set_active(&active_set, account.id, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_debouncer_coalesces_burst_into_single_sync() {
        let t0 = Instant::now();
        let mut d = IdleDebouncer::default();
        assert!(!d.poll_due(t0));
        d.note_event(t0);
        assert!(!d.poll_due(t0 + Duration::from_millis(900)));
        // Burst event pushes the quiet window forward.
        d.note_event(t0 + Duration::from_millis(1200));
        assert!(!d.poll_due(t0 + Duration::from_millis(2500)));
        assert!(d.poll_due(t0 + Duration::from_millis(3200)));
        // Fires once per burst until another event arrives.
        assert!(!d.poll_due(t0 + Duration::from_secs(10)));
    }

    #[test]
    fn idle_backoff_stays_bounded() {
        assert_eq!(next_idle_backoff(0), Duration::from_secs(5));
        assert_eq!(next_idle_backoff(3), Duration::from_secs(60));
        assert_eq!(next_idle_backoff(99), Duration::from_secs(60));
    }
}
