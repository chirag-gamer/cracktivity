# spec.md — cracktivity Technical Specification

Source of truth for **how** cracktivity is built. Requirements live in [prd.md](prd.md), rationale in [decisions.md](decisions.md), sequencing in [plan.md](plan.md).

Version: 1.0 (Phase 0) · Date: 2026-11-04 · Stack pins: Tauri 2.12.x · Rust stable (MSRV 1.90) · Node 24 / pnpm

---

## 1. System overview & process model

One binary, multiple roles:

```
cracktivity.exe (Tauri app)
├── GUI role (default): main window + notch panel + tray
│     └── WebView2 (React + Fluent UI v9) ── IPC (commands/Channel) ──┐
├── MCP role (--mcp): rmcp stdio server, no GUI                       │
└── llama-server.exe (bundled resource, child process, AI on)         │
      └── OpenAI-compatible HTTP on 127.0.0.1:<ephemeral> + api-key   │
                                                                     │
Rust core (in-process, tokio) ◄──────────────────────────────────────┘
├── mail engine: IMAP/SMTP per account (io-imap · lettre)
├── store: SQLCipher (rusqlite bundled) + FTS5
├── ai engine: ChatEngine trait → {LlamaCppSidecar, OpenAICompat, Anthropic}
├── classify: rule engine + counters (+ optional logistic model)
├── render: ammonia + lol_html sanitize/neutralize pipeline
└── platform: keyring(CredManager) · DPAPI · tray · shortcuts · notifications
```

Rules: only the mail engine and the AI engine may open outbound sockets (allowlist, D-015); `llama-server` binds loopback only with a random per-run key; the MCP role opens **no** sockets (stdio pipes only).

## 2. Repository layout

```
cracktivity/
├── README.md · prd.md · spec.md · plan.md · decisions.md · AGENTS.md
├── src/                      # React + TS (main window + panel pages)
│   ├── main/                 # three-pane app, Smart View folders, VS Code search, Settings modal
│   ├── panel/                # notch dropdown app
│   ├── shared/               # Warm Dark+/Light theme, @fluentui/react-icons wrapper, UI primitives, IPC client, strings
│   └── tests/                # vitest (mockIPC)
├── src-tauri/
│   ├── src/
│   │   ├── main.rs           # role dispatch (GUI vs --mcp)
│   │   ├── lib.rs            # builder: plugins, windows, command registry
│   │   ├── app.rs            # AppState, IPC commands, sync-driver thread, e2e seed
│   │   ├── accounts/         # provider presets, auth flows
│   │   ├── mail/             # imap adapter, sync engine, threading, actions; smtp (Phase-3 tail)
│   │   ├── store/            # sqlcipher schema, migrations, fts, ui queries
│   │   ├── ai/               # model manager, chat engines, prompts
│   │   ├── classify/         # rules, counters, optional learned layer
│   │   ├── render/           # sanitize pipeline (v1: ammonia pass, D-026)
│   │   ├── mcp/              # rmcp tools (used by --mcp role)
│   │   └── platform/         # keyring, dpapi, oauth; shell.rs = panel/tray/hotkey (D-011)
│   ├── capabilities/*.json
│   ├── resources/llama-server.exe   # pinned llama.cpp build
│   └── tauri.conf.json
├── e2e/                      # wdio config + launcher + specs (@wdio/tauri-service, D-027)
└── .github/workflows/        # ci.yml, nightly.yml, release.yml
```

## 3. Data model (SQLCipher / SQLite, WAL)

All tables have `created_at`/`updated_at`. FKs enforced. Migrations versioned by the `user_version` pragma (the implemented mechanism — no separate table).

