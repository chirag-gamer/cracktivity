//! Minimal, tolerant parsing of the limited header set the sync engine
//! fetches (spec §4.3). Mail data is attacker-controlled: parsing never
//! panics — malformed input yields `None`/empty, never an error path into
//! the UI.

use std::collections::BTreeMap;

use crate::store::dao::Addr;

/// Unfolds continuation lines and maps lower-cased field names to values.
/// A repeated single-valued field keeps its last occurrence; repeated
/// multi-valued fields (Received-like) would be joined, but the engine only
/// requests the fields in spec §4.3.
pub fn parse_header_block(raw: &str) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let mut current: Option<String> = None;

    for line in raw.lines() {
        if line.is_empty() {
            current = None; // end of headers
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(key) = &current {
                out.entry(key.clone()).and_modify(|v| {
                    v.push(' ');
                    v.push_str(line.trim());
                });
            }
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            let key = name.trim().to_ascii_lowercase();
            current = Some(key.clone());
            out.insert(key, value.trim().to_string());
        } else {
            current = None;
        }
    }
    out
}

/// Raw header bytes → field map with display fields decoded (RFC 2047
/// encoded-words in any charset, 8-bit UTF-8 kept intact). `subject` and the
/// address fields come from mail-parser; every other field keeps its unfolded
/// raw value (Message-ID, References, List-Unsubscribe… are never encoded).
pub fn decode_header_block(raw: &[u8]) -> BTreeMap<String, String> {
    let mut map = parse_header_block(&String::from_utf8_lossy(raw));
    let Some(msg) = mail_parser::MessageParser::default().parse_headers(raw) else {
        return map;
    };
    if let Some(s) = msg.subject().map(str::trim).filter(|s| !s.is_empty()) {
        map.insert("subject".into(), s.to_string());
    }
    for (key, addr) in [
        ("from", msg.from()),
        ("to", msg.to()),
        ("cc", msg.cc()),
        ("reply-to", msg.reply_to()),
    ] {
        if let Some(list) = addr.and_then(format_address_list) {
            map.insert(key.into(), list);
        }
    }
    map
}

/// Re-serializes decoded addresses as `"Name" <a@b>` so [`parse_address_list`]
/// reads them back; `<`, `>` and `"` are removed from names so the
/// display-name quoting can never be broken by attacker-controlled input.
fn format_address_list(addr: &mail_parser::Address<'_>) -> Option<String> {
    let parts: Vec<String> = addr
        .iter()
        .filter_map(|a| {
            let email = a.address()?.trim();
            if email.is_empty() {
                return None;
            }
            let name: String = a
                .name()
                .unwrap_or("")
                .chars()
                .filter(|c| !matches!(c, '<' | '>' | '"'))
                .collect();
            let name = name.trim();
            Some(if name.is_empty() {
                email.to_string()
            } else {
                format!("\"{name}\" <{email}>")
            })
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// Decodes RFC 2047 encoded-words in one already-stored header value (the
/// migration-7 repair path). Values without `=?` are returned unchanged;
/// undecodable input falls back to the raw value, never to empty.
pub fn decode_encoded_words(value: &str) -> String {
    if !value.contains("=?") {
        return value.to_string();
    }
    let raw = format!("Subject: {value}\r\n\r\n");
    mail_parser::MessageParser::default()
        .parse_headers(raw.as_bytes())
        .and_then(|m| m.subject().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| value.to_string())
}

/// Best-effort RFC 5322 address-list parse for display: `Name <a@b>`,
/// `a@b`, and quoted display names, comma separated. Unparseable entries are
/// skipped rather than failing the sync.
pub fn parse_address_list(raw: &str) -> Vec<Addr> {
    let mut out = Vec::new();
    for part in split_address_list(raw) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (name, email) = split_name_addr(part);
        if is_plausible_email(&email) {
            out.push(Addr { name, email });
        }
    }
    out
}

fn split_address_list(raw: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0usize; // angle brackets
    let mut in_quotes = false;
    let mut cur = String::new();
    for ch in raw.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                cur.push(ch);
            }
            '<' if !in_quotes => {
                depth += 1;
                cur.push(ch);
            }
            '>' if !in_quotes => {
                depth = depth.saturating_sub(1);
                cur.push(ch);
            }
            ',' if depth == 0 && !in_quotes => {
                parts.push(std::mem::take(&mut cur));
            }
            _ => cur.push(ch),
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur);
    }
    parts
}

fn split_name_addr(part: &str) -> (Option<String>, String) {
    let lt = part.rfind('<');
    let gt = part.rfind('>');
    if let (Some(lt), Some(gt)) = (lt, gt) {
        if gt > lt {
            let email = part[lt + 1..gt].trim().to_string();
            let name = part[..lt].trim().trim_matches('"').trim().to_string();
            return (if name.is_empty() { None } else { Some(name) }, email);
        }
    }
    (None, part.trim().to_string())
}

