//! Mail rendering pipeline (spec §8 v2, D-014): ammonia sanitization →
//! lol_html image neutralization (with per-sender/per-message "show images"
//! overrides routed through the app's own fetch proxy) → link cleaning →
//! sandboxed-iframe document.
//!
//! v2 supersedes the v1 single-ammonia-pass (D-026): ammonia still strips
//! scripts/iframes/handlers and cleans link parameters, but remote images now
//! flow through the lol_html pass which can either BLOCK them (placeholder +
//! count, the default) or REWRITE them to the loopback image proxy
//! (`Show images` / per-sender allowlist). The output carries its own CSP
//! meta, so the reader's sandboxed iframe (`sandbox=""`) stays
//! defense-in-depth.

use std::borrow::Cow;
use std::sync::Arc;

use ammonia::Builder;
use lol_html::{element, rewrite_str, RewriteStrSettings};
use url::Url;

/// Tracking parameters stripped from link hrefs (spec §8.3: `utm_*` plus the
/// universal click-ids; the bundled redirect-prefix list is Phase 4).
const TRACKING_PARAMS: [&str; 4] = ["fbclid", "gclid", "mc_eid", "msclkid"];

/// Known email-tracker domains (hand-curated from permissively-licensed
/// sources + widely documented vendors, D-014). Substring match on the image
/// host. Updates are opt-in only (D-015/D-016); this list never auto-grows.
const TRACKER_DOMAINS: [&str; 10] = [
    "list-manage",
    "campaign-archive",
    "mandrill",
    "sendgrid",
    "hubspot",
    "hsforms",
    "marketo",
    "clickdimensions",
    "exacttarget",
    "salesforce",
];

fn is_tracking_param(key: &str) -> bool {
    key.starts_with("utm_") || TRACKING_PARAMS.contains(&key)
}

fn clean_href(value: &str) -> Option<Cow<'_, str>> {
    let lower = value.trim().to_ascii_lowercase();
    if lower.starts_with("data:")
        || lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
    {
        return None;
    }
    // Only absolute http(s) URLs carry tracking params worth stripping.
    let Ok(mut url) = Url::parse(value) else {
        return Some(Cow::Borrowed(value));
    };
    let mut dirty = false;
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| {
            let tracking = is_tracking_param(k);
            dirty |= tracking;
            !tracking
        })
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    if !dirty {
        return Some(Cow::Borrowed(value));
    }
    if kept.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(kept);
    }
    Some(Cow::Owned(url.to_string()))
}

/// How remote images are treated for this render (FR-15/FR-19 overrides).
#[derive(Debug, Clone, Default)]
pub struct RenderOptions {
    /// Per-message "Show images" or per-sender allowlist. `false` (default):
    /// images are blocked and counted.
    pub allow_remote_images: bool,
    /// Origin of the loopback image proxy (`http://127.0.0.1:port`), present
    /// when the proxy is running. Allowed images are rewritten to proxy URLs
    /// so the fetch carries no referer/cookies and is visible in Diagnostics.
    /// Without a proxy, allowed images load directly from the webview (the
    /// CSP gains `https: img-src`) — the honest-IP caveat applies either way.
    pub proxy_origin: Option<String>,
    /// `cid` (lower-cased, no brackets) → `data:` URI of the cached inline
    /// part (C-2). Inline parts travelled with the mail, so they render
    /// without "Show images" and are never counted as trackers.
    pub cid_map: std::collections::HashMap<String, String>,
    /// Appearance → "Adapt email to dark theme" (C-5). Off = original
    /// colours on a paper surface.
    pub dark_adapt: bool,
}

/// Sanitized document ready for the reader iframe's `srcdoc`.
pub struct Rendered {
    /// Complete HTML document (CSP meta included).
    pub html: String,
    /// Remote images blocked by policy (feeds the FR-15 badge).
    pub blocked_images: usize,
    /// Images that matched tracker heuristics (pixel-shaped or known tracker
    /// domain) — the "Blocked N trackers" badge counts these (FR-15).
    pub tracking_count: usize,
}

fn csp_for(allow: bool, proxy_origin: Option<&str>) -> String {
    let img_src = match (allow, proxy_origin) {
        (true, Some(origin)) => format!("data: {origin}"),
        (true, None) => "data: https:".to_string(),
        (false, _) => "data:".to_string(),
    };
    format!(
        r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src {img_src}; style-src 'unsafe-inline'">"#
    )
}

