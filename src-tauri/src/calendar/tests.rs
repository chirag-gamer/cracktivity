use super::reply::{build_reply, organizer_of, partstat_for};
use super::*;
use crate::store::{dao, migrated_memory_conn};

fn ms(rfc3339: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(rfc3339)
        .unwrap()
        .timestamp_millis()
}

const NOW: &str = "2026-11-22T00:00:00Z";

const GOOGLE: &str = "BEGIN:VCALENDAR\r\nPRODID:-//Google Inc//Google Calendar 70.9054//EN\r\nVERSION:2.0\r\nCALSCALE:GREGORIAN\r\nMETHOD:REQUEST\r\nBEGIN:VTIMEZONE\r\nTZID:America/New_York\r\nBEGIN:STANDARD\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nTZNAME:EST\r\nDTSTART:19701101T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\r\nEND:STANDARD\r\nBEGIN:DAYLIGHT\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\nTZNAME:EDT\r\nDTSTART:19700308T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nDTSTART;TZID=America/New_York:20261201T100000\r\nDTEND;TZID=America/New_York:20261201T110000\r\nDTSTAMP:20261120T120000Z\r\nORGANIZER;CN=Ava Martin:mailto:ava@example.org\r\nUID:q4-roadmap@google.com\r\nATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;CN=me@example.com:mailto:me@example.com\r\nX-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\r\nDESCRIPTION:Join with Google Meet: https://meet.google.com/abc-defg-hij\r\nSEQUENCE:0\r\nSTATUS:CONFIRMED\r\nSUMMARY:Q4 roadmap review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

const OUTLOOK: &str = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nPRODID:Microsoft Exchange Server 2010\r\nVERSION:2.0\r\nBEGIN:VTIMEZONE\r\nTZID:Pacific Standard Time\r\nBEGIN:STANDARD\r\nDTSTART:16010101T020000\r\nTZOFFSETFROM:-0700\r\nTZOFFSETTO:-0800\r\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=1SU;BYMONTH=11\r\nEND:STANDARD\r\nBEGIN:DAYLIGHT\r\nDTSTART:16010101T020000\r\nTZOFFSETFROM:-0800\r\nTZOFFSETTO:-0700\r\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=2SU;BYMONTH=3\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nORGANIZER;CN=Sam Ortiz:mailto:sam@contoso.com\r\nATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE;CN=Me:mailto:me@example.com\r\nDESCRIPTION;LANGUAGE=en-US:Microsoft Teams meeting\\nJoin: https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0\r\nUID:040000008200E00074C5B7101A82E008000000\r\nSUMMARY;LANGUAGE=en-US:Customer call: Northwind\r\nDTSTART;TZID=Pacific Standard Time:20261203T090000\r\nDTEND;TZID=Pacific Standard Time:20261203T093000\r\nSEQUENCE:0\r\nLOCATION;LANGUAGE=en-US:Microsoft Teams Meeting\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

const ALL_DAY: &str = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:freeze@corp\r\nDTSTART;VALUE=DATE:20261205\r\nDTEND;VALUE=DATE:20261206\r\nSUMMARY:Release freeze\r\nORGANIZER:mailto:ava@example.org\r\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@example.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

const WEEKLY: &str = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:weekly@corp\r\nDTSTART:20261130T150000Z\r\nDTEND:20261130T153000Z\r\nRRULE:FREQ=WEEKLY;COUNT=4\r\nEXDATE:20261207T150000Z\r\nSUMMARY:Weekly sync\r\nORGANIZER:mailto:leo@example.org\r\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@example.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

fn cancel_of(uid: &str, seq: i64) -> String {
    format!("BEGIN:VCALENDAR\r\nMETHOD:CANCEL\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:20261130T150000Z\r\nSEQUENCE:{seq}\r\nSTATUS:CANCELLED\r\nSUMMARY:Weekly sync\r\nORGANIZER:mailto:leo@example.org\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
}

#[test]
fn google_invite_resolves_vtimezone_and_meet_link() {
    let ev = parse_invite(GOOGLE, ms(NOW));
    assert_eq!(ev.len(), 1);
    let e = &ev[0];
    assert_eq!(e.uid, "q4-roadmap@google.com");
    assert_eq!(e.method, "REQUEST");
    assert_eq!(e.start_ms, ms("2026-12-01T15:00:00Z")); // 10:00 EST
    assert_eq!(e.end_ms, Some(ms("2026-12-01T16:00:00Z")));
    assert_eq!(e.organizer.as_deref(), Some("ava@example.org"));
    assert_eq!(e.organizer_cn.as_deref(), Some("Ava Martin"));
    assert_eq!(
        e.join_url.as_deref(),
        Some("https://meet.google.com/abc-defg-hij")
    );
    assert!(!e.all_day);
    assert_eq!(e.recurrence_id, "");
}

#[test]
fn outlook_windows_tzid_resolves_and_teams_link_found() {
    let ev = parse_invite(OUTLOOK, ms(NOW));
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].start_ms, ms("2026-12-03T17:00:00Z")); // 09:00 PST
    assert!(ev[0]
        .join_url
        .as_deref()
        .unwrap()
        .starts_with("https://teams.microsoft.com/l/meetup-join/"));
}

#[test]
fn all_day_event_detected() {
    let ev = parse_invite(ALL_DAY, ms(NOW));
    assert_eq!(ev.len(), 1);
    assert!(ev[0].all_day);
}

