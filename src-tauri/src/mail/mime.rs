//! MIME extraction for a fetched message (spec §4.5): text/html bodies, the
//! Message-ID used by the body-integrity guard, bounded `cid:` inline images
//! and `text/calendar` invites. Pure function over raw bytes so it is unit
//! tested without IMAP.

use mail_parser::{MessageParser, MimeHeaders};

use super::transport::{BodyData, InlinePart};

/// Per-image and per-message caps for stored inline parts.
pub const MAX_INLINE_PART_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_INLINE_TOTAL_BYTES: usize = 10 * 1024 * 1024;
/// Invites are small; anything larger is not a calendar we render.
pub const MAX_CALENDAR_BYTES: usize = 512 * 1024;

pub fn body_from_raw(raw: &[u8]) -> BodyData {
    let Some(message) = MessageParser::default().parse(raw) else {
        return BodyData::default();
    };
    let mut out = BodyData {
        text: message.body_text(0).map(|c| c.into_owned()),
        html: message.body_html(0).map(|c| c.into_owned()),
        message_id: message.message_id().map(|s| s.trim().to_string()),
        ..Default::default()
    };
    let mut inline_total = 0usize;
    for part in &message.parts {
        let Some(ct) = part.content_type() else {
            continue;
        };
        let ctype = ct.ctype().to_ascii_lowercase();
        let subtype = ct.subtype().unwrap_or("").to_ascii_lowercase();
        let is_ics_name = part
            .attachment_name()
            .is_some_and(|n| n.to_ascii_lowercase().ends_with(".ics"));
        if (ctype == "text" && subtype == "calendar") || is_ics_name {
            let bytes = part.contents();
            if bytes.len() <= MAX_CALENDAR_BYTES {
                let text = String::from_utf8_lossy(bytes).into_owned();
                if text.contains("BEGIN:VCALENDAR") && !out.calendars.contains(&text) {
                    out.calendars.push(text);
                }
            }
            continue;
        }
        if ctype == "text" && part.attachment_name().is_none() {
            if subtype == "html" && out.html.is_none() {
                let bytes = part.contents();
                if !bytes.is_empty() {
                    out.html = Some(String::from_utf8_lossy(bytes).into_owned());
                }
            } else if subtype == "plain" && out.text.is_none() {
                let bytes = part.contents();
                if !bytes.is_empty() {
                    out.text = Some(String::from_utf8_lossy(bytes).into_owned());
                }
            }
            continue;
        }
        if ctype != "image" {
            continue;
        }
        let Some(cid) = part
            .content_id()
            .map(|c| {
                c.trim()
                    .trim_start_matches('<')
                    .trim_end_matches('>')
                    .trim()
            })
            .filter(|c| !c.is_empty())
        else {
            continue;
        };
        let data = part.contents();
        if data.is_empty()
            || data.len() > MAX_INLINE_PART_BYTES
            || inline_total + data.len() > MAX_INLINE_TOTAL_BYTES
        {
            continue;
        }
        inline_total += data.len();
        out.inline_parts.push(InlinePart {
            cid: cid.to_string(),
            mime: format!("image/{subtype}"),
            data: data.to_vec(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MULTI: &str = "Message-ID: <abc@x.io>\r\nSubject: hi\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: multipart/related; boundary=\"b2\"\r\n\r\n--b2\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Hi <img src=\"cid:logo1\"></p>\r\n--b2\r\nContent-Type: image/png\r\nContent-ID: <logo1>\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0KGgo=\r\n--b2--\r\n--b1\r\nContent-Type: text/calendar; method=REQUEST; charset=UTF-8\r\n\r\nBEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:u1\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n--b1--\r\n";

    #[test]
    fn extracts_html_message_id_inline_image_and_calendar() {
        let b = body_from_raw(MULTI.as_bytes());
        assert!(b.html.as_deref().unwrap().contains("cid:logo1"));
        assert_eq!(b.message_id.as_deref(), Some("abc@x.io"));
        assert_eq!(b.inline_parts.len(), 1);
        assert_eq!(b.inline_parts[0].cid, "logo1");
        assert_eq!(b.inline_parts[0].mime, "image/png");
        assert_eq!(&b.inline_parts[0].data[..4], &[0x89, b'P', b'N', b'G']);
        assert_eq!(b.calendars.len(), 1);
        assert!(b.calendars[0].contains("UID:u1"));
    }

    #[test]
    fn garbage_input_yields_empty_body_not_panic() {
        let b = body_from_raw(b"\x00\xff not mail");
        assert!(b.inline_parts.is_empty());
    }

    #[test]
    fn fallback_extracts_html_text_even_in_nested_parts() {
        let raw = concat!(
            "Message-ID: <nest@x.io>\r\n",
            "Content-Type: multipart/mixed; boundary=\"m\"\r\n\r\n",
            "--m\r\n",
            "Content-Type: application/pdf; name=\"doc.pdf\"\r\n\r\n",
            "%PDF\r\n",
            "--m\r\n",
            "Content-Type: text/html; charset=utf-8\r\n\r\n",
            "<div>Nested body</div>\r\n",
            "--m--\r\n",
        );
        let b = body_from_raw(raw.as_bytes());
        assert!(b.html.as_deref().unwrap_or("").contains("Nested body"));
    }
}
