//! Sender-CSS neutralizer (render v3, RC-12). Mail HTML relies on `<style>`
//! blocks and inline `style=""`; the old pipeline deleted both. This keeps
//! layout, typography and colour while removing what could fetch, script or
//! escape the frame:
//!
//! * `@import` (a fetch) and `@charset` are dropped;
//! * IE `expression()`, `behavior:`, `-moz-binding`, `javascript:` are
//!   neutralized;
//! * `position: fixed|sticky` becomes `static` (no overlays inside the frame);
//! * every `url(...)` is resolved by a caller policy: `data:` kept, `cid:`
//!   mapped to inline parts, remote URLs blocked (counted) or rewritten to the
//!   image proxy when the user allowed images;
//! * `<` is escaped so a stylesheet can never close its `<style>` element.
//!
//! The document CSP (`default-src 'none'; img-src data: [proxy]`) remains the
//! authoritative control: a `url()` this filter misses still cannot load.

use std::collections::HashMap;

pub struct UrlPolicy<'a> {
    pub allow_remote: bool,
    pub proxy_origin: Option<&'a str>,
    pub cid_map: &'a HashMap<String, String>,
}

/// Result of resolving one `url(...)` target.
fn resolve_url(raw: &str, policy: &UrlPolicy<'_>, blocked: &mut usize) -> Option<String> {
    let target = raw.trim().trim_matches(['"', '\'']).trim();
    let lower = target.to_ascii_lowercase();
    if lower.starts_with("data:image/") {
        return Some(target.to_string());
    }
    if let Some(cid) = lower.strip_prefix("cid:") {
        return policy.cid_map.get(cid.trim()).cloned();
    }
    if lower.starts_with("//") {
        let normalized = format!("https:{target}");
        if policy.allow_remote {
            if let Some(origin) = policy.proxy_origin {
                return Some(crate::render::proxy::proxied_url(origin, &normalized));
            }
        }
        *blocked += 1;
        return None;
    }
    if lower.starts_with("https://") || lower.starts_with("http://") {
        if policy.allow_remote {
            if let Some(origin) = policy.proxy_origin {
                return Some(crate::render::proxy::proxied_url(origin, target));
            }
        }
        *blocked += 1;
        return None;
    }
    None
}