#[test]
fn weekly_rrule_expands_minus_exdate() {
    let ev = parse_invite(WEEKLY, ms(NOW));
    let starts: Vec<i64> = ev.iter().map(|e| e.start_ms).collect();
    assert_eq!(
        starts,
        vec![
            ms("2026-11-30T15:00:00Z"),
            ms("2026-12-14T15:00:00Z"),
            ms("2026-12-21T15:00:00Z"),
        ]
    );
    assert!(ev.iter().all(|e| e.recurrence_id == e.start_ms.to_string()));
}

#[test]
fn meeting_url_check_is_exact_host() {
    assert!(is_meeting_url("https://zoom.us/j/123"));
    assert!(is_meeting_url("https://us02web.zoom.us/j/123"));
    assert!(!is_meeting_url("https://zoom.us.evil.example/j/123"));
    assert!(!is_meeting_url("http://meet.google.com/abc"));
}

fn seeded() -> (rusqlite::Connection, i64, i64) {
    let conn = migrated_memory_conn();
    let acc = dao::add_account(
        &conn,
        &dao::NewAccount {
            provider: "gmail",
            email: "me@example.com",
            display_name: None,
            auth_type: "app_password",
            credential_ref: "x",
            imap_host: None,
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
            uidnext: 10,
            highestmodseq: None,
        },
    )
    .unwrap();
    let folder = dao::folder_state_by_name(&conn, acc, "INBOX")
        .unwrap()
        .unwrap()
        .id;
    dao::insert_messages(
        &conn,
        acc,
        folder,
        &[dao::NewMessage {
            uid: 1,
            message_id: Some("<inv@x>".into()),
            subject: Some("Invitation".into()),
            ..Default::default()
        }],
    )
    .unwrap();
    let msg = dao::message_id_by_uid(&conn, folder, 1).unwrap().unwrap();
    (conn, acc, msg)
}

#[test]
fn ingest_stores_occurrences_and_cancel_marks_series() {
    let (conn, _acc, msg) = seeded();
    ingest_from_body(&conn, msg, &[WEEKLY.to_string()]).unwrap();
    let rows = list_events(
        &conn,
        ms("2026-11-01T00:00:00Z"),
        ms("2027-01-01T00:00:00Z"),
    )
    .unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r.recurring && r.can_rsvp));
    ingest_from_body(&conn, msg, &[cancel_of("weekly@corp", 1)]).unwrap();
    let rows = list_events(
        &conn,
        ms("2026-11-01T00:00:00Z"),
        ms("2027-01-01T00:00:00Z"),
    )
    .unwrap();
    assert!(rows.iter().all(|r| r.status == "CANCELLED"), "{rows:?}");
}

#[test]
fn higher_sequence_replaces_and_stale_update_is_ignored() {
    let (conn, _acc, msg) = seeded();
    let v1 = GOOGLE.to_string();
    let v2 = GOOGLE
        .replace("SEQUENCE:0", "SEQUENCE:2")
        .replace("20261201T100000", "20261201T130000")
        .replace("20261201T110000", "20261201T140000");
    ingest_from_body(&conn, msg, &[v2]).unwrap();
    ingest_from_body(&conn, msg, &[v1]).unwrap(); // late, older
    let rows = list_events(
        &conn,
        ms("2026-11-01T00:00:00Z"),
        ms("2027-01-01T00:00:00Z"),
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].start_ms, ms("2026-12-01T18:00:00Z"));
}

#[test]
fn rsvp_partstat_survives_reingest() {
    let (conn, acc, msg) = seeded();
    ingest_from_body(&conn, msg, &[GOOGLE.to_string()]).unwrap();
    set_my_partstat(&conn, acc, "q4-roadmap@google.com", "TENTATIVE").unwrap();
    ingest_from_body(&conn, msg, &[GOOGLE.to_string()]).unwrap();
    let rows = events_for_message(&conn, msg).unwrap();
    assert_eq!(rows[0].my_partstat.as_deref(), Some("TENTATIVE"));
}

#[test]
fn reply_contains_required_properties_and_vtimezone() {
    let r = build_reply(
        GOOGLE,
        "q4-roadmap@google.com",
        "me@example.com",
        "TENTATIVE",
        "20261122T100000Z",
    )
    .unwrap();
    for needle in [
        "METHOD:REPLY",
        "UID:q4-roadmap@google.com",
        "SEQUENCE:0",
        "ORGANIZER;CN=Ava Martin:mailto:ava@example.org",
        "DTSTAMP:20261122T100000Z",
        "ATTENDEE;PARTSTAT=TENTATIVE",
        "mailto:me@example.com",
        "BEGIN:VTIMEZONE",
        "DTSTART;TZID=America/New_York:20261201T100000",
    ] {
        assert!(r.contains(needle), "missing {needle}:\n{r}");
    }
    assert!(!r.contains("X-GOOGLE-CONFERENCE"));
    assert!(r.lines().all(|l| l.len() <= 76), "folded at 75 octets");
    assert_eq!(
        organizer_of(GOOGLE, "q4-roadmap@google.com").as_deref(),
        Some("ava@example.org")
    );
    assert_eq!(partstat_for("Maybe"), Some("TENTATIVE"));
    assert_eq!(partstat_for("bogus"), None);
}
