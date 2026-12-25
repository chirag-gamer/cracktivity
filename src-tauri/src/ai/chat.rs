//! Chat engines (spec §6.2/§6.3): one streaming interface, three wire
//! implementations — llama-server (OpenAI-compatible, loopback), OpenAI/xAI
//! BYO keys (same wire), and Anthropic's native `/v1/messages` SSE (preferred
//! for Anthropic keys — their OpenAI-compat endpoint is not
//! production-grade). Fallback chain per FR-24: the chosen engine fails →
//! local model (if enabled) with a visible notice; never silent cloud
//! fallback.

use std::io::{BufRead, BufReader, Read};

use secrecy::{ExposeSecret, SecretString};

fn log_host(base_or_url: &str) {
    crate::platform::netlog::record_url(base_or_url);
}

/// One HTTP agent shape for every AI call (A-3): bounded connect and
/// time-to-first-byte so a dead endpoint fails in seconds instead of leaving
/// "Summarizing…" disabled for minutes; generous total for slow streams.
/// HTTP errors are returned as responses so their bodies reach the user.
pub(crate) fn ai_agent() -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::config::Config::builder()
            .http_status_as_error(false)
            .timeout_connect(Some(std::time::Duration::from_secs(15)))
            .timeout_recv_response(Some(std::time::Duration::from_secs(90)))
            .timeout_global(Some(std::time::Duration::from_secs(300)))
            .build(),
    )
}

/// `API error <status>: <provider message>` from a non-2xx body. Handles the
/// OpenAI/Anthropic `error.message` shape, `{"detail": …}` (ChatGPT direct
/// admission), `{"message": …}` (gateways such as the one answering
/// "Application not found") and plain text.
pub(crate) fn http_error(status: u16, body: &str) -> ChatError {
    let detail = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            let code = v["error"]["code"].as_str().map(str::to_string);
            let msg = v["error"]["message"]
                .as_str()
                .or_else(|| v["error"].as_str())
                .or_else(|| v["detail"].as_str())
                .or_else(|| v["message"].as_str())
                .map(str::to_string);
            match (code, msg) {
                (Some(c), Some(m)) => Some(format!("{m} [{c}]")),
                (None, Some(m)) => Some(m),
                (Some(c), None) => Some(c),
                _ => None,
            }
        })
        .unwrap_or_else(|| body.trim().chars().take(300).collect());
    if detail.is_empty() {
        ChatError(format!("API error {status}"))
    } else {
        ChatError(format!("API error {status}: {detail}"))
    }
}

/// Reads whole SSE lines from a byte stream, decoding UTF-8 per *line* so a
/// multi-byte character split across reads is never mangled (RC-18).
pub(crate) struct SseLines<R: Read> {
    inner: R,
    buf: Vec<u8>,
    eof: bool,
}

impl<R: Read> SseLines<R> {
    pub(crate) fn new(inner: R) -> Self {
        SseLines {
            inner,
            buf: Vec::new(),
            eof: false,
        }
    }

    pub(crate) fn next_line(&mut self) -> Result<Option<String>, ChatError> {
        loop {
            if let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
                let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(Some(String::from_utf8_lossy(&line).into_owned()));
            }
            if self.eof {
                if self.buf.is_empty() {
                    return Ok(None);
                }
                let rest = std::mem::take(&mut self.buf);
                return Ok(Some(String::from_utf8_lossy(&rest).into_owned()));
            }
            let mut chunk = [0u8; 8192];
            let n = self
                .inner
                .read(&mut chunk)
                .map_err(|e| ChatError(format!("stream read: {e}")))?;
            if n == 0 {
                self.eof = true;
            } else {
                self.buf.extend_from_slice(&chunk[..n]);
            }
        }
    }
}

/// Anthropic native endpoint (V-5.2 audit pin: host is in the netlog
/// inventory; the test asserts it).
pub(crate) const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1/messages";
/// Plan-backed inference endpoint (Sign in with ChatGPT, D-047): the docs
/// pin this URL and `store: false` / `stream: true` for OAuth tokens.
pub(crate) const RESPONSES_URL: &str = "https://api.openai.com/v1/responses";

#[derive(Debug, Clone)]
pub struct Msg {
    /// "system" | "user" | "assistant"
    pub role: &'static str,
    pub content: String,
}

impl Msg {
    pub fn system(content: impl Into<String>) -> Self {
        Msg {
            role: "system",
            content: content.into(),
        }
    }
    pub fn user(content: impl Into<String>) -> Self {
        Msg {
            role: "user",
            content: content.into(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ChatError(pub String);

/// A streaming chat engine: calls `on_delta` per text fragment and returns
/// the full text. Blocking (drivers run off the async runtime).
pub trait ChatEngine {
    fn stream_chat(
        &self,
        msgs: &[Msg],
        on_delta: &mut dyn FnMut(&str),
    ) -> Result<String, ChatError>;
}

/// Which BYO/local engine to use for a task (spec §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineKind {
    Local,
    OpenAi,
    Anthropic,
    Xai,
    ChatGpt,
}

impl EngineKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "local" => Some(EngineKind::Local),
            "openai" => Some(EngineKind::OpenAi),
            "anthropic" => Some(EngineKind::Anthropic),
            "xai" => Some(EngineKind::Xai),
            "chatgpt" => Some(EngineKind::ChatGpt),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            EngineKind::Local => "local",
            EngineKind::OpenAi => "openai",
            EngineKind::Anthropic => "anthropic",
            EngineKind::Xai => "xai",
            EngineKind::ChatGpt => "chatgpt",
        }
    }

