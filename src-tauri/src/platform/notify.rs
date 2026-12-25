//! Windows native toast notifications (Phase 11 F-2) using
//! `tauri-winrt-notification` (`POWERSHELL_APP_ID` in dev, `com.cracktivity.app`
//! in NSIS-installed release builds where AUMID is stamped on the Start Menu .lnk).

use std::collections::HashSet;
use std::sync::mpsc;

use rusqlite::Connection;
use tauri::{AppHandle, Emitter, Manager};

use crate::app::{DriverMsg, MessageAction};
use crate::store::dao;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyPrivacy {
    Full,
    SenderOnly,
    CountOnly,
}

impl NotifyPrivacy {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "sender_only" => Self::SenderOnly,
            "count_only" => Self::CountOnly,
            _ => Self::Full,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NotifyMailItem {
    pub message_id: i64,
    pub thrid: String,
    pub sender_name: String,
    pub sender_email: String,
    pub subject: String,
    pub snippet: String,
    pub important: bool,
    pub thread_muted: bool,
}

#[derive(Debug, Clone)]
pub struct NotificationPolicy {
    pub enabled: bool,
    pub sound: bool,
    pub quiet_enabled: bool,
    pub quiet_start_min: u16,
    pub quiet_end_min: u16,
    pub account_mode: String,
    pub vip_senders: HashSet<String>,
    pub privacy: NotifyPrivacy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastPayload {
    pub title: String,
    pub line1: String,
    pub line2: Option<String>,
    /// Present only when toast represents a single thread/message.
    pub single_target: Option<(i64, String)>,
}

/// Parses `"HH:MM"` (24h) into minutes past midnight `[0..1439]`.
pub fn parse_hhmm(raw: &str) -> Option<u16> {
    let (h_str, m_str) = raw.trim().split_once(':')?;
    let h: u16 = h_str.trim().parse().ok()?;
    let m: u16 = m_str.trim().parse().ok()?;
    if h >= 24 || m >= 60 {
        return None;
    }
    Some(h * 60 + m)
}

pub fn in_quiet_hours(now_min: u16, start_min: u16, end_min: u16) -> bool {
    if start_min == end_min {
        return false;
    }
    if start_min < end_min {
        now_min >= start_min && now_min < end_min
    } else {
        // Overnight window e.g. 22:00 -> 07:00
        now_min >= start_min || now_min < end_min
    }
}

pub fn should_notify(policy: &NotificationPolicy, item: &NotifyMailItem, now_min: u16) -> bool {
    if !policy.enabled {
        return false;
    }
    if policy.quiet_enabled && in_quiet_hours(now_min, policy.quiet_start_min, policy.quiet_end_min)
    {
        return false;
    }
    if item.thread_muted || policy.account_mode == "muted" {
        return false;
    }
    if policy.account_mode == "important" {
        let is_vip = policy
            .vip_senders
            .contains(&item.sender_email.to_ascii_lowercase());
        return item.important || is_vip;
    }
    true
}

pub fn build_toast_payload(
    items: &[NotifyMailItem],
    privacy: NotifyPrivacy,
) -> Option<ToastPayload> {
    if items.is_empty() {
        return None;
    }
    if items.len() > 3 {
        let count = items.len();
        let title = match privacy {
            NotifyPrivacy::CountOnly => "New mail".to_string(),
            _ => format!("{count} new emails"),
        };
        let line1 = match privacy {
            NotifyPrivacy::CountOnly => "You have new unread messages".to_string(),
            _ => {
                let mut senders: Vec<&str> = Vec::new();
                for it in items {
                    let s = if it.sender_name.is_empty() {
                        it.sender_email.as_str()
                    } else {
                        it.sender_name.as_str()
                    };
                    if !s.is_empty() && !senders.contains(&s) {
                        senders.push(s);
                    }
                    if senders.len() >= 3 {
                        break;
                    }
                }
                if senders.is_empty() {
                    format!("{count} unread messages arrived")
                } else {
                    format!("From {}", senders.join(", "))
                }
            }
        };
        return Some(ToastPayload {
            title,
            line1,
            line2: None,
            single_target: None,
        });
    }

    let first = &items[0];
    let sender = if first.sender_name.is_empty() {
        first.sender_email.clone()
    } else {
        first.sender_name.clone()
    };
    let subject = if first.subject.trim().is_empty() {
        "(no subject)".to_string()
    } else {
        first.subject.clone()
    };
    let payload = match privacy {
        NotifyPrivacy::CountOnly => ToastPayload {
            title: if items.len() == 1 {
                "New mail".to_string()
            } else {
                format!("{} new emails", items.len())
            },
            line1: "Open cracktivity to read".to_string(),
            line2: None,
            single_target: Some((first.message_id, first.thrid.clone())),
        },
        NotifyPrivacy::SenderOnly => ToastPayload {
            title: sender,
            line1: subject,
            line2: None,
            single_target: if items.len() == 1 {
                Some((first.message_id, first.thrid.clone()))
            } else {
                None
            },
        },
        NotifyPrivacy::Full => ToastPayload {
            title: sender,
            line1: subject,
            line2: (!first.snippet.trim().is_empty()).then(|| first.snippet.clone()),
            single_target: if items.len() == 1 {
                Some((first.message_id, first.thrid.clone()))
            } else {
                None
            },
        },
    };
    Some(payload)
}

fn load_policy(conn: &Connection, account_id: i64) -> NotificationPolicy {
    let get_bool = |k: &str, default: bool| -> bool {
        dao::get_setting(conn, k)
            .ok()
            .flatten()
            .and_then(|v| v.as_bool())
            .unwrap_or(default)
    };
    let get_str = |k: &str, default: &str| -> String {
        dao::get_setting(conn, k)
            .ok()
            .flatten()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_else(|| default.to_string())
    };
    let account_mode: String = conn
        .query_row(
            "SELECT COALESCE(notify_mode, 'all') FROM accounts WHERE id = ?1",
            [account_id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| "all".to_string());
    let vip_raw = get_str("notifications.vip_senders", "");
    let vip_senders: HashSet<String> = vip_raw
        .split([',', ';', '\n'])
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    NotificationPolicy {
        enabled: get_bool("notifications.enabled", true),
        sound: get_bool("notifications.sound", true),
        quiet_enabled: get_bool("notifications.quiet_enabled", false),
        quiet_start_min: parse_hhmm(&get_str("notifications.quiet_start", "22:00"))
            .unwrap_or(22 * 60),
        quiet_end_min: parse_hhmm(&get_str("notifications.quiet_end", "07:00")).unwrap_or(7 * 60),
        account_mode,
        vip_senders,
        privacy: NotifyPrivacy::parse(&get_str("notifications.privacy", "full")),
    }
}

fn local_minutes_now() -> u16 {
    let dt = chrono::Local::now();
    use chrono::Timelike;
    (dt.hour() * 60 + dt.minute()) as u16
}

pub fn notify_new_inbox(
    app: &AppHandle,
    conn: &Connection,
    driver_tx: &mpsc::Sender<DriverMsg>,
    account_id: i64,
    message_ids: &[i64],
) {
    if message_ids.is_empty() {
        return;
    }
    let policy = load_policy(conn, account_id);
    if !policy.enabled || policy.account_mode == "muted" {
        return;
    }
    let now_min = local_minutes_now();

    let mut items = Vec::new();
    for &id in message_ids {
        let row: Option<NotifyMailItem> = conn
            .query_row(
                "SELECT m.id, COALESCE(m.thrid, ''), m.from_json,
                        COALESCE(m.subject, ''), COALESCE(m.snippet, ''),
                        COALESCE(m.importance, 'other'),
                        EXISTS(SELECT 1 FROM thread_state ts
                               WHERE ts.account_id = m.account_id
                                 AND ts.thrid = m.thrid AND ts.muted = 1)
                 FROM messages m WHERE m.id = ?1",
                [id],
                |r| {
                    let from_raw: Option<String> = r.get(2)?;
                    let first_from = from_raw
                        .and_then(|j| serde_json::from_str::<Vec<dao::Addr>>(&j).ok())
                        .and_then(|v| v.into_iter().next());
                    Ok(NotifyMailItem {
                        message_id: r.get(0)?,
                        thrid: r.get(1)?,
                        sender_name: first_from
                            .as_ref()
                            .and_then(|a| a.name.clone())
                            .unwrap_or_default(),
                        sender_email: first_from.map(|a| a.email).unwrap_or_default(),
                        subject: r.get(3)?,
                        snippet: r.get(4)?,
                        important: r.get::<_, String>(5)? == "important",
                        thread_muted: r.get::<_, i64>(6)? != 0,
                    })
                },
            )
            .ok();
        if let Some(item) = row {
            if should_notify(&policy, &item, now_min) {
                items.push(item);
            }
        }
    }

    if let Some(payload) = build_toast_payload(&items, policy.privacy) {
        show_windows_toast(app, Some(driver_tx.clone()), &payload, policy.sound);
    }
}

#[allow(dead_code)]
pub fn show_simple_toast(app: &AppHandle, title: &str, line1: &str, thrid: Option<String>) {
    let payload = ToastPayload {
        title: title.to_string(),
        line1: line1.to_string(),
        line2: None,
        single_target: thrid.map(|t| (0, t)),
    };
    show_windows_toast(app, None, &payload, true);
}

pub fn send_test_notification(app: &AppHandle) -> Result<(), String> {
    let payload = ToastPayload {
        title: "cracktivity".to_string(),
        line1: "Desktop notifications are active".to_string(),
        line2: Some("Important mail alerts will appear here.".to_string()),
        single_target: None,
    };
    #[cfg(target_os = "windows")]
    {
        dispatch_toast_winrt(app, None, &payload, true).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, payload);
        Ok(())
    }
}

fn show_windows_toast(
    app: &AppHandle,
    driver_tx: Option<mpsc::Sender<DriverMsg>>,
    payload: &ToastPayload,
    sound: bool,
) {
    #[cfg(target_os = "windows")]
    {
        if let Err(e) = dispatch_toast_winrt(app, driver_tx, payload, sound) {
            crate::platform::applog::record("warn", format!("toast display skipped: {e}"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, driver_tx, payload, sound);
    }
}

#[cfg(target_os = "windows")]
fn dispatch_toast_winrt(
    app: &AppHandle,
    driver_tx: Option<mpsc::Sender<DriverMsg>>,
    payload: &ToastPayload,
    sound: bool,
) -> tauri_winrt_notification::Result<()> {
    use tauri_winrt_notification::{Sound, Toast};

    let app_id = if cfg!(debug_assertions) {
        Toast::POWERSHELL_APP_ID
    } else {
        "com.cracktivity.app"
    };
    let mut toast = Toast::new(app_id)
        .title(&payload.title)
        .text1(&payload.line1);
    if let Some(ref line2) = payload.line2 {
        toast = toast.text2(line2);
    }
    toast = toast.sound(sound.then_some(Sound::Mail));

    let single_msg_id = payload
        .single_target
        .as_ref()
        .map(|(id, _)| *id)
        .filter(|id| *id > 0);
    let target_thrid = payload
        .single_target
        .as_ref()
        .map(|(_, t)| t.clone())
        .filter(|t| !t.is_empty());

    if single_msg_id.is_some() && driver_tx.is_some() {
        toast = toast
            .add_button("Archive", "archive")
            .add_button("Mark read", "mark_read");
    }

    let app_clone = app.clone();
    toast = toast.on_activated(move |action| {
        match action.as_deref() {
            Some("archive") => {
                if let (Some(tx), Some(msg_id)) = (&driver_tx, single_msg_id) {
                    let _ = tx.send(DriverMsg::Action(MessageAction::Archive {
                        message_id: msg_id,
                    }));
                }
            }
            Some("mark_read") => {
                if let (Some(tx), Some(msg_id)) = (&driver_tx, single_msg_id) {
                    let _ = tx.send(DriverMsg::Action(MessageAction::MarkRead {
                        message_id: msg_id,
                        read: true,
                    }));
                }
            }
            _ => {
                if let Some(win) = app_clone.get_webview_window("main") {
                    let _ = win.unminimize();
                    let _ = win.show();
                    let _ = win.set_focus();
                }
                if let Some(ref thrid) = target_thrid {
                    let _ = app_clone.emit("open-thread", thrid.clone());
                }
            }
        }
        Ok(())
    });

    toast.show()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(important: bool, muted: bool) -> NotifyMailItem {
        NotifyMailItem {
            message_id: 10,
            thrid: "t-1".into(),
            sender_name: "Ava".into(),
            sender_email: "ava@example.com".into(),
            subject: "Q4 Review".into(),
            snippet: "Please take a look".into(),
            important,
            thread_muted: muted,
        }
    }

    #[test]
    fn notification_policy_filters_quiet_hours_and_muted() {
        let mut policy = NotificationPolicy {
            enabled: true,
            sound: true,
            quiet_enabled: true,
            quiet_start_min: 22 * 60,
            quiet_end_min: 7 * 60,
            account_mode: "important".into(),
            vip_senders: ["vip@example.com".to_string()].into_iter().collect(),
            privacy: NotifyPrivacy::Full,
        };
        assert!(!should_notify(&policy, &sample_item(true, false), 23 * 60));
        assert!(!should_notify(&policy, &sample_item(true, false), 6 * 60));
        assert!(should_notify(&policy, &sample_item(true, false), 12 * 60));
        // Non-important rejected in "important" mode unless sender is VIP
        assert!(!should_notify(&policy, &sample_item(false, false), 12 * 60));
        let mut vip = sample_item(false, false);
        vip.sender_email = "VIP@example.com".into();
        assert!(should_notify(&policy, &vip, 12 * 60));
        // Thread muted always suppressed
        assert!(!should_notify(&policy, &sample_item(true, true), 12 * 60));
        // Account muted suppressed
        policy.account_mode = "muted".into();
        assert!(!should_notify(&policy, &sample_item(true, false), 12 * 60));
    }

    #[test]
    fn notification_privacy_modes_and_batching() {
        let item = sample_item(true, false);
        let full = build_toast_payload(std::slice::from_ref(&item), NotifyPrivacy::Full).unwrap();
        assert_eq!(full.title, "Ava");
        assert_eq!(full.line1, "Q4 Review");
        assert_eq!(full.line2.as_deref(), Some("Please take a look"));
        assert_eq!(full.single_target, Some((10, "t-1".into())));

        let sender_only =
            build_toast_payload(std::slice::from_ref(&item), NotifyPrivacy::SenderOnly).unwrap();
        assert_eq!(sender_only.line2, None);

        let count_only =
            build_toast_payload(std::slice::from_ref(&item), NotifyPrivacy::CountOnly).unwrap();
        assert_eq!(count_only.title, "New mail");
        assert!(!count_only.line1.contains("Q4 Review"));

        let batch = vec![item.clone(), item.clone(), item.clone(), item];
        let summary = build_toast_payload(&batch, NotifyPrivacy::Full).unwrap();
        assert_eq!(summary.title, "4 new emails");
        assert_eq!(summary.single_target, None);
    }
}