fn is_plausible_email(s: &str) -> bool {
    match (s.find('@'), s.rfind('@')) {
        (Some(at), Some(last)) if at > 0 && last < s.len() - 1 && at == last => {
            !s.contains(' ') && !s.contains('<') && !s.contains('>')
        }
        _ => false,
    }
}

/// Parses an RFC 2822 date into epoch ms; `None` on anything we can't read
/// (the caller falls back to INTERNALDATE).
pub fn parse_rfc2822_date(raw: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc2822(raw.trim())
        .ok()
        .map(|dt| dt.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unfolds_continuation_lines_and_lowercases() {
        let raw = "From: Ada <ada@example.com>\r\nSubject: Hello\r\n\tWorld\r\nX-A: 1\r\n";
        let h = parse_header_block(raw);
        assert_eq!(h.get("from").unwrap(), "Ada <ada@example.com>");
        assert_eq!(h.get("subject").unwrap(), "Hello World");
        assert_eq!(h.get("x-a").unwrap(), "1");
    }

    #[test]
    fn malformed_lines_never_panic() {
        for raw in [
            "",
            "no colon line\r\n: novalue",
            "From:\r\n From  \r\n\r\nbody",
        ] {
            let _ = parse_header_block(raw);
        }
    }

    #[test]
    fn parses_address_forms() {
        let addrs = parse_address_list(
            "Ada Lovelace <ada@example.com>, bob@corp.io, \"Q, Ltd\" <q@ltd.io>",
        );
        assert_eq!(addrs.len(), 3);
        assert_eq!(
            addrs[0],
            Addr {
                name: Some("Ada Lovelace".into()),
                email: "ada@example.com".into()
            }
        );
        assert_eq!(addrs[1].email, "bob@corp.io");
        assert_eq!(addrs[2].name.as_deref(), Some("Q, Ltd"));
    }

    #[test]
    fn q_encoded_emoji_subject_decodes() {
        let raw = b"Subject: =?utf-8?Q?=F0=9F=A6=96=20ARK=20SA=20Plugin?=\r\n\r\n";
        assert_eq!(decode_header_block(raw)["subject"], "🦖 ARK SA Plugin");
    }

    #[test]
    fn adjacent_b_words_join_without_space() {
        let raw = b"Subject: =?UTF-8?B?8J+SrCBEaXNoYSBNb3R3YW5p?= =?UTF-8?B?IGNvbW1lbnRlZCBvbiBhIHBvc3Q=?=\r\n\r\n";
        assert_eq!(
            decode_header_block(raw)["subject"],
            "💬 Disha Motwani commented on a post"
        );
    }

    #[test]
    fn encoded_display_names_decode_and_reparse() {
        let raw = b"From: =?UTF-8?B?SnlvdGkgdmlhIE1lc3Nlbmdlcg==?= <noreply@fb.com>\r\nTo: =?iso-8859-1?q?Caf=E9?= <cafe@x.io>, b@y.io\r\n\r\n";
        let h = decode_header_block(raw);
        let from = parse_address_list(&h["from"]);
        assert_eq!(from[0].name.as_deref(), Some("Jyoti via Messenger"));
        assert_eq!(from[0].email, "noreply@fb.com");
        let to = parse_address_list(&h["to"]);
        assert_eq!(to[0].name.as_deref(), Some("Café"));
        assert_eq!(to[1].email, "b@y.io");
    }

    #[test]
    fn eight_bit_utf8_header_bytes_preserved() {
        let raw = "Subject: Grüße aus Köln\r\n\r\n".as_bytes();
        assert_eq!(decode_header_block(raw)["subject"], "Grüße aus Köln");
    }

    #[test]
    fn malformed_encoded_words_fall_back_to_raw() {
        for v in [
            "=?utf-8?Q?broken",
            "=?bogus-charset?B?@@@?=",
            "plain subject",
        ] {
            let out = decode_encoded_words(v);
            assert!(!out.is_empty(), "{v}");
        }
        assert_eq!(decode_encoded_words("plain subject"), "plain subject");
        assert_eq!(
            decode_encoded_words("=?utf-8?Q?=F0=9F=94=8C=20Build?="),
            "🔌 Build"
        );
    }

    #[test]
    fn rfc2822_date_parses() {
        let ms = parse_rfc2822_date("Mon, 07 Nov 2022 10:00:00 +0000").unwrap();
        assert_eq!(ms, 1_667_815_200_000);
        assert!(parse_rfc2822_date("not a date").is_none());
    }
}