    /// Default model id per engine (the user can override in Settings).
    pub fn default_model(self) -> &'static str {
        match self {
            EngineKind::Local => "local",
            EngineKind::OpenAi => "gpt-4o-mini",
            EngineKind::Anthropic => "claude-3-5-haiku-latest",
            EngineKind::Xai => "grok-2-latest",
            // Discovered at sign-in (siwc::pick_model) and stored; this
            // static default is only a last resort.
            EngineKind::ChatGpt => "gpt-4.1-mini",
        }
    }
}

/// Sign in with ChatGPT engine (D-047): OAuth access token against the
/// Responses API. Body is `model` + `input` with `store: false` and
/// `stream: true` exactly as the docs' contract requires; text arrives in
/// `response.output_text.delta` events and only `response.completed` ends
/// the stream (`response.failed` / `response.incomplete` are errors).
#[derive(Clone)]
pub struct Responses {
    pub access: secrecy::SecretString,
    pub model: String,
}

impl Responses {
    pub fn new(access: SecretString, model: &str) -> Self {
        Responses {
            access,
            model: model.to_string(),
        }
    }

    fn request_body(&self, msgs: &[Msg]) -> String {
        let input: Vec<serde_json::Value> = msgs
            .iter()
            .map(|m| {
                let role = if m.role == "system" {
                    "developer"
                } else {
                    m.role
                };
                serde_json::json!({ "role": role, "content": m.content })
            })
            .collect();
        // OpenAI Responses SIWC contract forbids `temperature`, `top_p`,
        // `max_output_tokens`, and `previous_response_id`.
        serde_json::json!({
            "model": self.model,
            "input": input,
            "store": false,
            "stream": true,
        })
        .to_string()
    }
}

impl ChatEngine for Responses {
    fn stream_chat(
        &self,
        msgs: &[Msg],
        on_delta: &mut dyn FnMut(&str),
    ) -> Result<String, ChatError> {
        log_host(RESPONSES_URL);
        let response = ai_agent()
            .post(RESPONSES_URL)
            .header(
                "Authorization",
                &format!("Bearer {}", self.access.expose_secret()),
            )
            .header("Content-Type", "application/json")
            .send(self.request_body(msgs))
            .map_err(|e| ChatError(format!("connection failed: {e}")))?;
        let status = response.status().as_u16();
        let mut reader = response.into_body().into_reader();
        if !(200..300).contains(&status) {
            let mut body = String::new();
            let _ = reader.read_to_string(&mut body);
            return Err(http_error(status, &body));
        }
        parse_responses_sse(reader, on_delta)
    }
}

/// Responses API SSE (SIWC contract): text in `response.output_text.delta`;
/// only `response.completed` is success; `response.failed`/`incomplete` and
/// `error` events carry the documented `subscription_sharing_*` codes, which
/// are kept in the message for the UI's error mapping.
pub fn parse_responses_sse(
    reader: impl Read,
    on_delta: &mut dyn FnMut(&str),
) -> Result<String, ChatError> {
    let mut lines = SseLines::new(reader);
    let mut full = String::new();
    while let Some(line) = lines.next_line()? {
        let Some(data) = line.strip_prefix("data:").map(str::trim) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(data) else {
            continue;
        };
        match v["type"].as_str() {
            Some("response.output_text.delta") => {
                if let Some(d) = v["delta"].as_str() {
                    full.push_str(d);
                    on_delta(d);
                }
            }
            Some("response.completed") => return Ok(full),
            Some("error") => {
                let msg = v["error"]["message"]
                    .as_str()
                    .or_else(|| v["message"].as_str())
                    .unwrap_or("stream error");
                let code = v["error"]["code"].as_str().or_else(|| v["code"].as_str());
                return Err(ChatError(match code {
                    Some(c) => format!("Responses API error: {msg} [{c}]"),
                    None => format!("Responses API error: {msg}"),
                }));
            }
            Some("response.failed") | Some("response.incomplete") => {
                let reason = v["response"]["status"].as_str().unwrap_or("failed");
                let detail = v["response"]["error"]["message"]
                    .as_str()
                    .or_else(|| v["response"]["incomplete_details"]["reason"].as_str())
                    .unwrap_or("unknown");
                return Err(ChatError(match v["response"]["error"]["code"].as_str() {
                    Some(c) => format!("Responses API {reason}: {detail} [{c}]"),
                    None => format!("Responses API {reason}: {detail}"),
                }));
            }
            _ => {}
        }
    }
    Err(ChatError("stream ended before response.completed".into()))
}

/// OpenAI-compatible chat completions (llama-server, api.openai.com,
/// api.x.ai). `api_key` is empty for the local sidecar... no: llama-server
/// runs with a per-run key, so callers always supply one.
#[derive(Clone)]
pub struct OpenAiCompat {
    pub base_url: String,
    pub api_key: secrecy::SecretString,
    pub model: String,
}

impl OpenAiCompat {
    pub fn openai(key: &str, model: &str) -> Self {
        OpenAiCompat {
            base_url: "https://api.openai.com".into(),
            api_key: secrecy::SecretString::from(key.to_string()),
            model: model.to_string(),
        }
    }

    pub fn xai(key: &str, model: &str) -> Self {
        OpenAiCompat {
            base_url: "https://api.x.ai".into(),
            api_key: secrecy::SecretString::from(key.to_string()),
            model: model.to_string(),
        }
    }

    pub fn chatgpt(access: SecretString, model: &str) -> Self {
        OpenAiCompat {
            base_url: "https://api.openai.com".into(),
            api_key: access,
            model: model.to_string(),
        }
    }