```sql
accounts(id PK, provider TEXT CHECK(provider IN('gmail','outlook','icloud','zoho','yahoo','imap')),
         email, display_name, color, ord INTEGER, auth_type TEXT,      -- app_password|oauth
         credential_ref TEXT,          -- Credential Manager entry name (secret NOT here)
         sync_state TEXT, backfill_days INTEGER DEFAULT 90, enabled INT DEFAULT 1,
         last_full_sync_at, last_idle_at)

folders(id PK, account_id FK, name, role TEXT,        -- special-use: inbox|sent|drafts|trash|all|archive|junk|NULL
        uidvalidity INT, uidnext INT, highestmodseq TEXT NULL, highest_uid INT, subscribed INT)

messages(id PK, account_id FK, folder_id FK, uid INT,
         message_id TEXT, in_reply_to TEXT NULL, references_raw TEXT NULL,
         subject, from_json, to_json, cc_json, reply_to_json,
         date_sent INT, date_recv INT, size INT, flags TEXT,           -- JSON array of IMAP flags
         snippet TEXT, body_text TEXT NULL, body_html TEXT NULL,       -- html stored post-sanitization? NO — stored raw, sanitized at render (3 passes cached)
         headers_json, list_unsubscribe TEXT NULL, list_unsub_post TEXT NULL,
         thrid TEXT NULL,                                              -- X-GM-THRID or local JWZ id
         unread INT, starred INT, importance TEXT,                     -- 'important'|'other'
         importance_reasons_json, tracking_count INT DEFAULT 0,
         UNIQUE(account_id, folder_id, uid));

threads(id PK, account_id FK, subject_norm, participants_json, last_activity INT,
        importance TEXT, needs_followup INT DEFAULT 0, followup_since INT NULL,
        summary TEXT NULL, summary_model TEXT NULL, summary_at INT NULL);
thread_msgs(thread_id FK, message_id FK, PRIMARY KEY(thread_id, message_id));

attachments(id PK, message_id FK, filename, mime, size INT, cid TEXT NULL, part_path TEXT, cached INT);
contacts(id PK, account_id FK NULL, email UNIQUE-ish, name, sent_to INT DEFAULT 0, recv_from INT DEFAULT 0,
         is_vip INT DEFAULT 0, last_seen INT);
sender_stats(account_id FK, sender_email, opened INT, deleted_unread INT, received INT,
             classification_overrides TEXT, PRIMARY KEY(account_id, sender_email));
drafts(id PK, account_id FK, thread_id FK NULL, to_json, cc_json, subject, body_text,
       in_reply_to TEXT NULL, status TEXT,          -- draft|queued|sending|failed
       error TEXT NULL, updated_at INT);
settings(key PK, value_json);                       -- app settings (mirrors Credential-Manager-free state)
blocklist(id PK, pattern TEXT, kind TEXT,            -- domain|url_param|pixel_regex
          source TEXT, added_at);                    -- bundled + optional updates
audit_log(id PK, at INT, actor TEXT,                 -- 'mcp'|'user'
          action TEXT, detail_json);                 -- append-only (FR-27)
messages_fts(fts5 external content on messages(body_text, subject, snippet, from_json));
```

Indexing policy: `messages(account_id, folder_id, date_recv DESC)`, `(thread_id)`, `(unread)`; FTS kept in sync by triggers on messages insert/update of text columns. DB size guard: bodies beyond backfill window are pruned on a background task unless starred.

## 4. Sync engine

Per account, per folder, one tokio task. Transport behind the `MailTransport` trait (D-009).

**Required server capabilities:** IDLE, UIDPLUS, MOVE, SPECIAL-USE, LIST-EXTENDED, NAMESPACE, SASL-IR, ENABLE. **Used if present:** QRESYNC/CONDSTORE, SORT, THREAD, UTF8=ACCEPT, COMPRESS=DEFLATE. Capability probe result cached per account.

