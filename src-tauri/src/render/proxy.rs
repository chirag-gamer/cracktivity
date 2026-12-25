//! Loopback image-fetch proxy (spec §8.5, D-014): when the user allows
//! remote images (per message or per sender), the reader loads them from
//! this 127.0.0.1-only server, which fetches through the app's HTTP client
//! with no referer and no cookies. The user's IP still reaches the sender —
//! that caveat is stated in-product (NFR-10). Egress: the fetched host is
//! the mail-content host from the image URL (D-015 exception inherent to
//! "Show images"; visible in the Diagnostics host list).

use std::io::{Read, Write};
use std::sync::Arc;

use base64::Engine;

/// Max proxied image size (attachments-style cap; remote images are layout
/// assets, not documents).
const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
/// Concurrent upstream fetches (WebView2 opens ~6 per origin; extra image
/// requests queue instead of immediately returning 503).
const MAX_IN_FLIGHT: usize = 16;
static IN_FLIGHT: (std::sync::Mutex<usize>, std::sync::Condvar) =
    (std::sync::Mutex::new(0), std::sync::Condvar::new());

struct SlotGuard;

impl Drop for SlotGuard {
    fn drop(&mut self) {
        if let Ok(mut active) = IN_FLIGHT.0.lock() {
            *active = active.saturating_sub(1);
            IN_FLIGHT.1.notify_one();
        }
    }
}

fn acquire_slot(shutdown: &std::sync::atomic::AtomicBool) -> Option<SlotGuard> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(25);
    let mut active = IN_FLIGHT.0.lock().ok()?;
    while *active >= MAX_IN_FLIGHT {
        if shutdown.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        let rem = deadline.saturating_duration_since(std::time::Instant::now());
        if rem.is_zero() {
            return None;
        }
        let (guard, timeout) = IN_FLIGHT.1.wait_timeout(active, rem).ok()?;
        active = guard;
        if timeout.timed_out() && *active >= MAX_IN_FLIGHT {
            return None;
        }
    }
    *active += 1;
    Some(SlotGuard)
}

pub struct ImageProxy {
    /// `http://127.0.0.1:<port>` — embedded into rendered documents.
    pub origin: String,
    shutdown: Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for ImageProxy {
    fn drop(&mut self) {
        self.shutdown
            .store(true, std::sync::atomic::Ordering::Relaxed);
        // A connect attempt wakes the accept loop; drop then terminates it.
        let _ = std::net::TcpStream::connect(self.origin.replacen("http://", "", 1));
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Builds the proxied URL embedded in place of a remote image src.
pub fn proxied_url(origin: &str, remote: &str) -> String {
    let target = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(remote.as_bytes());
    let token = proxy_token();
    format!("{origin}/img?t={token}&u={target}")
}

fn proxy_token() -> String {
    use std::sync::OnceLock;
    static TOKEN: OnceLock<String> = OnceLock::new();
    TOKEN
        .get_or_init(|| {
            let mut bytes = [0u8; 24];
            getrandom::fill(&mut bytes).expect("random token");
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
        })
        .clone()
}

/// Starts the proxy on an ephemeral loopback port. Only requests carrying
/// the per-run token are served; everything else gets 403.
pub fn start() -> std::io::Result<ImageProxy> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let shutdown_c = Arc::clone(&shutdown);
    let handle = std::thread::spawn(move || {
        for stream in listener.incoming() {
            if shutdown_c.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let Ok(mut stream) = stream else { continue };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
            // One thread per image; wait for a slot if >MAX_IN_FLIGHT arrive in
            // a single newsletter burst instead of failing images with 503.
            let shutdown_req = Arc::clone(&shutdown_c);
            std::thread::spawn(move || {
                let Some(_slot) = acquire_slot(&shutdown_req) else {
                    let _ = stream.write_all(&respond(503, "busy"));
                    return;
                };
                serve_one(&mut stream);
            });
        }
    });
    Ok(ImageProxy {
        origin: format!("http://127.0.0.1:{port}"),
        shutdown,
        handle: Some(handle),
    })
}

fn serve_one(stream: &mut std::net::TcpStream) {
    let mut buf = [0u8; 8192];
    let mut request = Vec::new();
    // Read until the end of the request head.
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                request.extend_from_slice(&buf[..n]);
                if request.windows(4).any(|w| w == b"\r\n\r\n") || request.len() > 65536 {
                    break;
                }
            }
        }
    }
    let request = String::from_utf8_lossy(&request);
    let Some(request_line) = request.lines().next() else {
        return;
    };
    let response = handle_request(request_line);
    let _ = stream.write_all(&response);
    let _ = stream.flush();
}

/// Full HTTP response as raw bytes. Image bodies are binary and must never
/// pass through a `String` (RC-11: `from_utf8_lossy` corrupted every image).
fn handle_request(request_line: &str) -> Vec<u8> {
    let mut parts = request_line.split_whitespace();
    let _method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");
    let mut token = None;
    let mut target = None;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            match k {
                "t" => token = Some(v.to_string()),
                "u" => target = Some(v.to_string()),
                _ => {}
            }
        }
    }
    if token.as_deref() != Some(proxy_token().as_str()) {
        return respond(403, "forbidden");
    }
    let Some(target) = target.and_then(|t| {
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(t)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
    }) else {
        return respond(400, "bad target");
    };
    let Ok(url) = url::Url::parse(&target) else {
        return respond(400, "bad url");
    };
    if !matches!(url.scheme(), "http" | "https") {
        return respond(400, "unsupported scheme");
    }
    // Plain HTTP image hosts are allowed (newsletters do that); no referer,
    // no cookies, a hard timeout and size cap.
    let config = ureq::config::Config::builder()
        .http_status_as_error(false)
        .max_redirects(5)
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    crate::platform::netlog::record_url(&target);
    let response = match agent
        .get(&target)
        // No Referer header at all (an empty value would still be sent).
        .header(
            "Accept",
            "image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8",
        )
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .call()
    {
        Ok(r) => r,
        Err(_) => return respond(502, "fetch failed"),
    };
    if !response.status().is_success() {
        return respond(502, "upstream error");
    }
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let mut body = Vec::new();
    let mut reader = response
        .into_body()
        .into_reader()
        .take(MAX_IMAGE_BYTES as u64);
    if reader.read_to_end(&mut body).is_err() {
        return respond(502, "fetch failed");
    }
    let final_ct = resolve_image_content_type(&content_type, &body);
    let Some(final_ct) = final_ct else {
        return respond(415, "not an image");
    };
    let mut out = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {final_ct}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(&body);
    out
}

