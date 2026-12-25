//! User-facing AI error contract (A-3, RC-4). Every AI entry point reports a
//! failure as `{kind, message, action}` so the UI can show an actionable
//! line ("Sign in to ChatGPT", "Add an API key", "Check the base URL") with
//! a button — never a silent failure or an endless "Generating…".

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiFailure {
    /// disabled | not_configured | missing_key | key_rejected | auth_required |
    /// not_eligible | endpoint_not_found | unreachable | timeout | rate_limited |
    /// model_missing | engine_missing | provider
    pub kind: &'static str,
    pub message: String,
    /// open_settings_ai | sign_in_chatgpt | download_model | retry
    pub action: Option<&'static str>,
}

fn has(hay: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| hay.contains(n))
}

pub fn classify(engine_id: &str, raw: &str) -> AiFailure {
    let l = raw.to_ascii_lowercase();
    let (kind, action, lead): (&'static str, Option<&'static str>, String) = if has(
        &l,
        &["ai is disabled"],
    ) {
        (
            "disabled",
            Some("open_settings_ai"),
            "AI is turned off.".into(),
        )
    } else if has(&l, &["subscription_sharing_user_not_eligible"]) {
        (
            "not_eligible",
            Some("open_settings_ai"),
            "This ChatGPT account or plan can't be used for AI here. Use an API key or the local model instead.".into(),
        )
    } else if has(
        &l,
        &[
            "usage_limit_exceeded",
            "rate_limit_exceeded",
            "api error 429",
            "rate limit",
            "insufficient_quota",
        ],
    ) {
        (
            "rate_limited",
            Some("retry"),
            "The AI provider's usage limit was reached. Try again later.".into(),
        )
    } else if has(
        &l,
        &[
            "not signed in to chatgpt",
            "reconnect chatgpt",
            "no refresh token",
            "invalid_grant",
            "refresh_token",
            "subscription_sharing_invalid_user",
        ],
    ) {
        (
            "auth_required",
            Some("sign_in_chatgpt"),
            "Sign in to ChatGPT again.".into(),
        )
    } else if has(&l, &["api key configured", "no api key"]) {
        (
            "missing_key",
            Some("open_settings_ai"),
            format!("Add an API key for {engine_id}."),
        )
    } else if has(
        &l,
        &[
            "api error 401",
            "api error 403",
            "invalid api key",
            "invalid_api_key",
            "incorrect api key",
        ],
    ) {
        (
            "key_rejected",
            Some("open_settings_ai"),
            format!("{engine_id} rejected the API key."),
        )
    } else if has(&l, &["api error 404", "model_not_found"]) {
        (
            "endpoint_not_found",
            Some("open_settings_ai"),
            format!("The {engine_id} endpoint or model was not found. Check Settings → AI."),
        )
    } else if has(&l, &["context_length_exceeded"]) {
        (
            "provider",
            Some("retry"),
            "The conversation exceeded the model's context window.".into(),
        )
    } else if has(
        &l,
        &[
            "base url configured",
            "is disabled in settings",
            "unknown engine",
            "plain http://",
        ],
    ) {
        (
            "not_configured",
            Some("open_settings_ai"),
            "This AI provider isn't set up yet.".into(),
        )
    } else if has(&l, &["timed out", "timeout"]) {
        (
            "timeout",
            Some("retry"),
            format!("{engine_id} took too long to answer."),
        )
    } else if has(
        &l,
        &[
            "connection failed",
            "dns",
            "connection refused",
            "unreachable",
        ],
    ) {
        (
            "unreachable",
            Some("retry"),
            format!("Couldn't reach {engine_id}."),
        )
    } else if has(&l, &["not downloaded"]) {
        (
            "model_missing",
            Some("download_model"),
            "The local model isn't downloaded yet.".into(),
        )
    } else if has(
        &l,
        &["llama-server.exe is not bundled", "did not become healthy"],
    ) {
        (
            "engine_missing",
            Some("open_settings_ai"),
            "The local AI engine isn't available in this build.".into(),
        )
    } else {
        (
            "provider",
            Some("retry"),
            format!("{engine_id} returned an error."),
        )
    };
    AiFailure {
        kind,
        message: format!("{lead} ({})", raw.trim()),
        action,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_real_failures_to_actions() {
        let c = classify(
            "custom_tasknode",
            "API error 404: Application not found (https://endpoint.tasknode.io/v1/chat/completions, model=kimi-k2.6)",
        );
        assert_eq!(
            (c.kind, c.action),
            ("endpoint_not_found", Some("open_settings_ai"))
        );
        assert!(c.message.contains("Application not found"));
        let c = classify("chatgpt", "not signed in to ChatGPT (Settings -> AI)");
        assert_eq!(
            (c.kind, c.action),
            ("auth_required", Some("sign_in_chatgpt"))
        );
        let c = classify("openai", "no openai API key configured (Settings → AI)");
        assert_eq!(c.kind, "missing_key");
        let c = classify(
            "local",
            "the local model is not downloaded yet (Settings → AI)",
        );
        assert_eq!(
            (c.kind, c.action),
            ("model_missing", Some("download_model"))
        );
        let c = classify("local", "llama-server.exe is not bundled in this build");
        assert_eq!(c.kind, "engine_missing");
        let c = classify("openai", "connection failed (https://x/v1): timed out");
        assert_eq!(c.kind, "timeout");
        let c = classify(
            "chatgpt",
            "Responses API failed: Not eligible [subscription_sharing_user_not_eligible]",
        );
        assert_eq!(c.kind, "not_eligible");
        let c = classify(
            "chatgpt",
            "API error 429: limit [subscription_sharing_usage_limit_exceeded]",
        );
        assert_eq!(c.kind, "rate_limited");
        assert_eq!(
            classify("chatgpt", "subscription_sharing_invalid_user").kind,
            "auth_required"
        );
        assert_eq!(
            classify("openai", "API error 400: model_not_found").kind,
            "endpoint_not_found"
        );
        assert_eq!(
            classify("openai", "API error 401: invalid_api_key").kind,
            "key_rejected"
        );
        assert_eq!(
            classify("openai", "API error 429: insufficient_quota").kind,
            "rate_limited"
        );
    }
}