    pub fn local(port: u16, key: &str) -> Self {
        OpenAiCompat {
            base_url: format!("http://127.0.0.1:{port}"),
            api_key: secrecy::SecretString::from(key.to_string()),
            model: "local".into(),
        }
    }

    pub fn custom(base_url: &str, key: &str, model: &str) -> Self {
        OpenAiCompat {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: secrecy::SecretString::from(key.to_string()),
            model: model.to_string(),
        }
    }

    fn request_body(&self, msgs: &[Msg]) -> String {
        let messages: Vec<serde_json::Value> = msgs
            .iter()
            .map(|m| serde_json::json!({ "role": m.role, "content": m.content }))
            .collect();
        serde_json::json!({
            "model": self.model,
            "messages": messages,
            "stream": true,
        })
        .to_string()
    }
}

/// Strips URL userinfo (`user:pass@`), query strings (`?key=...`), and
/// fragments (`#...`) before recording an endpoint URL in error messages or
/// diagnostic logs so embedded credentials never leak into logs or issue reports.
pub fn sanitize_url_for_log(raw: &str) -> String {
    match url::Url::parse(raw.trim()) {
        Ok(mut parsed) => {
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
            parsed.set_query(None);
            parsed.set_fragment(None);
            parsed.to_string()
        }
        Err(_) => "<invalid-url>".to_string(),
    }
}

/// Returns `true` only when `base_url`'s parsed host matches `expected`
/// exactly (case-insensitive). Substring matching would misroute custom
/// endpoints that merely embed a provider domain in their path (e.g. a
/// self-hosted proxy at `https://proxy.example.com/generativelanguage.googleapis.com/v1beta`).
fn host_is(base_url: &str, expected: &str) -> bool {
    url::Url::parse(base_url.trim())
        .ok()
        .and_then(|u| u.host_str().map(|h| h.eq_ignore_ascii_case(expected)))
        .unwrap_or(false)
}

/// Normalizes a provider base URL (`https://api.openai.com`,
/// `https://api.openai.com/v1`, `https://openrouter.ai/api/v1`,
/// `https://generativelanguage.googleapis.com/v1beta/openai`, etc.) into its
/// chat completions endpoint.
pub fn resolve_completions_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        return trimmed.to_string();
    }
    let base = trimmed
        .strip_suffix("/models")
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    if host_is(base, "generativelanguage.googleapis.com") && base.ends_with("/v1beta") {
        format!("{base}/openai/chat/completions")
    } else if base.ends_with("/v1") || base.ends_with("/openai") || base.ends_with("/api/v3") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    }
}

/// Normalizes a provider base URL into its `/models` discovery endpoint
/// according to wire format (`is_anthropic = true` for Anthropic native
/// endpoints, `false` for OpenAI-compatible endpoints including Gemini's
/// `/v1beta/openai` layer).
pub fn resolve_models_url(base_url: &str, is_anthropic: bool) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if is_anthropic {
        let without_msgs = trimmed
            .strip_suffix("/v1/messages")
            .or_else(|| trimmed.strip_suffix("/messages"))
            .unwrap_or(trimmed)
            .trim_end_matches('/');
        if without_msgs.ends_with("/models") {
            without_msgs.to_string()
        } else if without_msgs.ends_with("/v1") {
            format!("{without_msgs}/models")
        } else {
            format!("{without_msgs}/v1/models")
        }
    } else {
        let base = trimmed
            .strip_suffix("/chat/completions")
            .or_else(|| trimmed.strip_suffix("/completions"))
            .unwrap_or(trimmed)
            .trim_end_matches('/');
        if base.ends_with("/models") {
            base.to_string()
        } else if host_is(base, "generativelanguage.googleapis.com") {
            if base.ends_with("/v1beta/openai") || base.ends_with("/openai") {
                format!("{base}/models")
            } else if base.ends_with("/v1beta") {
                format!("{base}/openai/models")
            } else {
                format!("{base}/v1beta/openai/models")
            }
        } else if base.ends_with("/v1") || base.ends_with("/openai") || base.ends_with("/api/v3") {
            format!("{base}/models")
        } else {
            format!("{base}/v1/models")
        }
    }
}

/// One discovered model with whatever limits/capabilities the server
/// reports (A-5). Unknown fields stay `None`/empty — never guessed.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ModelInfo {
    pub id: String,
    pub context_length: Option<u32>,
    pub max_output_tokens: Option<u32>,
    /// Subset of `tools`, `vision`, `reasoning` reported by the server.
    pub capabilities: Vec<String>,
}

impl ModelInfo {
    pub fn bare(id: &str) -> Self {
        ModelInfo {
            id: id.to_string(),
            context_length: None,
            max_output_tokens: None,
            capabilities: Vec::new(),
        }
    }
}

fn as_u32(v: &serde_json::Value) -> Option<u32> {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .filter(|n| *n > 0 && *n <= u32::MAX as u64)
        .map(|n| n as u32)
}