1. **Connect & auth** (XOAUTH2 or LOGIN with app password), TLS via rustls.
2. **Folder discovery:** `LIST` with case-insensitive SPECIAL-USE attribute mapping (`\Sent`, `\Drafts`, `\Trash`, `\Junk`, `\Archive`, `\All`, `\Flagged`, `\Important`), `\Noselect` filtering (e.g. `[Gmail]`), and provider fallback names (`Sent Items`, `Deleted Items`, `Junk Email`, `Bulk Mail`, `[Gmail]/*`); detect UIDVALIDITY changes → on change: drop UID-keyed rows for that folder, re-baseline (FR-8 no-data-loss rule: messages are re-fetched, not lost). Multi-folder `sync_cycle` syncs `INBOX` plus mapped `[Sent, Drafts, Archive, All, Junk, Trash]` roles per cycle; UI queries (`thread_list_in_folder`, `thread_messages_for_view`) derive Archive cleanly from Gmail `\All` minus Inbox/Trash/Junk/Drafts and deduplicate `(account_id, message_id)` copies across `All Mail`.
3. **Initial backfill:** fetch newest N (backfill_days) in batches of 500 using explicit IMAP `UID` (`MessageDataItem::Uid`, never response sequence numbers): `UID FETCH <range> (UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER.FIELDS (FROM TO CC SUBJECT DATE MESSAGE-ID IN-REPLY-TO REFERENCES REPLY-TO LIST-UNSUBSCRIBE LIST-UNSUBSCRIBE-POST)])`. Empty UID gap windows advance the backfill cursor down to UID 1 rather than terminating early. Always `.PEEK` (never set `\Seen` implicitly). `X-GM-THRID` is not a header — it is a Gmail FETCH item that generic HEADER.FIELDS cannot retrieve; fetch it extension-side when the server models it (D-019), else JWZ covers Gmail correctly. Write in transactions of 500; UI shows progress; kill-safe (resumable via highest_uid).
4. **Steady state:** if IDLE: idle with 25-min self-renew; on untagged EXISTS → fetch new range (same header-only fetch); on FLAGS/FETCH events → update rows. If no IDLE (Outlook fallback): poll every 90 s. Before `fetch_missing_bodies`, explicitly `SELECT` the target folder (`INBOX`) so prior `Sent` sync never mis-selects the mailbox. *(v1 driver ships the 90-s polling path only — io-imap's eventful `watch_mailbox` IDLE remains future work, D-019/D-026.)* **Expunge/flag reconciliation without QRESYNC:** every 5 min (and after each IDLE burst), `UID SEARCH ALL` diff vs. local highest set + `FETCH (UID FLAGS)` snapshot diff. With QRESYNC: `SELECT ... (QRESYNC (last_uidvalidity highestmodseq))` and apply vanished/changed sets.
5. **Body fetch:** single-UID fetch (`{uid}`, never `{uid}:*`) on open + prefetch of text parts for the 10 newest unread in the active view. Attachment blobs only on explicit save (FR-10).
6. **Send path:** SMTP submission (STARTTLS 587/25 or implicit TLS 465, `PLAIN`/`LOGIN` or refreshed `XOAUTH2` SASL token); immediately on SMTP acceptance record local `"sent"` mirror + delete Draft and mark Outbox sent; skip remote IMAP `APPEND` for auto-saving providers (`gmail`, `zoho`) and perform best-effort remote `APPEND` on others without failing an already-delivered send (FR-18); Outbox rows are retried with backoff; failure reasons surfaced (FR-5).

Threading: JWZ over `message_id`/`in_reply_to`/`references` + subject normalization (`re:|fwd:|fw:|aw:|sv:|odp:` etc., case/punct-insensitive); `X-GM-THRID` short-circuits when present (D-010).

## 5. Auth & credentials

| Provider | v1 path | Storage |
|---|---|---|
| Gmail (personal) | App password (ASCII spaces normalized away; guided flow links google.com/apppasswords) **plus** optional PKCE Desktop OAuth2 (`https://mail.google.com/` + `XOAUTH2`) | Credential Manager |
| Outlook.com | OAuth2 XOAUTH2; scopes `IMAP.AccessAsUser.All SMTP.Send offline_access`; loopback redirect; Entra app registration | Credential Manager (refresh token ≤ 2.5 KB — fits blob cap) |
| iCloud | App-specific password (ASCII spaces normalized) | Credential Manager |
| Zoho | App password (IMAP enabled in Zoho settings) | Credential Manager |
| Yahoo | App password | Credential Manager |
| Generic IMAP | Password (`ssl` 993 or `starttls` 143) + custom SMTP host/port/username | Credential Manager |
| ChatGPT SIWC (AI plan) | OpenAI dynamic PKCE OAuth (`chatgpt.tokens.use.direct`, `urn:uuid:...` `ext_agent_host_id`) | DPAPI-encrypted atomic file (`chatgpt-siwc.dpapi`, bypasses 2560 B `CredWriteW` cap) |

Pre-flight verification: `add_account` and `test_account_connection` authenticate both IMAP and SMTP prior to persisting credentials/account rows. Implementation: `keyring-core` + `windows-native-keyring-store` 1.1 (CredWriteW/CredReadW generic credentials, persist=Local, one entry per secret; never share entries across threads). SQLCipher DEK: random 32 bytes → `CryptProtectData` (user scope) → wrapped blob in Credential Manager → decrypted in memory at DB open. DPAPI orphan recovery in §11.

## 6. AI subsystem

### 6.1 Models (D-004)

| Tier (auto-detect: RAM+cores) | Classify (resident) | Write (on demand) |
|---|---|---|
| LOW (< 6 GB RAM / 2 cores) | Qwen3-0.6B Q4_K_M, ctx 2048 | Qwen2.5-1.5B Q4_K_M |
| MID (6–12 GB / 4 cores) | Qwen3-0.6B | Qwen3-1.7B Q4_K_M |
| HIGH (≥ 16 GB / 8 cores) | Qwen3-0.6B | Qwen3-4B-Instruct-2507 (fallback Phi-4-mini) |

Only one write-tier model loaded at a time; classify stays resident; write process spawns per task burst and exits after idle timeout (2 min) to free RAM.

### 6.2 Process & transport

`llama-server.exe` (pinned release zip, MIT; binary-bearing build tags verified in D-030 — `b12110`) spawned via `std::process::Command` from resources dir:
`-m <model> -c <4096|8192> -t <P-core-count> -tb <P-core-count> -np 1 --host 127.0.0.1 --port <ephemeral> --api-key <random-per-run> --cache-prompt --cache-reuse 256 --cache-ram 2048 --load-mode mmap --no-webui` (D-030: `--load-mode mmap` supersedes the deprecated `--mmap`; the server's default port is now 9931 — we always pass an explicit ephemeral port).
Readiness: poll `GET /health` until 200 (503 while loading). Requests: `POST /v1/chat/completions` (SSE stream). Structured output (classification JSON): `response_format: {"type":"json_schema","json_schema":{...strict...}}`.

### 6.3 ChatEngine trait (covers BYO keys)

```rust
trait ChatEngine { async fn stream_chat(&self, msgs: Vec<Msg>, schema: Option<JsonSchema>) -> TokenStream; }
```
Implementations: `LlamaCpp` (llama-server), `OpenAiCompat` (OpenAI `api.openai.com/v1`, xAI `api.x.ai/v1`, Anthropic-compat `/v1/chat/completions` — marked not-production-grade by Anthropic), `Anthropic` (native `/v1/messages` SSE — preferred for Anthropic keys). Selection: user's per-task engine choice; fallback chain local→none (never silently cloud, FR-24).

### 6.4 Prompts & budgets

Short, task-specific system prompts (SLM quality degrades with complex prompts — verified). Quote/signature stripping before summarization (threads shrink ~3–5×). Context budget 8k default; long threads chunked and map-reduced. Expected latency (warm prefix, MID): classify ~0.5 s, draft ~10 s, summarize ~16 s (HIGH ~30 s) — UX streams tokens with staged status lines.

### 6.5 Model manager (FR-20)

First-run opt-in dialog (checkbox ON, plain-language cost statement) → download from pinned HF commit URLs (`https://huggingface.co/<repo>/resolve/<commit>/<file>.gguf`) with SHA-256 verify + resumable Range requests → `%LOCALAPPDATA%\cracktivity\models\`. Disk budget: LOW ~1.1 GB · MID ~1.7 GB · HIGH ~3 GB (+0.4 GB classify). Deletion reclaims space. llama-server binary ships in the installer (≤ 40 MB target preserved).

### 6.6 Master switch (FR-25)

Settings toggle → kill child processes, clear engines, hide UI affordances. No model process ever runs with AI disabled.

## 7. Notch dropdown panel (D-011)

- Window flags: `decorations(false), transparent(true), always_on_top(true), skip_taskbar(true), shadow(false), resizable(false), visible(false), no_redirection_bitmap(true)`; logical size 480×640.
- Show: resolve cursor monitor → top-center (`set_position`), re-assert `WS_EX_TOOLWINDOW` via `SetWindowLongPtrW(GWL_EXSTYLE, ex|0x80)` (must repeat after every show / ignore-cursor change), `set_focus()`, CSS slide-down (200 ms, `will-change: transform`).
- Hide: `WindowEvent::Focused(false)` with 150 ms debounce excluding own windows; Esc in webview; hotkey toggles.
- Triggers: tray left-click toggle; global shortcut plugin (`tauri-plugin-global-shortcut` builder pattern, `with_handler` → emit to panel).
- Content: new-mail triage list (unread across accounts), quick actions (archive/reply/mark-read), deep-link into main window.
- Known accepted limitations: elevated-window focus steals hotkey (needs UIAccess+signing — deferred); exclusive-fullscreen apps can cover the panel; Win10 falls back to squared corners.
- v1 scope (D-026/D-025): the panel hides fully instead of resting as a notch strip (`set_ignore_cursor_events` unused); quick actions ship archive/mark-read — "reply" deep-links into the main window until compose lands.
- Verification gate (Phase 3): transparent-panel perf on low-end hardware; if bad, opaque panel with themed background (decision recorded then).

## 8. Mail rendering & tracker blocking (D-014, D-055, D-057)

Pipeline (Rust `render::render_document_opts`, on body open):
1. `<style>` blocks are lifted prior to HTML sanitization, filtered by `render::css::sanitize_css` (dropping `@import`, `expression`, `behavior`, `position: fixed/sticky`; rewriting `url()` via proxy/`cid:` or `none`), and re-inlined safely. Inline `style`, `class`, and layout table attributes are kept.
2. `ammonia` whitelist strips `script, iframe, form, object, embed, meta, link, base` and `on*` handlers, rejecting `javascript:` / unsafe `data:` hrefs and forcing `rel="noopener noreferrer"`.
3. `lol_html` pass:
   - `cid:` references resolve to stored `inline_parts` `data:` URIs.
   - Tracker heuristics (1×1 pixel hints or bundled tracker domains) always block tracking pixels (`data-blocked-src`, incrementing `tracking_count` and `blocked_images`).
   - Non-tracker remote images (`img[src]`, `[background]`) auto-load by default through the loopback image proxy (`render/proxy.rs`, no `Referer` or cookies, `User-Agent` set, raster magic-byte sniff for `octet-stream` CDNs, 10 MB cap) when `mail.auto_load_remote_images` is `true` (default) or the sender is allowlisted in `sender_stats`; when disabled, they are withheld until explicit `"Load images"` or `"Always for this sender"`.
4. Link cleaning: strips `utm_*`, `fbclid`, `gclid`, `mc_eid`, `msclkid`, redirect-tracker params.
5. Render: `sandbox="allow-same-origin"` iframe without `allow-scripts` on a paper surface (optional `mail.dark_adapt`), auto-sized to parent scroll with hover URL chip, domain-mismatch warning, and `open_external_url` dispatch (`http`/`https`/`mailto` only).

Known limits (documented in-product, NFR-10): allowed remote images contact the image host through the proxy (exposing client IP); click-tracker redirects fire in the external browser for unknown trackers; novel pixels pass heuristics.

## 9. MCP server (D-012)

- Runtime: `rmcp` 3.9 (lockfile; `"3.8"` = `^3.8`, corrected per review round 1) with features `["server", "transport-io"]` (`transport-io` is not a default — D-033), tool macros + `rmcp::schemars`; `ServerHandler::get_info` returns `ServerConfig` (3.x shape). Role dispatch in `main.rs`: `--mcp` → skip all GUI/window/tray init; log to stderr only.
- Tools: `list_inboxes`, `list_recent_emails{inbox_id?,limit?,since?}`, `search_emails{query,inbox_id?,after?,before?,limit?}`, `read_thread{thread_id}` (plain text only), `summarize_thread{thread_id}`, `create_draft{...}` → `draft_id`, `mark_read`, `star_message`, `archive_message`, gated pair `preview_send{draft_id}` → `send_draft{draft_id, confirm_token}`, each carrying MCP `2026-07-28` `ToolAnnotations` (`readOnlyHint`, `destructiveHint`, `openWorldHint`).
- Safety: read-only default; Settings → MCP gates sends; single-use confirm token bound to a SHA-256 fingerprint of the previewed content; per-hour send rate limit; audit_log rows for every mutation; Spam/Trash excluded from all tool output; verification-code-like strings redacted; bodies fenced `<untrusted_mail_body nonce=…>` with escaped closing tags.
- One-click registration + universal prompt: writes/merges `claude_desktop_config.json`, `~/.claude.json` (Claude Code), `~/.codex/config.toml` (with Windows backslash escaping), `~/.cursor/mcp.json` — always with a `.bak` backup — plus a one-click copyable Universal Subagent Prompt tailored with the resolved executable path and safety rules.
- Test: handshake against rmcp client (2026-07-28) AND a handshake-era client fixture; GUI + MCP concurrently.

## 10. Security constraints

1. Secrets only in Credential Manager / DPAPI-wrapped DEK; never in config files, webview storage, or logs (FR-2 AC enforced by test).
2. Mail HTML: sanitize → neutralize → sandbox (§8); the mail-rendering iframe has no Tauri IPC exposure.
3. Network allowlist enforced in the egress layer (HTTP client wrapper + IMAP/SMTP hosts from account config); Diagnostics lists session hosts (FR-32).
4. MCP: least power by default; fenced untrusted content; no shell/exec tools ever.
5. Updates: minisign-signed artifacts; verification not disableable; check OFF by default (D-015/D-016).
6. Windows bits: no `UIAccess`; no services; no drivers; per-user install; no registry persistence beyond autostart (opt-in, `tauri-plugin-autostart`).
7. Dependency policy: no analytics crates/npm packages (CI audit job); Rust deps pinned via `Cargo.lock`; npm via lockfile + `pnpm audit` gate.

## 11. Failure & recovery

| Failure | Behavior |
|---|---|
| IMAP disconnect / timeout | Reconnect w/ exponential backoff (1s→60s cap); IDLE re-established; UI banner (FR-5) |
| UIDVALIDITY change | Drop folder's UID-keyed rows, re-baseline; user mail untouched |
| Token refresh failure | Re-auth prompt (browser flow re-run); queued sends preserved |
| Kill mid-backfill / mid-send | WAL recovery; backfill resumes from `highest_uid`; Outbox rows marked `queued` retry |
| DPAPI orphan (admin password reset) | Detect unwrap failure → offer "re-sync from server" (credentials intact in Credential Manager); local bodies rebuild from headers+lazy fetch |
| DB corruption | `.backup`-based restore from automatic rolling snapshot (last 3, in local dir) else clean re-sync offer |
| Model download interrupted | Resume via Range; SHA-256 mismatch → re-download |
| llama-server crash | Restart on next task; AI features degrade to disabled-with-notice, never crash the app |

## 12. Performance budgets

Cold start → interactive ≤ 3 s warm / ≤ 6 s cold (SSD, 8 GB box). List render: virtualized, 60 fps @ 10k. Search < 1 s @ 100k msgs (FTS5). Sync: 15k-message backfill ≤ 10 min @ 50 Mbps; steady-state CPU ≤ 2% idle (IDLE wait is evented, not polled). Memory: app ≤ 500 MB excl. models; models per D-004 tier table. Backfill writes batched (500/txn) with prepared statements.

## 13. Test strategy (D-018)

| Level | Tooling | Covers | CI cadence |
|---|---|---|---|
| L1 Frontend unit | Vitest + Testing Library + `@tauri-apps/api/mocks` (`mockIPC`, `clearMocks`) | components, state, IPC contract | every PR |
| L2 Rust unit / commands | `cargo test` + `tauri::test` MockRuntime (`get_ipc_response`), feature `test` | commands incl. State, rules engine, threading, classify | every PR |
| L3 Sync engine integration | scripted-socket IMAP mock (IDLE + QRESYNC scenarios, reconnect/UIDVALIDITY cases) + in-memory store | delta sync, flag diff, expunge, resumable backfill | every PR |
| L4 Live IMAP E2E | Dovecot container (CONDSTORE/QRESYNC + IDLE) gated `#[ignore]`; GreenMail for SMTP submit | full sync cycle | nightly |
| L5 UI E2E | WebdriverIO + `@wdio/tauri-service` (external `tauri-driver` provider in CI) ; Playwright `connectOverCDP` fallback (unique port + `WEBVIEW2_USER_DATA_FOLDER` per run) | real user flows: onboarding dialog, add account (mocked server), triage actions, panel toggle, MCP settings | smoke each PR; full on main |
| L6 Native UI | FlaUI.UIA3 (local, interactive) | tray, Alt-Tab exclusion, hotkey | manual per release |
| L7 AI | tiny GGUF (SmolLM2-135M / Qwen3-0.6B), greedy decode, golden files; contract tests for ChatEngine wire formats | prompts, schema outputs, adapter contracts | golden each PR; live nightly |

E2E scope note (FR coverage): L5 scripts assert FR-20 dialog, FR-28 panel behavior (DOM side), FR-30 keyboard actions, FR-31 tray actions via exposed commands, FR-27 MCP settings flow. Native-level assertions (Alt-Tab absence, hotkey under focus) are L6.

## 14a. Phase 11 & post-Phase-11 changes (D-055, D-056, D-057)

- §3: migrations 7 (`x_gm_msgid`, `folders.server_unseen/server_messages`, `accounts.initials/notify_mode/last_error_kind`, `drafts.send_after`, `thread_state`, `thread_summaries`, `inline_parts`) and 8 (`calendar_events`); the runner wraps SQL + Rust repair (`store::repair`) in one transaction; `messages.headers_json` persists `content-type` for invite body prefetch; `queries::folder_counts` (standard six folders + Waiting for Reply) and `queries::custom_folders` (excluding special roles + `[Gmail]/…` system folders), and `queries::thread_list_custom_folder` added.
- §4: headers decoded via mail-parser (RFC 2047) with `"CONTENT-TYPE"` added to `HEADER_FIELDS`; `fetch_body` requests `MessageDataItemName::Uid`, prefers exact UID match, and accepts a sole UID-less `BodyExt` entry; `mime::body_from_raw` falls back across non-attachment `text/html`/`text/plain` parts and `store_fetched_body` stores `Some("")` for empty/attachment-only MIME payloads so `has_body` latches cleanly; mismatching Message-IDs are rejected; `sync_cycle` prefetches newest 50 missing `INBOX` bodies and up to 25 missing bodies on synced `Sent`/`Drafts`/`Archive`/`All` folders; fetch-on-open command `fetch_message_body`; `X-GM-EXT-1` servers issue raw `UID FETCH (UID X-GM-THRID X-GM-MSGID)` so Gmail threads short-circuit JWZ (`gm:<thrid>`) and search/list dedup prefers `x_gm_msgid`; orphan subject fallback restricted to `Re:`/`Fwd:` with a shared participant within 30 days; `STATUS (MESSAGES UNSEEN)` fetched before `SELECT`; second-connection IMAP IDLE (`mail::idle::IdleHandle` over `io_imap::watch_mailbox`, 2s `IdleDebouncer`, 25m reset, bounded backoff); 1s background `SchedulerHandle` (`mail::scheduler`) delivering `drafts.send_after` queued sends (with close confirmation `quit-with-pending-sends` / `flush_pending_sends` / `force_quit_app`).
- §5: streamlined Gmail App Password primary onboarding with collapsible `Advanced Settings` (provider picker, Google/Outlook OAuth Client ID/Secret + `oauth_reauth_account`, custom IMAP/SMTP endpoints via `update_account_endpoints`), pre-socket `validate_account_config` (`smtp.*` rejection), optional-folder sync isolation, and scoped offline/auth banners (`Retry` / `Sign in again` / `Edit` / `Disable` / `Remove`). SIWC (`ai::siwc`) hardens `id_token` validation (`iss`, `aud`, `exp`, `nonce`), appends `login_hint`/`id_token_hint` on re-auth, rejects callback `client_id` mismatch, supports 180s loopback timeout + `cancel_connect`, and clears dead refresh/access tokens while keeping `host_id` + `client_id` on auth failure. Keyring unit tests wrap test entries in RAII `TestCred`.
- §6: AI failures use `AiEvent::Error {kind,message,action}`; HTTP uses connect 15 s / first byte 60 s / total 180 s; summaries cached per thread fingerprint; prompts use HTML-free, deduplicated transcripts; OpenAI Responses error codes mapped cleanly in `ai::errors`. Custom endpoints support explicit per-provider `allowInsecureHttp` switch (confirm modal + `"Not encrypted"` badge) and `ModelInfo` context length / reasoning capability pills. Minimal 17-file `llama-server.exe` CPU runtime closure (36.8 MB raw, <40 MB installer gate) listed explicitly in `tauri.conf.json` (`bundle.resources`), with `AiStatus.engine_present` surfaced in Settings Local AI card.
- §7 & UX: four regions — `AccountRail` (`All Inboxes`, `Calendar`, divider, account tiles, `+`, Settings; Snooze removed in D-057) → collapsible (`[` / `<1100px`) folder pane (`AccountPane` with `folderCounts`, `Folders`/`Labels`, arrow-key navigation) → `MessageList` → `Reader` (inline `InviteCard` + right-side action buttons); `F6` / `Shift+F6` pane focus cycling and `Ctrl+0` All Inboxes; Calendar replaces right three regions and supports `calendar_refresh` prefetch; `tauri-plugin-prevent-default 6` suppresses default WebView menus (`default_context_menus(false)`) in favor of accessible WAI-ARIA `ContextMenu` (text inputs Cut/Copy/Paste/Select all; email Reply/Reply all/Forward/Archive/Delete `#`/Unread `u`/Star `s`/Move to/Mute `m`/Spam `!`; rail Account menu); Settings adds `Notifications` page + Windows WinRT toasts (`platform::notify` / `tauri-winrt-notification 0.8`), `Appearance → Accounts` customization + Remove action, `mail.dark_adapt`, and `mail.auto_load_remote_images` (default `true`).
- §8: render v3 (see updated §8 above).
- §15 Calendar: `calendar` module (`calcard`), occurrences keyed `(account, UID, RECURRENCE-ID)`, RSVP via iMIP REPLY over SMTP, `InviteCard` in `Reader`.
- §16 Snooze *(Removed in D-057)*: removed across UI, IPC, queries, and scheduler; existing `thread_state` columns kept schema-compatible for zero-migration continuity while unused.

## 14b. Phase 12 architecture additions (D-059..D-062)

- §3: V9 (`idx_messages_folder_sort`, `idx_messages_thrid_folder` + CTE `thread_list_in_folder`), V10 (`accounts.signature`, `templates`, `rules`, `sender_stats.blocked/screened`), V11 (`thread_state.snooze_return_on_reply`, `idx_thread_state_snoozed`).
- §4: `mail/rules.rs` evaluates local rules on new arrivals (`sync.rs`); `sync.rs` clears active snoozes when `snooze_return_on_reply = 1` on reply arrival; `mail/scheduler.rs` resurfaces due snoozes and flushes `Send Later` scheduled drafts; `smtp::reply_headers` ensures non-NULL `References`.
- §7 & UX: `dockview-react@8.10.0` `DockShell` (`src/main/workspace/`) hosts 1 pane in Normal mode (`AccountRail` + `AccountPane` visible) or 2–5 whole-mailbox panes in Split mode (rail + folder pane hidden, `GlobalBar` shown, no tabs, 5-pane cap replaces target on drop, Calendar full-window overlay); `Snoozed` returns to `AccountPane` + `FolderDropdown` (no rail entry) with `h` shortcut and shared `timeParse.ts`; `SettingsView` splits into 13 modular sections under `src/main/settings/*.tsx`.

## 14. Traceability (summary; full matrix in plan.md)

Every FR-N maps to: spec §(listed in plan matrix) · phase task · test level(s) L1–L7. PRs must update the matrix row status. No FR ships without its acceptance criteria demonstrated by an automated test or a recorded manual QA run with evidence in the PR description.