/// Lifts every `<style>` block out of the raw HTML (ammonia's default
/// `clean_content_tags` is `{script, style}`, which is why all sender CSS
/// used to vanish — RC-12). Returns the stylesheet texts.
fn lift_stylesheets(raw_html: &str) -> Vec<String> {
    let sheets = std::rc::Rc::new(std::cell::RefCell::new(vec![String::new()]));
    let collect = std::rc::Rc::clone(&sheets);
    let split = std::rc::Rc::clone(&sheets);
    let _ = rewrite_str(
        raw_html,
        RewriteStrSettings::new()
            .append_element_content_handler(element!("style", move |_el| {
                split.borrow_mut().push(String::new());
                Ok(())
            }))
            .append_element_content_handler(lol_html::text!("style", move |t| {
                if let Some(last) = collect.borrow_mut().last_mut() {
                    last.push_str(t.as_str());
                }
                Ok(())
            })),
    );
    let out = sheets
        .borrow()
        .iter()
        .filter(|s| !s.trim().is_empty())
        .cloned()
        .collect();
    out
}

/// Layout attributes mail relies on; harmless without scripts (no URLs).
const LAYOUT_ATTRS: [&str; 14] = [
    "style",
    "class",
    "id",
    "align",
    "valign",
    "bgcolor",
    "width",
    "height",
    "border",
    "cellpadding",
    "cellspacing",
    "dir",
    "color",
    "face",
];

