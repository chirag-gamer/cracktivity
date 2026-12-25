//! iMIP REPLY builder (RFC 5546 §3.2.3, RFC 6047 §2.4). Works on the raw
//! invite text so original values (escaping, TZIDs, VTIMEZONE) are copied
//! verbatim instead of being re-serialized.

/// RSVP choice → RFC 5545 PARTSTAT.
pub fn partstat_for(choice: &str) -> Option<&'static str> {
    match choice.to_ascii_lowercase().as_str() {
        "yes" | "accept" | "accepted" => Some("ACCEPTED"),
        "maybe" | "tentative" => Some("TENTATIVE"),
        "no" | "decline" | "declined" => Some("DECLINED"),
        _ => None,
    }
}

/// Unfolds RFC 5545 §3.1 content lines (CRLF/LF followed by space or tab).
fn unfold(ics: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in ics.replace("\r\n", "\n").split('\n') {
        if let Some(rest) = line.strip_prefix([' ', '\t']) {
            if let Some(last) = out.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        if !line.is_empty() {
            out.push(line.to_string());
        }
    }
    out
}

/// Folds a content line at 75 octets without splitting a UTF-8 character.
fn fold(line: &str) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    for ch in line.chars() {
        let len = ch.len_utf8();
        if count + len > 75 {
            out.push_str("\r\n ");
            count = 1;
        }
        out.push(ch);
        count += len;
    }
    out.push_str("\r\n");
    out
}

fn name_of(line: &str) -> String {
    line.split([':', ';'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase()
}

fn value_of(line: &str) -> &str {
    // The value starts after the first ':' that is not inside a quoted param.
    let mut in_quotes = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => return &line[i + 1..],
            _ => {}
        }
    }
    ""
}

/// The reply object, or `None` when the event/attendee is not found.
pub fn build_reply(
    raw_ics: &str,
    uid: &str,
    attendee_email: &str,
    partstat: &str,
    dtstamp_utc: &str,
) -> Option<String> {
    let lines = unfold(raw_ics);
    let mut blocks: Vec<Vec<String>> = Vec::new();
    let mut timezones: Vec<Vec<String>> = Vec::new();
    let mut cur: Option<Vec<String>> = None;
    let mut cur_tz: Option<Vec<String>> = None;
    for l in lines {
        let up = l.trim().to_ascii_uppercase();
        if up == "BEGIN:VEVENT" {
            cur = Some(Vec::new());
            continue;
        }
        if up == "END:VEVENT" {
            if let Some(b) = cur.take() {
                blocks.push(b);
            }
            continue;
        }
        if up == "BEGIN:VTIMEZONE" {
            cur_tz = Some(vec![l.clone()]);
            continue;
        }
        if up == "END:VTIMEZONE" {
            if let Some(mut b) = cur_tz.take() {
                b.push(l.clone());
                timezones.push(b);
            }
            continue;
        }
        if let Some(b) = cur.as_mut() {
            b.push(l);
        } else if let Some(t) = cur_tz.as_mut() {
            t.push(l);
        }
    }
    let matching: Vec<&Vec<String>> = blocks
        .iter()
        .filter(|b| {
            b.iter()
                .any(|l| name_of(l) == "UID" && value_of(l).trim() == uid)
        })
        .collect();
    let event = matching
        .iter()
        .find(|b| !b.iter().any(|l| name_of(l) == "RECURRENCE-ID"))
        .or_else(|| matching.first())?;
    let me = event.iter().find(|l| {
        name_of(l) == "ATTENDEE"
            && value_of(l)
                .trim()
                .trim_start_matches("mailto:")
                .trim_start_matches("MAILTO:")
                .eq_ignore_ascii_case(attendee_email)
    });
    let cn = me.and_then(|l| {
        l.split(';').find_map(|p| {
            p.strip_prefix("CN=")
                .or_else(|| p.strip_prefix("cn="))
                .map(|v| {
                    v.split(':')
                        .next()
                        .unwrap_or(v)
                        .trim_matches('"')
                        .to_string()
                })
        })
    });

    let keep = [
        "UID",
        "SEQUENCE",
        "ORGANIZER",
        "DTSTART",
        "DTEND",
        "DURATION",
        "RECURRENCE-ID",
        "SUMMARY",
        "LOCATION",
        "RRULE",
    ];
    let mut out = String::new();
    for l in [
        "BEGIN:VCALENDAR",
        "PRODID:-//cracktivity//cracktivity mail//EN",
        "VERSION:2.0",
        "METHOD:REPLY",
    ] {
        out.push_str(&fold(l));
    }
    let uses_tzid = event
        .iter()
        .any(|l| matches!(name_of(l).as_str(), "DTSTART" | "DTEND") && l.contains("TZID="));
    if uses_tzid {
        for tz in &timezones {
            for l in tz {
                out.push_str(&fold(l));
            }
        }
    }
    out.push_str(&fold("BEGIN:VEVENT"));
    for l in event.iter().filter(|l| keep.contains(&name_of(l).as_str())) {
        out.push_str(&fold(l));
    }
    out.push_str(&fold(&format!("DTSTAMP:{dtstamp_utc}")));
    let cn_param = cn
        .filter(|c| !c.contains(['"', ':', ';']))
        .map(|c| format!(";CN=\"{c}\""))
        .unwrap_or_default();
    out.push_str(&fold(&format!(
        "ATTENDEE;PARTSTAT={partstat}{cn_param}:mailto:{attendee_email}"
    )));
    out.push_str(&fold("END:VEVENT"));
    out.push_str(&fold("END:VCALENDAR"));
    Some(out)
}

/// Organizer address of the event with `uid`, from the raw object.
pub fn organizer_of(raw_ics: &str, uid: &str) -> Option<String> {
    let lines = unfold(raw_ics);
    let mut in_event = false;
    let mut found_uid = false;
    let mut organizer = None;
    for l in &lines {
        let up = l.trim().to_ascii_uppercase();
        if up == "BEGIN:VEVENT" {
            in_event = true;
            found_uid = false;
            organizer = None;
            continue;
        }
        if up == "END:VEVENT" {
            if found_uid && organizer.is_some() {
                return organizer;
            }
            in_event = false;
            continue;
        }
        if !in_event {
            continue;
        }
        match name_of(l).as_str() {
            "UID" if value_of(l).trim() == uid => found_uid = true,
            "ORGANIZER" => {
                let v = value_of(l).trim();
                let v = v
                    .strip_prefix("mailto:")
                    .or_else(|| v.strip_prefix("MAILTO:"))
                    .unwrap_or(v);
                organizer = Some(v.trim().to_string());
            }
            _ => {}
        }
    }
    None
}
