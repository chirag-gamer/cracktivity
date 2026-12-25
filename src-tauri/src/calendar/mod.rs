//! Invite-only calendar (FR-38, D-055): events come exclusively from
//! `text/calendar` parts / `.ics` attachments in mail (iMIP, RFC 6047) —
//! there is no calendar server. Parsing, VTIMEZONE / proprietary TZID
//! resolution and RRULE expansion use `calcard` (Stalwart, Apache-2.0/MIT).
//!
//! Storage model: one row per *occurrence* keyed by
//! `(account_id, uid, recurrence_id)` where `recurrence_id` is `""` for a
//! single event and the occurrence's original start (epoch ms) for a series,
//! so a later single-occurrence update (RECURRENCE-ID) lands on the same row.
//! A higher SEQUENCE replaces the series; `METHOD:CANCEL` marks rows
//! cancelled (RFC 5546 §3.2.5).

pub mod reply;

use calcard::common::timezone::Tz;
use calcard::icalendar::dates::TimeOrDelta;
use calcard::icalendar::{
    ICalendar, ICalendarComponent, ICalendarComponentType, ICalendarEntry, ICalendarParameterName,
    ICalendarProperty, ICalendarValue,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::store::StoreError;

/// Occurrence window kept locally (past for context, future for planning).
const PAST_WINDOW_MS: i64 = 90 * 86_400_000;
const FUTURE_WINDOW_MS: i64 = 400 * 86_400_000;
const MAX_EXPANSION: usize = 600;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Attendee {
    pub email: String,
    pub cn: Option<String>,
    pub partstat: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InviteEvent {
    pub uid: String,
    pub recurrence_id: String,
    pub sequence: i64,
    pub method: String,
    pub status: String,
    pub summary: Option<String>,
    pub location: Option<String>,
    pub description: Option<String>,
    pub organizer: Option<String>,
    pub organizer_cn: Option<String>,
    pub attendees: Vec<Attendee>,
    pub start_ms: i64,
    pub end_ms: Option<i64>,
    pub all_day: bool,
    pub tzid: Option<String>,
    pub rrule: Option<String>,
    pub join_url: Option<String>,
    /// True when this row came from a component carrying RECURRENCE-ID
    /// (a single-occurrence update/cancel).
    pub is_override: bool,
}

fn first_text(c: &ICalendarComponent, p: ICalendarProperty) -> Option<String> {
    c.property(&p)
        .and_then(|e| e.values.first())
        .and_then(|v| v.as_text())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn param_text(e: &ICalendarEntry, name: ICalendarParameterName) -> Option<String> {
    e.parameter(&name)
        .and_then(|v| v.as_text())
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
}

fn strip_mailto(v: &str) -> String {
    let t = v.trim();
    if t.len() >= 7 && t[..7].eq_ignore_ascii_case("mailto:") {
        t[7..].trim().to_string()
    } else {
        t.to_string()
    }
}

fn address_of(e: &ICalendarEntry) -> Option<String> {
    e.values
        .first()
        .and_then(|v| v.as_text())
        .map(strip_mailto)
        .filter(|s| s.contains('@'))
}

/// Meeting-link hosts that get a Join button (Google Meet, Zoom, Teams).
pub fn is_meeting_url(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else {
        return false;
    };
    if u.scheme() != "https" {
        return false;
    }
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    host == "meet.google.com"
        || host == "zoom.us"
        || host.ends_with(".zoom.us")
        || host == "teams.microsoft.com"
        || host == "teams.live.com"
}

/// First meeting link found in the given texts.
pub fn find_join_url<'a>(texts: impl IntoIterator<Item = &'a str>) -> Option<String> {
    for text in texts {
        for token in text.split(|c: char| {
            c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | '\\')
        }) {
            let candidate = token.trim_end_matches([',', '.', ';']);
            if let Some(idx) = candidate.find("https://") {
                let url = &candidate[idx..];
                if is_meeting_url(url) {
                    return Some(url.to_string());
                }
            }
        }
    }
    None
}

fn is_all_day(c: &ICalendarComponent) -> bool {
    c.property(&ICalendarProperty::Dtstart)
        .and_then(|e| e.values.first())
        .is_some_and(|v| matches!(v, ICalendarValue::PartialDateTime(p) if p.hour.is_none()))
}

/// Parses one iCalendar object into occurrences inside the local window.
pub fn parse_invite(ics: &str, now_ms: i64) -> Vec<InviteEvent> {
    let Ok(ical) = ICalendar::parse(ics) else {
        return Vec::new();
    };
    let method = ical
        .components
        .iter()
        .find(|c| c.component_type == ICalendarComponentType::VCalendar)
        .and_then(|c| first_text(c, ICalendarProperty::Method))
        .unwrap_or_else(|| "PUBLISH".into())
        .to_ascii_uppercase();
    let resolver = ical.build_tz_resolver().with_default(Tz::UTC);
    let expanded = ical.expand_dates(Tz::UTC, MAX_EXPANSION);
    let (from, to) = (now_ms - PAST_WINDOW_MS, now_ms + FUTURE_WINDOW_MS);

    let mut out = Vec::new();
    for occ in expanded.events {
        let Some(comp) = ical.components.get(occ.comp_id as usize) else {
            continue;
        };
        if comp.component_type != ICalendarComponentType::VEvent {
            continue;
        }
        let Some(uid) = first_text(comp, ICalendarProperty::Uid) else {
            continue;
        };
        let start_ms = occ.start.timestamp_millis();
        if start_ms < from || start_ms > to {
            continue;
        }
        let end_ms = match occ.end {
            TimeOrDelta::Time(t) => Some(t.timestamp_millis()),
            TimeOrDelta::Delta(d) => Some(start_ms + d.num_milliseconds()),
        };
        let rid_entry = comp.property(&ICalendarProperty::RecurrenceId);
        let rrule = comp
            .property(&ICalendarProperty::Rrule)
            .map(|_| "RRULE".to_string());
        let recurrence_id = match rid_entry {
            Some(e) => e
                .values
                .first()
                .and_then(|v| match v {
                    ICalendarValue::PartialDateTime(p) => {
                        let tzid = param_text(e, ICalendarParameterName::Tzid);
                        p.to_date_time_with_tz(resolver.resolve_or_default(tzid.as_deref()))
                    }
                    _ => None,
                })
                .map(|d| d.timestamp_millis().to_string())
                .unwrap_or_else(|| start_ms.to_string()),
            None if rrule.is_some() => start_ms.to_string(),
            None => String::new(),
        };
        let organizer_entry = comp.property(&ICalendarProperty::Organizer);
        let attendees = comp
            .properties(&ICalendarProperty::Attendee)
            .filter_map(|e| {
                Some(Attendee {
                    email: address_of(e)?,
                    cn: param_text(e, ICalendarParameterName::Cn),
                    partstat: param_text(e, ICalendarParameterName::Partstat)
                        .map(|s| s.to_ascii_uppercase()),
                })
            })
            .collect();
        let summary = first_text(comp, ICalendarProperty::Summary);
        let location = first_text(comp, ICalendarProperty::Location);
        let description = first_text(comp, ICalendarProperty::Description);
        let url = first_text(comp, ICalendarProperty::Url);
        let x_google = first_text(comp, ICalendarProperty::Other("X-GOOGLE-CONFERENCE".into()));
        let x_teams = first_text(
            comp,
            ICalendarProperty::Other("X-MICROSOFT-SKYPETEAMSMEETINGURL".into()),
        );
        let join_url = find_join_url(
            [&url, &x_google, &x_teams, &location, &description]
                .into_iter()
                .filter_map(|o| o.as_deref()),
        );
        let status = if method == "CANCEL" {
            "CANCELLED".to_string()
        } else {
            first_text(comp, ICalendarProperty::Status)
                .map(|s| s.to_ascii_uppercase())
                .unwrap_or_else(|| "CONFIRMED".into())
        };
        let tzid = comp
            .property(&ICalendarProperty::Dtstart)
            .and_then(|e| param_text(e, ICalendarParameterName::Tzid));
        out.push(InviteEvent {
            uid,
            recurrence_id,
            sequence: comp
                .property(&ICalendarProperty::Sequence)
                .and_then(|e| e.values.first())
                .and_then(|v| match v {
                    ICalendarValue::Integer(i) => Some(*i),
                    other => other.as_text().and_then(|s| s.trim().parse().ok()),
                })
                .unwrap_or(0),
            method: method.clone(),
            status,
            summary,
            location,
            description,
            organizer: organizer_entry.and_then(address_of),
            organizer_cn: organizer_entry.and_then(|e| param_text(e, ICalendarParameterName::Cn)),
            attendees,
            start_ms,
            end_ms,
            all_day: is_all_day(comp),
            tzid,
            rrule,
            join_url,
            is_override: rid_entry.is_some(),
        });
    }
    out
}

/// Stores invites found in one fetched message body (called from the sync
/// body path). `REPLY` objects are attendee answers to *our* events — we
/// organize nothing, so they are ignored.
pub fn ingest_from_body(
    conn: &Connection,
    message_row_id: i64,
    calendars: &[String],
) -> Result<(), StoreError> {
    if calendars.is_empty() {
        return Ok(());
    }
    let Some((account_id, account_email)) = conn
        .query_row(
            "SELECT m.account_id, a.email FROM messages m JOIN accounts a ON a.id = m.account_id
             WHERE m.id = ?1",
            params![message_row_id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(());
    };
    let now = crate::store::dao::now_ms();
    for ics in calendars {
        let events = parse_invite(ics, now);
        store_events(
            conn,
            account_id,
            &account_email,
            Some(message_row_id),
            ics,
            &events,
        )?;
    }
    Ok(())
}

pub fn store_events(
    conn: &Connection,
    account_id: i64,
    account_email: &str,
    message_row_id: Option<i64>,
    raw_ics: &str,
    events: &[InviteEvent],
) -> Result<(), StoreError> {
    let now = crate::store::dao::now_ms();
    let mut uids: Vec<&str> = events.iter().map(|e| e.uid.as_str()).collect();
    uids.sort_unstable();
    uids.dedup();
    for uid in uids {
        let group: Vec<&InviteEvent> = events.iter().filter(|e| e.uid == uid).collect();
        let method = group[0].method.as_str();
        if method == "REPLY" || method == "REFRESH" || method == "COUNTER" {
            continue;
        }
        let new_seq = group.iter().map(|e| e.sequence).max().unwrap_or(0);
        let stored_seq: Option<i64> = conn.query_row(
            "SELECT MAX(sequence) FROM calendar_events WHERE account_id = ?1 AND uid = ?2",
            params![account_id, uid],
            |r| r.get(0),
        )?;
        if stored_seq.is_some_and(|s| s > new_seq) {
            continue; // stale update arriving late
        }
        if method == "CANCEL" {
            let whole_series = group.iter().any(|e| !e.is_override);
            if whole_series {
                conn.execute(
                    "UPDATE calendar_events SET status = 'CANCELLED', updated_at = ?3
                     WHERE account_id = ?1 AND uid = ?2",
                    params![account_id, uid, now],
                )?;
            }
        }
        let series_replacement = group.iter().any(|e| !e.is_override);
        let kept_partstat: Option<String> = conn
            .query_row(
                "SELECT my_partstat FROM calendar_events
                 WHERE account_id = ?1 AND uid = ?2 AND my_partstat IS NOT NULL LIMIT 1",
                params![account_id, uid],
                |r| r.get(0),
            )
            .optional()?;
        if series_replacement && method != "CANCEL" {
            conn.execute(
                "DELETE FROM calendar_events WHERE account_id = ?1 AND uid = ?2 AND sequence <= ?3",
                params![account_id, uid, new_seq],
            )?;
        }
        for e in group {
            let mine = e
                .attendees
                .iter()
                .find(|a| a.email.eq_ignore_ascii_case(account_email))
                .and_then(|a| a.partstat.clone())
                .filter(|p| p != "NEEDS-ACTION")
                .or_else(|| kept_partstat.clone());
            conn.execute(
                "INSERT INTO calendar_events(account_id, message_id, uid, recurrence_id, sequence,
                    method, status, summary, location, description, organizer, organizer_cn,
                    attendees_json, dtstart_utc, dtend_utc, all_day, tzid, rrule, exdates_json,
                    join_url, my_partstat, raw_ics, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                    ?17, ?18, NULL, ?19, ?20, ?21, ?22)
                 ON CONFLICT(account_id, uid, recurrence_id) DO UPDATE SET
                    message_id = COALESCE(excluded.message_id, calendar_events.message_id),
                    sequence = excluded.sequence, method = excluded.method,
                    status = excluded.status, summary = excluded.summary,
                    location = excluded.location, description = excluded.description,
                    organizer = excluded.organizer, organizer_cn = excluded.organizer_cn,
                    attendees_json = excluded.attendees_json, dtstart_utc = excluded.dtstart_utc,
                    dtend_utc = excluded.dtend_utc, all_day = excluded.all_day,
                    tzid = excluded.tzid, rrule = excluded.rrule, join_url = excluded.join_url,
                    my_partstat = COALESCE(calendar_events.my_partstat, excluded.my_partstat),
                    raw_ics = excluded.raw_ics, updated_at = excluded.updated_at
                 WHERE excluded.sequence >= calendar_events.sequence",
                params![
                    account_id,
                    message_row_id,
                    e.uid,
                    e.recurrence_id,
                    e.sequence,
                    e.method,
                    e.status,
                    e.summary,
                    e.location,
                    e.description,
                    e.organizer,
                    e.organizer_cn,
                    serde_json::to_string(&e.attendees)?,
                    e.start_ms,
                    e.end_ms,
                    e.all_day as i64,
                    e.tzid,
                    e.rrule,
                    e.join_url,
                    mine,
                    raw_ics,
                    now
                ],
            )?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct EventRow {
    pub id: i64,
    pub account_id: i64,
    pub message_id: Option<i64>,
    pub uid: String,
    pub status: String,
    pub summary: Option<String>,
    pub location: Option<String>,
    pub organizer: Option<String>,
    pub organizer_cn: Option<String>,
    pub start_ms: i64,
    pub end_ms: Option<i64>,
    pub all_day: bool,
    pub recurring: bool,
    pub join_url: Option<String>,
    pub my_partstat: Option<String>,
    pub can_rsvp: bool,
}

const EVENT_COLS: &str = "e.id, e.account_id, e.message_id, e.uid, e.status, e.summary,
    e.location, e.organizer, e.organizer_cn, e.dtstart_utc, e.dtend_utc, e.all_day,
    e.rrule IS NOT NULL OR e.recurrence_id <> '', e.join_url, e.my_partstat,
    e.organizer IS NOT NULL AND lower(e.organizer) <> lower(a.email) AND e.method = 'REQUEST'";

fn map_event(r: &rusqlite::Row<'_>) -> rusqlite::Result<EventRow> {
    Ok(EventRow {
        id: r.get(0)?,
        account_id: r.get(1)?,
        message_id: r.get(2)?,
        uid: r.get(3)?,
        status: r.get(4)?,
        summary: r.get(5)?,
        location: r.get(6)?,
        organizer: r.get(7)?,
        organizer_cn: r.get(8)?,
        start_ms: r.get(9)?,
        end_ms: r.get(10)?,
        all_day: r.get::<_, i64>(11)? != 0,
        recurring: r.get::<_, i64>(12)? != 0,
        join_url: r.get(13)?,
        my_partstat: r.get(14)?,
        can_rsvp: r.get::<_, i64>(15)? != 0,
    })
}

/// Events overlapping `[from_ms, to_ms)`, earliest first.
pub fn list_events(
    conn: &Connection,
    from_ms: i64,
    to_ms: i64,
) -> Result<Vec<EventRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {EVENT_COLS} FROM calendar_events e JOIN accounts a ON a.id = e.account_id
         WHERE e.dtstart_utc < ?2 AND COALESCE(e.dtend_utc, e.dtstart_utc) >= ?1
         ORDER BY e.dtstart_utc, e.id"
    ))?;
    let rows = stmt
        .query_map(params![from_ms, to_ms], map_event)?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// Events attached to one message (reader invite card).
pub fn events_for_message(conn: &Connection, message_id: i64) -> Result<Vec<EventRow>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {EVENT_COLS} FROM calendar_events e JOIN accounts a ON a.id = e.account_id
         WHERE e.message_id = ?1 ORDER BY e.dtstart_utc LIMIT 5"
    ))?;
    let rows = stmt
        .query_map(params![message_id], map_event)?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// Raw ICS + identity needed to build an RSVP for one stored event.
pub struct RsvpSource {
    pub account_id: i64,
    pub account_email: String,
    pub uid: String,
    pub raw_ics: String,
    pub recurrence_id: String,
}

pub fn rsvp_source(conn: &Connection, event_id: i64) -> Result<Option<RsvpSource>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT e.account_id, a.email, e.uid, e.raw_ics, e.recurrence_id
             FROM calendar_events e JOIN accounts a ON a.id = e.account_id WHERE e.id = ?1",
            params![event_id],
            |r| {
                Ok(RsvpSource {
                    account_id: r.get(0)?,
                    account_email: r.get(1)?,
                    uid: r.get(2)?,
                    raw_ics: r.get(3)?,
                    recurrence_id: r.get(4)?,
                })
            },
        )
        .optional()?)
}

/// Records our answer on every occurrence of the event's UID (series-level
/// RSVP, which is what Google/Outlook invite emails ask for).
pub fn set_my_partstat(
    conn: &Connection,
    account_id: i64,
    uid: &str,
    partstat: &str,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE calendar_events SET my_partstat = ?3, updated_at = ?4
         WHERE account_id = ?1 AND uid = ?2",
        params![account_id, uid, partstat, crate::store::dao::now_ms()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