/// Parses one `/models` entry across the shapes in use (CONFIRMED against
/// their docs): OpenAI (`id`), vLLM (`max_model_len`), OpenRouter
/// (`context_length`, `top_provider.max_completion_tokens`,
/// `supported_parameters`, `architecture.input_modalities`), LM Studio
/// (`loaded_context_length` / `max_context_length`), Ollama-style
/// `capabilities`, Gemini (`models/…` ids, `inputTokenLimit`).
pub fn parse_model_entry(item: &serde_json::Value) -> Option<ModelInfo> {
    let raw_id = item["id"].as_str().or_else(|| item["name"].as_str())?;
    let id = raw_id.strip_prefix("models/").unwrap_or(raw_id).trim();
    if id.is_empty() {
        return None;
    }
    let context_length = [
        &item["loaded_context_length"],
        &item["context_length"],
        &item["max_model_len"],
        &item["max_context_length"],
        &item["context_window"],
        &item["inputTokenLimit"],
        &item["top_provider"]["context_length"],
    ]
    .into_iter()
    .find_map(as_u32);
    let max_output_tokens = [
        &item["top_provider"]["max_completion_tokens"],
        &item["max_output_tokens"],
        &item["outputTokenLimit"],
    ]
    .into_iter()
    .find_map(as_u32);
    let mut caps: Vec<String> = Vec::new();
    let mut push = |c: &str| {
        if !caps.iter().any(|x| x == c) {
            caps.push(c.to_string());
        }
    };
    for p in item["supported_parameters"]
        .as_array()
        .into_iter()
        .flatten()
    {
        match p.as_str() {
            Some("tools") | Some("tool_choice") => push("tools"),
            Some("reasoning") | Some("include_reasoning") => push("reasoning"),
            _ => {}
        }
    }
    for m in item["architecture"]["input_modalities"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if m.as_str() == Some("image") {
            push("vision");
        }
    }
    for c in item["capabilities"].as_array().into_iter().flatten() {
        match c.as_str() {
            Some("tools") | Some("tool_use") => push("tools"),
            Some("vision") => push("vision"),
            Some("thinking") | Some("reasoning") => push("reasoning"),
            _ => {}
        }
    }
    Some(ModelInfo {
        id: id.to_string(),
        context_length,
        max_output_tokens,
        capabilities: caps,
    })
}

fn discovery_agent(timeout_secs: u64) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::config::Config::builder()
            .http_status_as_error(false)
            .timeout_connect(Some(std::time::Duration::from_secs(10)))
            .timeout_global(Some(std::time::Duration::from_secs(timeout_secs)))
            .build(),
    )
}

/// Best-effort JSON GET/POST against the *same origin* (no new hosts).
fn probe_json(url: &str, auth: &str, body: Option<serde_json::Value>) -> Option<serde_json::Value> {
    let agent = discovery_agent(5);
    let resp = match body {
        Some(b) => {
            let mut r = agent.post(url).header("Content-Type", "application/json");
            if !auth.is_empty() {
                r = r.header("Authorization", &format!("Bearer {auth}"));
            }
            r.send(b.to_string()).ok()?
        }
        None => {
            let mut r = agent.get(url);
            if !auth.is_empty() {
                r = r.header("Authorization", &format!("Bearer {auth}"));
            }
            r.call().ok()?
        }
    };
    if !resp.status().is_success() {
        return None;
    }
    serde_json::from_str(&resp.into_body().read_to_string().ok()?).ok()
}

/// Fills missing context lengths from server-specific endpoints on the same
/// origin: llama.cpp `/props` (`default_generation_settings.n_ctx`),
/// LM Studio `/api/v0/models`, Ollama `/api/show` (`model_info.*.context_length`).
fn enrich_context(base_url: &str, api_key: &str, models: &mut [ModelInfo]) {
    if models.iter().all(|m| m.context_length.is_some()) {
        return;
    }
    let Ok(parsed) = url::Url::parse(base_url) else {
        return;
    };
    let origin = parsed.origin().ascii_serialization();
    if let Some(n) = probe_json(&format!("{origin}/props"), api_key, None)
        .and_then(|v| as_u32(&v["default_generation_settings"]["n_ctx"]))
    {
        for m in models.iter_mut().filter(|m| m.context_length.is_none()) {
            m.context_length = Some(n);
        }
        return;
    }
    if let Some(v) = probe_json(&format!("{origin}/api/v0/models"), api_key, None) {
        for entry in v["data"].as_array().into_iter().flatten() {
            if let Some(info) = parse_model_entry(entry) {
                if let Some(m) = models.iter_mut().find(|m| m.id == info.id) {
                    m.context_length = m.context_length.or(info.context_length);
                }
            }
        }
    }
    for m in models
        .iter_mut()
        .filter(|m| m.context_length.is_none())
        .take(5)
    {
        if let Some(v) = probe_json(
            &format!("{origin}/api/show"),
            api_key,
            Some(serde_json::json!({ "model": m.id })),
        ) {
            m.context_length = v["model_info"].as_object().and_then(|o| {
                o.iter()
                    .find(|(k, _)| k.ends_with(".context_length"))
                    .and_then(|(_, n)| as_u32(n))
            });
            for c in v["capabilities"].as_array().into_iter().flatten() {
                let c = match c.as_str() {
                    Some("tools") => "tools",
                    Some("vision") => "vision",
                    Some("thinking") => "reasoning",
                    _ => continue,
                };
                if !m.capabilities.iter().any(|x| x == c) {
                    m.capabilities.push(c.into());
                }
            }
        }
    }
}