/// Rewrites every `url(...)` occurrence; unresolvable ones become `none`.
fn rewrite_urls(css: &str, policy: &UrlPolicy<'_>, blocked: &mut usize) -> String {
    let mut out = String::with_capacity(css.len());
    let lower = css.to_ascii_lowercase();
    let mut i = 0;
    while let Some(rel) = lower[i..].find("url(") {
        let start = i + rel;
        out.push_str(&css[i..start]);
        let arg_start = start + 4;
        let Some(close_rel) = css[arg_start..].find(')') else {
            // Unterminated url( — drop the remainder.
            out.push_str("none");
            return out;
        };
        let arg = &css[arg_start..arg_start + close_rel];
        match resolve_url(arg, policy, blocked) {
            Some(u) => {
                out.push_str("url(\"");
                out.push_str(&u.replace('"', "%22"));
                out.push_str("\")");
            }
            None => out.push_str("none"),
        }
        i = arg_start + close_rel + 1;
    }
    out.push_str(&css[i..]);
    out
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// Removes `@import …;` and `@charset …;` statements (case-insensitive).
fn drop_at_statements(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let lower = css.to_ascii_lowercase();
    let mut i = 0;
    loop {
        let next = ["@import", "@charset"]
            .iter()
            .filter_map(|k| lower[i..].find(k).map(|p| i + p))
            .min();
        let Some(at) = next else {
            out.push_str(&css[i..]);
            return out;
        };
        out.push_str(&css[i..at]);
        match css[at..].find(';') {
            Some(semi) => i = at + semi + 1,
            None => return out,
        }
    }
}

fn neutralize_keywords(css: &str) -> String {
    let mut s = css.to_string();
    for (needle, repl) in [
        ("expression(", "x-blocked("),
        ("behavior:", "x-blocked:"),
        ("-moz-binding", "x-blocked"),
        ("javascript:", "x-blocked:"),
    ] {
        s = replace_ci(&s, needle, repl);
    }
    for fixed in ["fixed", "sticky"] {
        for sep in [":", ": "] {
            s = replace_ci(&s, &format!("position{sep}{fixed}"), "position:static");
        }
    }
    s.replace('<', "\\3c ")
}

fn replace_ci(haystack: &str, needle: &str, repl: &str) -> String {
    let lower_h = haystack.to_ascii_lowercase();
    let lower_n = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0;
    while let Some(p) = lower_h[i..].find(&lower_n) {
        out.push_str(&haystack[i..i + p]);
        out.push_str(repl);
        i += p + needle.len();
    }
    out.push_str(&haystack[i..]);
    out
}

/// Sanitizes a stylesheet (`<style>` content) or an inline declaration list
/// (`style=""`). Returns the CSS and the number of remote `url()`s blocked.
pub fn sanitize_css(css: &str, policy: &UrlPolicy<'_>) -> (String, usize) {
    let mut blocked = 0;
    let s = strip_comments(css);
    let s = drop_at_statements(&s);
    let s = neutralize_keywords(&s);
    let s = rewrite_urls(&s, policy, &mut blocked);
    (s, blocked)
}

/// Whether the sender shipped dark-mode styles (Apple-Mail/Thunderbird-style
/// opt-in): used to choose between honouring them and inverting colours.
pub fn declares_dark_styles(css: &str) -> bool {
    let l = css.to_ascii_lowercase();
    l.contains("prefers-color-scheme") || l.contains("color-scheme")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy<'a>(allow: bool, map: &'a HashMap<String, String>) -> UrlPolicy<'a> {
        UrlPolicy {
            allow_remote: allow,
            proxy_origin: Some("http://127.0.0.1:9"),
            cid_map: map,
        }
    }

    #[test]
    fn strips_import_and_expression_keeps_layout() {
        let map = HashMap::new();
        let (css, _) = sanitize_css(
            "@import url(https://evil/x.css); .a{color:red;width:expression(alert(1))} /* c */ td{padding:4px}",
            &policy(false, &map),
        );
        assert!(!css.to_lowercase().contains("@import"));
        assert!(!css.contains("expression("));
        assert!(css.contains(".a{color:red"));
        assert!(css.contains("td{padding:4px}"));
    }

    #[test]
    fn background_url_blocked_without_permission_and_proxied_with() {
        let map = HashMap::new();
        let (blocked_css, n) = sanitize_css(
            "background:url('https://t.example/p.gif')",
            &policy(false, &map),
        );
        assert_eq!(n, 1);
        assert!(blocked_css.contains("background:none"), "{blocked_css}");
        let (allowed_css, n) = sanitize_css(
            "background:url(https://t.example/p.gif)",
            &policy(true, &map),
        );
        assert_eq!(n, 0);
        assert!(
            allowed_css.contains("http://127.0.0.1:9/img?t="),
            "{allowed_css}"
        );
    }

    #[test]
    fn cid_and_data_urls_resolve() {
        let mut map = HashMap::new();
        map.insert(
            "logo1".to_string(),
            "data:image/png;base64,AAAA".to_string(),
        );
        let (css, n) = sanitize_css(
            "background:url(cid:logo1);list-style:url(data:image/gif;base64,R0)",
            &policy(false, &map),
        );
        assert_eq!(n, 0);
        assert!(css.contains("data:image/png;base64,AAAA"));
        assert!(css.contains("data:image/gif;base64,R0"));
    }

    #[test]
    fn cannot_close_style_element_or_pin_overlays() {
        let map = HashMap::new();
        let (css, _) = sanitize_css(
            "</style><script>x</script> .o{position:fixed;top:0}",
            &policy(false, &map),
        );
        assert!(!css.contains("</style"));
        assert!(css.contains("position:static"));
    }
}