fn resolve_image_content_type(header_ct: &str, bytes: &[u8]) -> Option<String> {
    let lower = header_ct
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if lower.starts_with("image/") {
        return Some(header_ct.to_string());
    }
    if lower.starts_with("text/html")
        || lower == "application/xhtml+xml"
        || lower == "application/json"
    {
        return None;
    }
    // Many CDNs serve images with generic binary/octet-stream or text/plain headers.
    sniff_raster_image(bytes).map(|m| m.to_string())
}

fn sniff_raster_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && matches!(&bytes[8..12], b"avif" | b"avis" | b"mif1" | b"heic")
    {
        Some("image/avif")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        Some("image/x-icon")
    } else {
        let head = std::str::from_utf8(&bytes[..bytes.len().min(512)])
            .ok()?
            .trim_start();
        if head.starts_with("<svg") || (head.starts_with("<?xml") && head.contains("<svg")) {
            Some("image/svg+xml")
        } else {
            None
        }
    }
}

fn respond(code: u16, message: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {code} {message}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{message}",
        message.len()
    )
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxied_urls_carry_token_and_base64_target() {
        let origin = "http://127.0.0.1:1234";
        let url = proxied_url(origin, "https://media.example/p.jpg");
        assert!(url.starts_with("http://127.0.0.1:1234/img?t="));
        let (t, u) = url
            .split_once("t=")
            .map(|(_, rest)| rest.split_once("&u=").unwrap())
            .unwrap();
        assert_eq!(t.len(), 32, "24 random bytes, url-safe base64");
        let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(u)
            .unwrap();
        assert_eq!(decoded, b"https://media.example/p.jpg");
    }

    /// The token gate: an unauthenticated request is refused; a valid token
    /// fetches through to the fixture origin (plain HTTP target allowed).
    #[test]
    fn proxy_serves_only_tokenized_requests() {
        let target_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let target_port = target_listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = target_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 4\r\n\r\nPNG!",
            );
        });

        let proxy = start().unwrap();
        let client = |path: &str| {
            let mut s =
                std::net::TcpStream::connect(proxy.origin.replacen("http://", "", 1)).unwrap();
            s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
                .unwrap();
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            out
        };

        // No token → 403.
        let rejected = client("/img?t=bogus&u=abc");
        assert!(rejected.starts_with("HTTP/1.1 403"), "{rejected}");

        // Valid token → proxied body with the upstream content type.
        let good = proxied_url(
            &proxy.origin,
            &format!("http://127.0.0.1:{target_port}/p.png"),
        );
        let path = &good[good.find("/img").unwrap()..];
        let served = client(path);
        assert!(served.starts_with("HTTP/1.1 200"), "{served}");
        assert!(served.contains("Content-Type: image/png"), "{served}");
        assert!(served.ends_with("PNG!"), "{served}");
    }

    /// RC-11 regression: non-UTF-8 image bytes arrive byte-for-byte.
    #[test]
    fn proxy_serves_binary_bytes_exactly() {
        let payload: &[u8] = &[
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0xFF, 0xFE, 0x00,
        ];
        let target = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = target.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = target.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let mut resp =
                b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 11\r\n\r\n"
                    .to_vec();
            resp.extend_from_slice(payload);
            let _ = s.write_all(&resp);
        });
        let proxy = start().unwrap();
        let good = proxied_url(&proxy.origin, &format!("http://127.0.0.1:{port}/p.png"));
        let path = &good[good.find("/img").unwrap()..];
        let mut s = std::net::TcpStream::connect(proxy.origin.replacen("http://", "", 1)).unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
            .unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let head = String::from_utf8_lossy(&out[..split]);
        assert!(head.contains("Content-Length: 11"), "{head}");
        assert_eq!(&out[split..], payload);
    }

    #[test]
    fn proxy_sniffs_octet_stream_png_and_rejects_html() {
        let png: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
        assert_eq!(
            resolve_image_content_type("application/octet-stream", png).as_deref(),
            Some("image/png")
        );
        assert_eq!(
            resolve_image_content_type("binary/octet-stream", b"\xFF\xD8\xFF\xE0").as_deref(),
            Some("image/jpeg")
        );
        assert_eq!(
            resolve_image_content_type("application/octet-stream", b"<html>nope</html>"),
            None
        );
        assert_eq!(
            resolve_image_content_type("text/html; charset=utf-8", png),
            None
        );
        assert_eq!(
            resolve_image_content_type("text/plain", b"<svg viewBox=\"0 0 10 10\"></svg>")
                .as_deref(),
            Some("image/svg+xml")
        );
        assert_eq!(
            resolve_image_content_type("application/octet-stream", b"\x00\x00\x00\x1cftypavif")
                .as_deref(),
            Some("image/avif")
        );
    }
}