/// Queries an OpenAI-compatible `/models` endpoint (or Anthropic `/v1/models`)
/// to test connectivity and discover models with their limits. Errors carry
/// the HTTP status and the server's own message (e.g. a gateway's
/// "Application not found"), never a bare code.
pub fn fetch_provider_models(
    base_url: &str,
    api_key: &str,
    is_anthropic: bool,
) -> Result<Vec<ModelInfo>, ChatError> {
    let url = resolve_models_url(base_url, is_anthropic);
    let safe_url = sanitize_url_for_log(&url);
    log_host(&url);
    let mut req = discovery_agent(20)
        .get(&url)
        .header("Accept", "application/json");
    if is_anthropic {
        if !api_key.trim().is_empty() {
            req = req.header("x-api-key", api_key.trim());
        }
        req = req.header("anthropic-version", "2023-06-01");
    } else if !api_key.trim().is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", api_key.trim()));
    }
    let response = req.call().map_err(|e| {
        let msg = format!("connection failed ({safe_url}): {e}");
        crate::platform::applog::record("error", format!("model discovery failed: {msg}"));
        ChatError(msg)
    })?;
    let status = response.status().as_u16();
    let body_str = response
        .into_body()
        .read_to_string()
        .map_err(|e| ChatError(format!("read models response: {e}")))?;
    if !(200..300).contains(&status) {
        let err = http_error(status, &body_str);
        let msg = format!("{} — {safe_url}", err.0);
        crate::platform::applog::record("error", format!("model discovery failed: {msg}"));
        return Err(ChatError(msg));
    }
    let v: serde_json::Value = serde_json::from_str(&body_str)
        .map_err(|e| ChatError(format!("invalid JSON from {safe_url}: {e}")))?;
    let mut models: Vec<ModelInfo> = v["data"]
        .as_array()
        .or_else(|| v["models"].as_array())
        .into_iter()
        .flatten()
        .filter_map(parse_model_entry)
        .collect();
    if !is_anthropic {
        enrich_context(base_url, api_key.trim(), &mut models);
    }
    Ok(models)
}

impl ChatEngine for OpenAiCompat {
    fn stream_chat(
        &self,
        msgs: &[Msg],
        on_delta: &mut dyn FnMut(&str),
    ) -> Result<String, ChatError> {
        let url = resolve_completions_url(&self.base_url);
        let safe_url = sanitize_url_for_log(&url);
        log_host(&self.base_url);
        let mut req = ai_agent()
            .post(&url)
            .header("Content-Type", "application/json");
        if !self.api_key.expose_secret().trim().is_empty() {
            req = req.header(
                "Authorization",
                &format!("Bearer {}", self.api_key.expose_secret()),
            );
        }
        let response = req.send(self.request_body(msgs)).map_err(|e| {
            let msg = format!("connection failed ({safe_url}): {e}");
            crate::platform::applog::record("error", format!("AI chat error: {msg}"));
            ChatError(msg)
        })?;
        let status = response.status().as_u16();
        let mut reader = response.into_body().into_reader();
        if !(200..300).contains(&status) {
            let mut body = String::new();
            let _ = reader.read_to_string(&mut body);
            let err = http_error(status, &body);
            let err = ChatError(format!("{} ({safe_url}, model={})", err.0, self.model));
            crate::platform::applog::record("error", format!("AI chat error: {}", err.0));
            return Err(err);
        }
        parse_openai_sse(reader, on_delta)
    }
}