/// The v3 pipeline over one message's raw HTML.
pub fn render_document_opts(raw_html: &str, opts: &RenderOptions) -> Rendered {
    let blocked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let trackers = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let policy = css::UrlPolicy {
        allow_remote: opts.allow_remote_images,
        proxy_origin: opts.proxy_origin.as_deref(),
        cid_map: &opts.cid_map,
    };

    // Step 0: sender stylesheets, sanitized separately (ammonia cannot filter
    // whole stylesheets and panics if style filtering meets <style> tags).
    let mut sheet_blocked = 0usize;
    let sheets: Vec<String> = lift_stylesheets(raw_html)
        .iter()
        .map(|s| {
            let (css, n) = css::sanitize_css(s, &policy);
            sheet_blocked += n;
            css
        })
        .collect();
    let has_dark_styles = sheets.iter().any(|s| css::declares_dark_styles(s));

    // Pre-normalize protocol-relative image/background URLs (`//cdn...` -> `https://cdn...`)
    // so ammonia does not discard them before lol_html decides their policy.
    let normalized_html = if raw_html.contains("//") {
        rewrite_str(
            raw_html,
            RewriteStrSettings::new()
                .append_element_content_handler(element!("img[src]", |el| {
                    if let Some(src) = el.get_attribute("src") {
                        let t = src.trim();
                        if t.starts_with("//") {
                            el.set_attribute("src", &format!("https:{t}")).ok();
                        }
                    }
                    Ok(())
                }))
                .append_element_content_handler(element!("[background]", |el| {
                    if let Some(bg) = el.get_attribute("background") {
                        let t = bg.trim();
                        if t.starts_with("//") {
                            el.set_attribute("background", &format!("https:{t}")).ok();
                        }
                    }
                    Ok(())
                })),
        )
        .unwrap_or_else(|_| raw_html.to_string())
    } else {
        raw_html.to_string()
    };

    // Step 1: ammonia whitelist sanitization (strip script/iframe/form/object,
    // on* handlers, javascript: URLs). Images pass through untouched so
    // lol_html can decide their fate.
    let mut builder = Builder::new();
    builder.add_clean_content_tags(["iframe", "form", "object", "embed"]);
    builder.url_schemes(
        ["http", "https", "mailto", "cid", "data"]
            .into_iter()
            .collect(),
    );
    builder.add_tag_attributes("img", ["src", "srcset", "width", "height"]);
    builder.add_tag_attributes("td", ["background"]);
    builder.add_tag_attributes("table", ["background"]);
    builder.add_tag_attributes("body", ["background"]);
    builder.add_generic_attributes(LAYOUT_ATTRS);
    builder.attribute_filter(|_element, attribute, value| match attribute {
        "href" => clean_href(value),
        _ => Some(Cow::Borrowed(value)),
    });
    let sanitized = builder.clean(&normalized_html).to_string();

    // Step 2: lol_html neutralization of remote images, inline styles and
    // legacy `background=` attributes; cid: images resolve to data: URIs.
    let blocked_c = Arc::clone(&blocked);
    let trackers_c = Arc::clone(&trackers);
    let allow = opts.allow_remote_images;
    let proxy_origin = opts.proxy_origin.clone();
    let cid_map = opts.cid_map.clone();
    let style_blocked = Arc::clone(&blocked);
    let style_policy_map = opts.cid_map.clone();
    let style_proxy = opts.proxy_origin.clone();
    let bg_blocked = Arc::clone(&blocked);
    let bg_proxy = opts.proxy_origin.clone();
    let style_handler = element!("[style]", move |el| {
        if let Some(style) = el.get_attribute("style") {
            let policy = css::UrlPolicy {
                allow_remote: allow,
                proxy_origin: style_proxy.as_deref(),
                cid_map: &style_policy_map,
            };
            let (clean, n) = css::sanitize_css(&style, &policy);
            style_blocked.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
            el.set_attribute("style", &clean).ok();
        }
        Ok(())
    });
    let background_handler = element!("[background]", move |el| {
        if let Some(bg) = el.get_attribute("background") {
            el.remove_attribute("background");
            let remote = bg.starts_with("https://") || bg.starts_with("http://");
            if remote && allow {
                if let Some(origin) = &bg_proxy {
                    el.set_attribute(
                        "background",
                        &crate::render::proxy::proxied_url(origin, &bg),
                    )
                    .ok();
                }
            } else if remote {
                bg_blocked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        Ok(())
    });
    let handler = element!("img", move |el: &mut lol_html::html_content::Element| {
        el.remove_attribute("srcset");
        let Some(raw_src) = el.get_attribute("src") else {
            return Ok(());
        };
        let src = raw_src.trim().to_string();
        if src.is_empty() {
            el.remove_attribute("src");
            return Ok(());
        }
        let lower_src = src.to_ascii_lowercase();
        if lower_src.starts_with("data:image/") {
            let safe_raster = [
                "data:image/png;base64,",
                "data:image/jpeg;base64,",
                "data:image/jpg;base64,",
                "data:image/gif;base64,",
                "data:image/webp;base64,",
                "data:image/avif;base64,",
                "data:image/bmp;base64,",
                "data:image/x-icon;base64,",
                "data:image/vnd.microsoft.icon;base64,",
            ]
            .iter()
            .any(|p| lower_src.starts_with(p));
            if safe_raster {
                el.set_attribute("src", &src).ok();
            } else {
                el.remove_attribute("src");
            }
            return Ok(());
        }
        if let Some(cid) = src.get(..4).filter(|p| p.eq_ignore_ascii_case("cid:")) {
            let key = src[cid.len()..]
                .trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_ascii_lowercase();
            match cid_map.get(&key) {
                Some(data_uri) => {
                    el.set_attribute("src", data_uri).ok();
                }
                None => {
                    el.remove_attribute("src");
                    el.set_attribute("data-blocked-img", "").ok();
                }
            }
            return Ok(());
        }
        let Ok(parsed) = Url::parse(&src) else {
            el.remove_attribute("src");
            return Ok(());
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            el.remove_attribute("src");
            return Ok(());
        }
        let is_tracker = pixel_shaped(el) || {
            parsed
                .host_str()
                .map(|h| {
                    let h = h.to_lowercase();
                    TRACKER_DOMAINS.iter().any(|d| h.contains(d))
                })
                .unwrap_or(false)
        };
        if is_tracker {
            trackers_c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        if is_tracker {
            // Tracker pixels stay blocked regardless of the allowlist —
            // that is the product's job (FR-15 badge stays honest).
            el.remove_attribute("src");
            el.set_attribute("data-blocked-src", &src).ok();
            el.set_attribute("data-blocked-img", "").ok();
            blocked_c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        } else if allow {
            // Route through the app's fetch proxy (no referer, no cookies);
            // fall back to a direct remote URL when no proxy is running.
            if let Some(origin) = &proxy_origin {
                let proxied = crate::render::proxy::proxied_url(origin, &src);
                el.set_attribute("src", &proxied).ok();
            }
        } else {
            // data-blocked-src keeps the URL inspectable without loading
            // it (spec §8.2 placeholder; its consumer is "Show images").
            el.remove_attribute("src");
            el.set_attribute("data-blocked-src", &src).ok();
            el.set_attribute("data-blocked-img", "").ok();
            blocked_c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    });
    let rewritten = rewrite_str(
        &sanitized,
        RewriteStrSettings::new()
            .append_element_content_handler(handler)
            .append_element_content_handler(style_handler)
            .append_element_content_handler(background_handler),
    )
    .unwrap_or(sanitized);

    // Step 3 (link cleaning) ran inside ammonia's attribute filter.
    // Step 4: the iframe document. No <base target>: the reader intercepts
    // link clicks itself (C-4) and opens them in the default browser.
    let csp = csp_for(opts.allow_remote_images, opts.proxy_origin.as_deref());
    let dark = match (opts.dark_adapt, has_dark_styles) {
        (false, _) => r#"<meta name="color-scheme" content="light">"#.to_string(),
        // The sender shipped dark styles: let them apply.
        (true, true) => r#"<meta name="color-scheme" content="light dark">"#.to_string(),
        // No dark styles: Thunderbird-style full inversion, media re-inverted.
        (true, false) => "<style>html{filter:invert(1) hue-rotate(180deg);background:#fff}img,video,picture,svg,[background],[style*=\"background-image\"],[style*=\"url(\"]{filter:invert(1) hue-rotate(180deg)}</style>".to_string(),
    };
    let sender_css = sheets.join("\n");
    blocked.fetch_add(sheet_blocked, std::sync::atomic::Ordering::Relaxed);
    Rendered {
        html: format!(
            "<!DOCTYPE html><html><head><meta charset=\"utf-8\">{csp}{dark}<style>{BASE_CSS}</style><style>{sender_css}</style></head><body>{rewritten}</body></html>"
        ),
        blocked_images: blocked.load(std::sync::atomic::Ordering::Relaxed),
        tracking_count: trackers.load(std::sync::atomic::Ordering::Relaxed),
    }
}

/// Readable plain text from mail HTML for AI prompts (A-3): drops
/// `<style>`/`<script>`/`<head>` content, turns block ends into newlines,
/// strips tags and decodes the common entities. Not a renderer.
pub fn html_to_text(html: &str) -> String {
    let mut b = Builder::empty();
    b.add_tags([
        "p", "br", "div", "tr", "li", "h1", "h2", "h3", "h4", "td", "table",
    ]);
    let cleaned = b.clean(html).to_string();
    let mut out = String::with_capacity(cleaned.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in cleaned.chars() {
        match ch {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let t = tag.trim_start_matches('/').to_ascii_lowercase();
                let name = t.split_whitespace().next().unwrap_or("");
                if matches!(
                    name,
                    "p" | "br" | "div" | "tr" | "li" | "h1" | "h2" | "h3" | "h4" | "table"
                ) {
                    out.push('\n');
                } else if name == "td" {
                    out.push(' ');
                }
            }
            c if in_tag => tag.push(c),
            c => out.push(c),
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    decoded
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Frame defaults, applied *before* the sender's CSS so the sender wins.
const BASE_CSS: &str = "html,body{margin:0;padding:0}body{padding:16px;background:#faf8f5;color:#1f1d1b;font:14px/1.5 'Segoe UI',system-ui,sans-serif;overflow-wrap:anywhere}img{max-width:100%}img:not([height]),img[width]{height:auto}table{max-width:100%}img[data-blocked-img]{display:none}a{color:#2f5f87}pre{white-space:pre-wrap}";

pub mod css;

/// Pixel heuristics (spec §8.2): explicit 1×1 dimensions.
fn pixel_shaped(el: &lol_html::html_content::Element) -> bool {
    let dim = |name: &str| {
        el.get_attribute(name)
            .and_then(|v| v.trim().parse::<u32>().ok())
    };
    // Only explicit dimensions survive ammonia (data-* attributes are
    // stripped in sanitization), so 1x1 attributes are the whole heuristic.
    matches!((dim("width"), dim("height")), (Some(1), Some(1)))
}

/// v1-compatible entry point (default policy: block all remote images).
pub fn render_document(raw_html: &str) -> Rendered {
    render_document_opts(raw_html, &RenderOptions::default())
}

pub mod proxy;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_iframes_and_handlers_are_stripped() {
        let out = render_document(
            r#"<div><script>alert(1)</script><p onclick="x()">hi</p>
                <iframe src="https://evil.example"></iframe>
                <img src="https://t.example/px.gif"></div>"#,
        );
        let h = out.html;
        assert!(!h.contains("script"), "no script tag: {h}");
        assert!(!h.contains("alert"), "script content cleaned: {h}");
        assert!(!h.contains("iframe"), "iframe removed: {h}");
        assert!(!h.contains("onclick"), "handlers stripped: {h}");
        assert_eq!(out.blocked_images, 1);
        assert!(
            !h.contains(" src="),
            "no live remote src (URL survives only in data-blocked-src): {h}"
        );
        assert!(h.contains("data-blocked-src"), "placeholder present: {h}");
    }

    #[test]
    fn links_keep_href_with_rel_and_lose_tracking_params() {
        let out = render_document(
            r#"<a href="https://example.com/p?utm_source=news&amp;fbclid=abc&keep=1">x</a>
               <a href="javascript:evil()">y</a>
               <a href="https://plain.example/page">z</a>"#,
        );
        let h = &out.html;
        assert!(h.contains("keep=1"), "harmless param survives: {h}");
        assert!(!h.contains("utm_source"), "utm stripped: {h}");
        assert!(!h.contains("fbclid"), "fbclid stripped: {h}");
        assert!(h.contains("rel=\"noopener noreferrer\""), "rel forced: {h}");
        assert!(!h.contains("javascript:"), "js href dropped: {h}");
        assert!(
            h.contains("https://plain.example/page"),
            "clean link intact: {h}"
        );
    }

    #[test]
    fn document_shape_carries_csp_meta_and_link_guard() {
        let out = render_document("<p>hello</p>");
        assert!(out.html.starts_with("<!DOCTYPE html>"));
        assert!(out.html.contains("Content-Security-Policy"));
        assert!(out.html.contains("default-src 'none'"));
        // No <base>: the reader intercepts clicks and opens links in the
        // default browser (C-4); sender <base> tags are stripped too.
        assert!(!out.html.contains("<base"));
        assert!(out.html.contains("hello"));
        assert_eq!(out.blocked_images, 0);
    }

    /// RC-12: sender CSS survives (style blocks + inline styles + classes).
    #[test]
    fn keeps_inline_styles_style_blocks_and_classes() {
        let raw = r#"<html><head><style>.hdr{background-color:#1a73e8;color:#fff} @import url(https://x/y.css);</style></head>
            <body><table class="hdr" width="600" cellpadding="8"><tr><td style="font-size:20px;color:#202124">Update your tax info</td></tr></table>
            <base href="https://evil.example/"></body></html>"#;
        let h = render_document(raw).html;
        assert!(
            h.contains(".hdr{background-color:#1a73e8;color:#fff}"),
            "{h}"
        );
        assert!(!h.to_lowercase().contains("@import"));
        assert!(h.contains(r#"class="hdr""#));
        assert!(h.contains(r#"cellpadding="8""#));
        assert!(h.contains("font-size:20px;color:#202124"));
        assert!(!h.contains("evil.example"));
    }

    #[test]
    fn background_url_in_inline_style_is_blocked_and_counted() {
        let out = render_document(
            r#"<table><tr><td style="background:url(https://track.example/bg.gif)">x</td><td background="https://t.example/b.png">y</td></tr></table>"#,
        );
        assert!(!out.html.contains("track.example"));
        assert!(!out.html.contains("t.example/b.png"));
        assert_eq!(out.blocked_images, 2);
    }

    /// C-2: cid images resolve from cached inline parts; unknown cids hide.
    #[test]
    fn cid_image_rewritten_to_data_uri_and_unknown_cid_hidden() {
        let mut cid_map = std::collections::HashMap::new();
        cid_map.insert(
            "logo1".to_string(),
            "data:image/png;base64,iVBORw0=".to_string(),
        );
        let out = render_document_opts(
            r#"<img src="cid:logo1"><img src="cid:missing@x">"#,
            &RenderOptions {
                cid_map,
                ..Default::default()
            },
        );
        assert!(
            out.html.contains(r#"src="data:image/png;base64,iVBORw0=""#),
            "{}",
            out.html
        );
        assert!(out.html.contains("data-blocked-img"));
        assert_eq!(out.blocked_images, 0, "inline parts are not remote");
        assert_eq!(out.tracking_count, 0);
    }

    #[test]
    fn html_to_text_drops_css_and_keeps_paragraphs() {
        let t = html_to_text(
            "<html><head><style>.x{color:red}</style></head><body><p>Update your tax info</p><div>Dear&nbsp;Riya &amp; team</div><script>x()</script></body></html>",
        );
        assert_eq!(t, "Update your tax info\nDear Riya & team");
    }

    #[test]
    fn dark_adapt_inverts_only_without_sender_dark_styles() {
        let opts = RenderOptions {
            dark_adapt: true,
            ..Default::default()
        };
        let plain = render_document_opts("<p>x</p>", &opts).html;
        assert!(plain.contains("invert(1)"));
        let aware = render_document_opts(
            "<style>@media (prefers-color-scheme: dark){body{background:#111}}</style><p>x</p>",
            &opts,
        )
        .html;
        assert!(!aware.contains("invert(1)"));
        assert!(aware.contains(r#"content="light dark""#));
        let off = render_document("<p>x</p>").html;
        assert!(off.contains(r#"<meta name="color-scheme" content="light">"#));
    }

    /// V-4.4: the tracked fixture — pixel-shaped image + known tracker domain
    /// both count as trackers; the blocked URL survives only in the
    /// data-blocked-src placeholder.
    #[test]
    fn trackers_are_counted_and_blocked() {
        let out = render_document(
            r#"<img src="https://mailfoogane.a.sendgrid.net/open.gif" width="1" height="1">
               <img src="https://list-manage.com/track.png">"#,
        );
        assert_eq!(out.blocked_images, 2);
        assert_eq!(out.tracking_count, 2);
        let h = &out.html;
        assert!(h.contains("data-blocked-src"), "placeholder present: {h}");
        assert!(!h.contains(" src="), "no live remote src: {h}");
    }

    /// V-4.4: the allowlist override — allowed images are rewritten to the
    /// proxy origin and the CSP gains the proxy as an img-src.
    #[test]
    fn allowed_images_route_through_the_proxy() {
        let out = render_document_opts(
            r#"<img src="https://media.example/photo.jpg" srcset="https://media.example/photo@2x.jpg 2x">
               <img src="https://t.example/px.gif" width="1" height="1">"#,
            &RenderOptions {
                allow_remote_images: true,
                proxy_origin: Some("http://127.0.0.1:4567".into()),
                ..Default::default()
            },
        );
        let h = &out.html;
        assert!(
            h.contains("http://127.0.0.1:4567/img?t="),
            "proxy rewrite: {h}"
        );
        assert!(!h.contains("srcset"), "srcset always dropped: {h}");
        // The tracker pixel stays blocked even when images are allowed.
        assert_eq!(out.blocked_images, 1);
        assert_eq!(out.tracking_count, 1);
        assert!(h.contains("img-src data: http://127.0.0.1:4567"), "{h}");
    }

    /// Allowed without a proxy: direct https load, CSP gains https:.
    #[test]
    fn allowed_images_without_proxy_load_directly() {
        let out = render_document_opts(
            r#"<img src="https://media.example/photo.jpg">"#,
            &RenderOptions {
                allow_remote_images: true,
                proxy_origin: None,
                ..Default::default()
            },
        );
        assert!(out.html.contains("src=\"https://media.example/photo.jpg\""));
        assert!(
            out.html.contains("img-src data: https:"),
            "{h}",
            h = out.html
        );
        assert_eq!(out.blocked_images, 0);
    }

    #[test]
    fn cid_references_stay_dropped() {
        let out = render_document(r#"<img src="cid:logo">"#);
        assert!(!out.html.contains("cid:"));
        assert_eq!(out.blocked_images, 0, "cid is not a remote image");
    }

    #[test]
    fn data_raster_images_and_protocol_relative_urls_render() {
        let out = render_document_opts(
            r#"<img src="data:image/png;base64,iVBORw0="><img src="data:image/svg+xml;base64,PHN2Zz4="><img src="//cdn.example/banner.png"><a href="data:text/html,<script>alert(1)</script>">x</a>"#,
            &RenderOptions {
                allow_remote_images: true,
                proxy_origin: Some("http://127.0.0.1:4567".into()),
                ..Default::default()
            },
        );
        assert!(out.html.contains("data:image/png;base64,iVBORw0="));
        assert!(!out.html.contains("data:image/svg+xml"));
        assert!(!out.html.contains("data:text/html"));
        assert!(out.html.contains("http://127.0.0.1:4567/img?t="));
    }
}