/// OpenAI chat-completions SSE: `data: {…choices[0].delta.content…}` lines,
/// terminated by `data: [DONE]`. Extracted for the L7 wire-contract tests.
pub fn parse_openai_sse(
    reader: impl std::io::Read,
    on_delta: &mut dyn FnMut(&str),
) -> Result<String, ChatError> {
    let mut full = String::new();
    let mut saw_reasoning = false;
    let mut finish_reason: Option<String> = None;
    for line in BufReader::new(reader).lines() {
        let line = line.map_err(|e| ChatError(format!("stream read: {e}")))?;
        let trimmed = line.trim();
        let Some(data) = trimmed.strip_prefix("data:").map(str::trim) else {
            // Handle non-SSE JSON payload returned with 200 status by some proxies
            if trimmed.starts_with('{') {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
                    if let Some(err_msg) = v["error"]["message"]
                        .as_str()
                        .or_else(|| v["error"].as_str())
                    {
                        return Err(ChatError(format!("API error: {err_msg}")));
                    }
                    if let Some(content) = v["choices"][0]["message"]["content"].as_str() {
                        if !content.is_empty() {
                            on_delta(content);
                            full.push_str(content);
                        }
                    }
                }
            }
            continue;
        };
        if data == "[DONE]" {
            break;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(data) else {
            continue;
        };
        if let Some(err_msg) = v["error"]["message"]
            .as_str()
            .or_else(|| v["error"].as_str())
        {
            return Err(ChatError(format!("API stream error: {err_msg}")));
        }
        if let Some(fr) = v["choices"][0]["finish_reason"].as_str() {
            finish_reason = Some(fr.to_string());
        }
        let delta_obj = &v["choices"][0]["delta"];
        if delta_obj["reasoning"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
            || delta_obj["reasoning_content"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        {
            saw_reasoning = true;
        }
        if let Some(delta) = delta_obj["content"]
            .as_str()
            .or_else(|| v["choices"][0]["message"]["content"].as_str())
        {
            if !delta.is_empty() {
                on_delta(delta);
                full.push_str(delta);
            }
        }
    }
    if full.is_empty() {
        if finish_reason.as_deref() == Some("length") {
            return Err(ChatError(
                "model reached its token limit before producing reply text".into(),
            ));
        }
        if saw_reasoning {
            return Err(ChatError(
                "model emitted reasoning tokens without final reply text".into(),
            ));
        }
    }
    Ok(full)
}

/// Anthropic native `/v1/messages` SSE (spec §6.3: preferred for Anthropic
/// keys). Events carry `content_block_delta` with `delta.text`.
#[derive(Clone)]
pub struct Anthropic {
    pub base_url: String,
    pub api_key: secrecy::SecretString,
    pub model: String,
    /// anthropic-version date (the current stable header value).
    pub version: &'static str,
}

pub fn resolve_anthropic_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "https://api.anthropic.com" {
        ANTHROPIC_URL.to_string()
    } else if trimmed.ends_with("/v1/messages") || trimmed.ends_with("/messages") {
        trimmed.to_string()
    } else if trimmed.ends_with("/v1") {
        format!("{trimmed}/messages")
    } else {
        format!("{trimmed}/v1/messages")
    }
}

impl Anthropic {
    pub fn new(key: &str, model: &str) -> Self {
        Anthropic {
            base_url: ANTHROPIC_URL.into(),
            api_key: secrecy::SecretString::from(key.to_string()),
            model: model.to_string(),
            version: "2023-06-01",
        }
    }

    pub fn with_base_url(base_url: &str, key: &str, model: &str) -> Self {
        Anthropic {
            base_url: resolve_anthropic_url(base_url),
            api_key: secrecy::SecretString::from(key.to_string()),
            model: model.to_string(),
            version: "2023-06-01",
        }
    }

    fn request_body(&self, msgs: &[Msg]) -> String {
        // The system prompt moves to its own field; messages alternate user/
        // assistant only.
        let system: Vec<String> = msgs
            .iter()
            .filter(|m| m.role == "system")
            .map(|m| m.content.clone())
            .collect();
        let messages: Vec<serde_json::Value> = msgs
            .iter()
            .filter(|m| m.role != "system")
            .map(|m| serde_json::json!({ "role": m.role, "content": m.content }))
            .collect();
        serde_json::json!({
            "model": self.model,
            "max_tokens": 1024,
            "stream": true,
            "system": system.join("\n\n"),
            "messages": messages,
        })
        .to_string()
    }
}

impl ChatEngine for Anthropic {
    fn stream_chat(
        &self,
        msgs: &[Msg],
        on_delta: &mut dyn FnMut(&str),
    ) -> Result<String, ChatError> {
        let url = resolve_anthropic_url(&self.base_url);
        let safe_url = sanitize_url_for_log(&url);
        log_host(&url);
        let response = ai_agent()
            .post(&url)
            .header("x-api-key", self.api_key.expose_secret())
            .header("anthropic-version", self.version)
            .header("Content-Type", "application/json")
            .send(self.request_body(msgs))
            .map_err(|e| {
                let msg = format!("connection failed ({safe_url}): {e}");
                crate::platform::applog::record("error", format!("Anthropic AI error: {msg}"));
                ChatError(msg)
            })?;
        let status = response.status().as_u16();
        let mut reader = response.into_body().into_reader();
        if !(200..300).contains(&status) {
            let mut body = String::new();
            let _ = reader.read_to_string(&mut body);
            let err = http_error(status, &body);
            let err = ChatError(format!("{} ({safe_url}, model={})", err.0, self.model));
            crate::platform::applog::record("error", format!("Anthropic AI error: {}", err.0));
            return Err(err);
        }
        parse_anthropic_sse(reader, on_delta)
    }
}

/// Anthropic SSE: `data: {…}` lines whose JSON `type` selects the event;
/// text lives in `content_block_delta` → `delta.text`. Extracted for the L7
/// wire-contract tests.
pub fn parse_anthropic_sse(
    reader: impl std::io::Read,
    on_delta: &mut dyn FnMut(&str),
) -> Result<String, ChatError> {
    let mut full = String::new();
    for line in BufReader::new(reader).lines() {
        let line = line.map_err(|e| ChatError(format!("stream read: {e}")))?;
        let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(data) else {
            continue;
        };
        if v["type"] == "error" {
            let msg = v["error"]["message"]
                .as_str()
                .unwrap_or("Anthropic stream error");
            return Err(ChatError(msg.to_string()));
        }
        if v["type"] == "content_block_delta" {
            if let Some(text) = v["delta"]["text"].as_str() {
                if !text.is_empty() {
                    on_delta(text);
                    full.push_str(text);
                }
            }
        } else if v["type"] == "message_stop" {
            break;
        }
    }
    Ok(full)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_models_extracts_context_from_vllm_openrouter_lmstudio_shapes() {
        let vllm = serde_json::json!({"id":"Qwen/Qwen3-8B","object":"model","max_model_len":32768});
        let openrouter = serde_json::json!({"id":"qwen/qwen3-8b","context_length":131072,
            "top_provider":{"context_length":131072,"max_completion_tokens":8192},
            "supported_parameters":["tools","reasoning","max_tokens"],
            "architecture":{"input_modalities":["text","image"]}});
        let lmstudio = serde_json::json!({"id":"qwen3-8b","max_context_length":40960,"loaded_context_length":8192});
        let gemini =
            serde_json::json!({"name":"models/gemini-2.5-flash","inputTokenLimit":1048576});
        let a = parse_model_entry(&vllm).unwrap();
        assert_eq!(
            (a.id.as_str(), a.context_length),
            ("Qwen/Qwen3-8B", Some(32768))
        );
        let b = parse_model_entry(&openrouter).unwrap();
        assert_eq!(b.context_length, Some(131072));
        assert_eq!(b.max_output_tokens, Some(8192));
        assert_eq!(b.capabilities, vec!["tools", "reasoning", "vision"]);
        let c = parse_model_entry(&lmstudio).unwrap();
        assert_eq!(
            c.context_length,
            Some(8192),
            "loaded window wins over model max"
        );
        let d = parse_model_entry(&gemini).unwrap();
        assert_eq!(
            (d.id.as_str(), d.context_length),
            ("gemini-2.5-flash", Some(1048576))
        );
        let plain = parse_model_entry(&serde_json::json!({"id":"kimi-k2.6"})).unwrap();
        assert_eq!(plain, ModelInfo::bare("kimi-k2.6"));
    }

    /// RC-4: a gateway 404 must surface its message, not a bare code.
    #[test]
    fn http_error_keeps_provider_message() {
        let e = http_error(
            404,
            r#"{"status":"error","code":404,"message":"Application not found"}"#,
        );
        assert_eq!(e.0, "API error 404: Application not found");
        let e = http_error(
            429,
            r#"{"error":{"message":"Usage limit","code":"subscription_sharing_usage_limit_exceeded"}}"#,
        );
        assert!(e.0.contains("[subscription_sharing_usage_limit_exceeded]"));
        let e = http_error(503, r#"{"detail":"Direct routing unavailable"}"#);
        assert!(e.0.ends_with("Direct routing unavailable"));
        assert_eq!(http_error(500, "").0, "API error 500");
    }

    /// RC-18: a multi-byte character split across reads arrives intact.
    #[test]
    fn sse_decoder_handles_utf8_split_across_reads() {
        struct Chunks(Vec<Vec<u8>>);
        impl Read for Chunks {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                if self.0.is_empty() {
                    return Ok(0);
                }
                let c = self.0.remove(0);
                out[..c.len()].copy_from_slice(&c);
                Ok(c.len())
            }
        }
        let line =
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"café\"}\n".as_bytes();
        let split = line.iter().position(|b| *b == 0xC3).unwrap() + 1; // inside "é"
        let done = b"data: {\"type\":\"response.completed\"}\n".to_vec();
        let reader = Chunks(vec![line[..split].to_vec(), line[split..].to_vec(), done]);
        let mut got = String::new();
        let full = parse_responses_sse(reader, &mut |d| got.push_str(d)).unwrap();
        assert_eq!(full, "café");
        assert_eq!(got, "café");
    }

    #[test]
    fn responses_failed_event_keeps_documented_code() {
        let body = "data: {\"type\":\"response.failed\",\"response\":{\"status\":\"failed\",\"error\":{\"code\":\"subscription_sharing_user_not_eligible\",\"message\":\"Not eligible\"}}}\n";
        let err = parse_responses_sse(body.as_bytes(), &mut |_| {}).unwrap_err();
        assert!(
            err.0.contains("[subscription_sharing_user_not_eligible]"),
            "{}",
            err.0
        );
    }

    /// V-5.2 audit pin: BYO engine endpoints stay on the inventoried hosts.
    #[test]
    fn byo_endpoints_stay_on_inventored_hosts() {
        let openai = OpenAiCompat::openai("k", "m");
        assert!(openai
            .base_url
            .contains(crate::platform::netlog::HOST_OPENAI));
        let xai = OpenAiCompat::xai("k", "m");
        assert!(xai.base_url.contains(crate::platform::netlog::HOST_XAI));
        assert!(ANTHROPIC_URL.contains(crate::platform::netlog::HOST_ANTHROPIC));
    }

    /// L7 wire-contract: OpenAI chunk shape, delta extraction, [DONE] end.
    #[test]
    fn openai_sse_contract() {
        let stream = b"data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n\
                      data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n\
                      data: [DONE]\n\n";
        let mut pieces = Vec::new();
        let full = parse_openai_sse(&stream[..], &mut |d| pieces.push(d.to_string())).unwrap();
        assert_eq!(full, "Hello");
        assert_eq!(pieces, vec!["Hel", "lo"]);
    }

    #[test]
    fn openai_sse_reasoning_then_content_and_endpoint_models_suffix() {
        assert_eq!(
            resolve_completions_url("http://198.51.100.42:8000/v1/models"),
            "http://198.51.100.42:8000/v1/chat/completions"
        );
        assert_eq!(
            resolve_completions_url("http://198.51.100.42:8000/models/"),
            "http://198.51.100.42:8000/v1/chat/completions"
        );
        assert_eq!(
            resolve_completions_url(
                "https://generativelanguage.googleapis.com/v1beta/openai/models"
            ),
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );

        let stream =
            b"data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"\"}}]}\n\n\
                      data: {\"choices\":[{\"delta\":{\"reasoning\":\"Thinking...\"}}]}\n\n\
                      data: {\"choices\":[{\"delta\":{\"content\":\"Hi there\"}}]}\n\n\
                      data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
                      data: [DONE]\n\n";
        let mut pieces = Vec::new();
        let full = parse_openai_sse(&stream[..], &mut |d| pieces.push(d.to_string())).unwrap();
        assert_eq!(full, "Hi there");
        assert_eq!(pieces, vec!["Hi there"]);

        let truncated_reasoning = b"data: {\"choices\":[{\"delta\":{\"reasoning\":\"Thinking\"}}]}\n\n\
                                   data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\n\
                                   data: [DONE]\n\n";
        let err = parse_openai_sse(&truncated_reasoning[..], &mut |_| {}).unwrap_err();
        assert!(err.0.contains("token limit"), "err: {}", err.0);
    }

    /// L7 wire-contract: Anthropic event flow — only text deltas surface.
    #[test]
    fn anthropic_sse_contract() {
        let stream = b"event: message_start\n\
                      data: {\"type\":\"message_start\"}\n\n\
                      event: content_block_delta\n\
                      data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi \"}}\n\n\
                      data: {\"type\":\"ping\"}\n\n\
                      data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"there\"}}\n\n\
                      data: {\"type\":\"message_stop\"}\n\n";
        let mut pieces = Vec::new();
        let full = parse_anthropic_sse(&stream[..], &mut |d| pieces.push(d.to_string())).unwrap();
        assert_eq!(full, "Hi there");
        assert_eq!(pieces, vec!["Hi ", "there"]);
    }

    /// Request bodies: Anthropic moves the system prompt out of messages and
    /// requires max_tokens (its API rejects otherwise).
    #[test]
    fn anthropic_request_shape() {
        let e = Anthropic::new("k", "claude-3-5-haiku-latest");
        let body: serde_json::Value =
            serde_json::from_str(&e.request_body(&[Msg::system("be brief"), Msg::user("hello")]))
                .unwrap();
        assert_eq!(body["system"], "be brief");
        assert_eq!(body["max_tokens"], 1024);
        assert_eq!(body["stream"], true);
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    }

    /// OpenAI request shape keeps the system message inline.
    #[test]
    fn openai_request_shape() {
        let e = OpenAiCompat::openai("k", "gpt-4o-mini");
        let body: serde_json::Value =
            serde_json::from_str(&e.request_body(&[Msg::system("be brief"), Msg::user("hello")]))
                .unwrap();
        assert_eq!(body["model"], "gpt-4o-mini");
        assert_eq!(body["stream"], true);
        assert_eq!(body["messages"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn custom_endpoint_urls_normalize_cleanly() {
        assert_eq!(
            resolve_completions_url("https://api.openai.com"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            resolve_completions_url("https://api.openai.com/v1/"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            resolve_completions_url("https://openrouter.ai/api/v1"),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        assert_eq!(
            resolve_completions_url("https://generativelanguage.googleapis.com/v1beta/openai"),
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );
        assert_eq!(
            resolve_completions_url("https://generativelanguage.googleapis.com/v1beta"),
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );
        assert_eq!(
            resolve_models_url("https://api.groq.com/openai/v1", false),
            "https://api.groq.com/openai/v1/models"
        );
        assert_eq!(
            resolve_models_url(
                "https://generativelanguage.googleapis.com/v1beta/openai",
                false
            ),
            "https://generativelanguage.googleapis.com/v1beta/openai/models"
        );
        assert_eq!(
            resolve_models_url("https://generativelanguage.googleapis.com/v1beta", false),
            "https://generativelanguage.googleapis.com/v1beta/openai/models"
        );
        assert_eq!(
            resolve_models_url("https://api.anthropic.com", true),
            "https://api.anthropic.com/v1/models"
        );
        assert_eq!(
            resolve_models_url("https://api.anthropic.com/v1/messages", true),
            "https://api.anthropic.com/v1/models"
        );
        assert_eq!(
            resolve_anthropic_url("https://api.anthropic.com"),
            "https://api.anthropic.com/v1/messages"
        );
    }

    /// A custom endpoint whose *path* merely contains a provider domain must
    /// not be routed to that provider's wire format (host must match exactly).
    #[test]
    fn custom_urls_containing_provider_domain_in_path_are_not_misrouted() {
        assert_eq!(
            resolve_completions_url(
                "https://proxy.example.com/generativelanguage.googleapis.com/v1beta"
            ),
            "https://proxy.example.com/generativelanguage.googleapis.com/v1beta/v1/chat/completions"
        );
        assert_eq!(
            resolve_models_url(
                "https://proxy.example.com/generativelanguage.googleapis.com/v1beta",
                false
            ),
            "https://proxy.example.com/generativelanguage.googleapis.com/v1beta/v1/models"
        );
        // Substring-in-hostname lookalikes are not Gemini either.
        assert_eq!(
            resolve_completions_url(
                "https://generativelanguage.googleapis.com.evil.example/v1beta"
            ),
            "https://generativelanguage.googleapis.com.evil.example/v1beta/v1/chat/completions"
        );
        // Case-insensitive exact host match still routes Gemini correctly.
        assert_eq!(
            resolve_completions_url("https://GenerativeLanguage.Googleapis.com/v1beta"),
            "https://GenerativeLanguage.Googleapis.com/v1beta/openai/chat/completions"
        );
    }

    #[test]
    fn sanitize_url_for_log_strips_userinfo_and_query_params() {
        assert_eq!(
            sanitize_url_for_log("https://user:secret_pass@proxy.example.com:8443/v1/chat/completions?api_key=sk-12345#frag"),
            "https://proxy.example.com:8443/v1/chat/completions"
        );
    }

    #[test]
    fn openai_sse_surfaces_error_frames() {
        let err_stream = b"data: {\"error\":{\"message\":\"Invalid API key provided\"}}\n\n";
        let res = parse_openai_sse(&err_stream[..], &mut |_| {});
        assert!(res.is_err());
        assert!(res.unwrap_err().0.contains("Invalid API key"));
    }

    #[test]
    fn responses_request_maps_system_to_developer_and_omits_forbidden_fields() {
        let engine = Responses::new(secrecy::SecretString::from("tok".to_string()), "gpt-5.2");
        let msgs = vec![
            Msg {
                role: "system",
                content: "Be concise".into(),
            },
            Msg {
                role: "user",
                content: "Draft hello".into(),
            },
        ];
        let v: serde_json::Value = serde_json::from_str(&engine.request_body(&msgs)).unwrap();
        assert_eq!(v["model"], "gpt-5.2");
        assert_eq!(v["store"], false);
        assert_eq!(v["stream"], true);
        assert_eq!(v["input"][0]["role"], "developer");
        assert_eq!(v["input"][1]["role"], "user");
        assert!(v.get("temperature").is_none());
        assert!(v.get("max_output_tokens").is_none());
        assert!(v.get("top_p").is_none());
        assert!(v.get("previous_response_id").is_none());
    }
}
