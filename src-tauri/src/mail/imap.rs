//! io-imap adapter (D-009): the real [`MailTransport`] over
//! `ImapClientStd`'s blocking command surface.
//!
//! Every method maps 1:1 onto an io-imap command; error mapping collapses
//! the crate's per-command error enums into the three transport classes the
//! sync engine distinguishes: IO → `Disconnected`, any SASL/LOGIN failure →
//! `Auth`, everything else → `Protocol`.
//!
//! Two documented Phase-2 simplifications (decisions.md):
//! - `idle_once` is a NOOP poll returning `Quiet`; spec §4.4 sanctions the
//!   no-IDLE polling fallback and the engine re-syncs each cycle regardless
//!   of the event. The eventful `watch_mailbox` stream is Phase-3 work.
//! - `thrid` stays `None`: X-GM-THRID is a Gmail-only FETCH item io-imap
//!   does not model; JWZ threading handles Gmail mail correctly without it.

use std::borrow::Cow;
use std::collections::HashMap;

use io_imap::client::{ImapClient, ImapClientError, ImapClientStd, ImapClientStdConnectOptions};
use io_imap::rfc3501::append::ImapMessageAppendOptions;
use io_imap::rfc3501::fetch::ImapMessageFetchOptions;
use io_imap::rfc3501::login::ImapLoginOptions;
use io_imap::rfc3501::search::ImapMessageSearchOptions;
use io_imap::rfc3501::select::ImapMailboxSelectOptions;
use io_imap::rfc3501::store::ImapMessageStoreOptions;
use io_imap::rfc6851::r#move::ImapMessageMoveOptions;
use io_imap::sasl::auth_plain::ImapAuthPlainOptions;
use io_imap::session::ImapSessionOpenOptions;
use io_imap::types::{
    core::{AString, Atom, Vec1},
    fetch::{MacroOrMessageDataItemNames, MessageDataItem, MessageDataItemName, Section},
    flag::{Flag, FlagFetch, FlagNameAttribute, StoreType},
    mailbox::{ListMailbox, Mailbox},
    response::Capability,
    search::SearchKey,
    status::{StatusDataItem, StatusDataItemName},
};
use io_sasl::{mechanism::Sasl, xoauth2::SaslXoauth2Creds};
use secrecy::{ExposeSecret, SecretString};
use url::Url;

use super::headers::decode_header_block;
use super::transport::{
    BodyData, FetchedMeta, FolderInfo, IdleEvent, MailTransport, SearchField, SelectData,
    SpecialRole, TransportError, TransportResult, UidRange,
};

/// Authentication for [`ImapTransport::connect`]. Secrets are carried as
/// `SecretString` end-to-end; io-sasl exposes them only when framing the
/// SASL exchange (spec §5: secrets never in logs or config).
pub enum ImapAuth {
    /// App-password login (Gmail/iCloud/Zoho/Yahoo presets, spec §5).
    Plain {
        user: String,
        password: SecretString,
    },
    /// Outlook personal accounts (XOAUTH2, spec §5).
    Xoauth2 { user: String, token: SecretString },
}

pub struct ImapTransport {
    client: ImapClientStd,
    caps: Vec<String>,
}

fn uses_starttls(url: &Url) -> bool {
    url.scheme().eq_ignore_ascii_case("imap")
}

/// Opens and authenticates an `io-imap` client returning raw capabilities.
/// Shared between [`ImapTransport::connect`] and [`crate::mail::idle`] push watches.
pub(crate) fn connect_client(
    url: &Url,
    auth: ImapAuth,
) -> Result<(ImapClientStd, Vec<Capability<'static>>), TransportError> {
    let session = ImapSessionOpenOptions {
        starttls: uses_starttls(url),
        ..Default::default()
    };
    match auth {
        ImapAuth::Xoauth2 { user, token } => {
            let sasl = Sasl::Xoauth2(SaslXoauth2Creds {
                username: user,
                token,
            });
            let opts = ImapClientStdConnectOptions {
                sasl: Some(sasl),
                session,
                ..Default::default()
            };
            let (client, caps) = ImapClientStd::connect(url, opts)?;
            Ok((client, caps))
        }
        ImapAuth::Plain { user, password } => {
            let opts = ImapClientStdConnectOptions {
                sasl: None,
                session,
                ..Default::default()
            };
            let (mut client, pre_caps) = ImapClientStd::connect(url, opts)?;
            let has_auth_plain = pre_caps
                .iter()
                .any(|c| c.to_string().eq_ignore_ascii_case("AUTH=PLAIN"));
            let login_disabled = pre_caps
                .iter()
                .any(|c| c.to_string().eq_ignore_ascii_case("LOGINDISABLED"));

            let caps = if has_auth_plain || login_disabled {
                client.auth_plain(
                    None,
                    &user,
                    password.expose_secret(),
                    ImapAuthPlainOptions {
                        initial_request: false,
                        ensure_capabilities: true,
                        auto_id: None,
                    },
                )?
            } else {
                client.login(
                    &user,
                    password.expose_secret(),
                    ImapLoginOptions {
                        ensure_capabilities: true,
                        auto_id: None,
                    },
                )?
            };
            Ok((client, caps))
        }
    }
}

impl ImapTransport {
    /// Connects with implicit TLS (`imaps://host`) or upgrades with STARTTLS
    /// (`imap://host`), negotiates AUTHENTICATE PLAIN vs LOGIN for password auth
    /// (or XOAUTH2 for OAuth), and returns the transport plus server capabilities.
    pub fn connect(url: &Url, auth: ImapAuth) -> Result<(Self, Vec<String>), TransportError> {
        let (client, raw_caps) = connect_client(url, auth)?;
        let caps: Vec<String> = raw_caps.iter().map(|c| c.to_string()).collect();
        let ret_caps = caps.clone();
        Ok((Self { client, caps }, ret_caps))
    }

    fn has_cap(&self, cap: &str) -> bool {
        self.caps.iter().any(|c| c.eq_ignore_ascii_case(cap))
    }
}

/// io-imap reports each command's failure through its own error enum behind
/// a `From` variant of [`ImapClientError`]; only the IO and auth classes
/// carry sync-relevant meaning, everything else is a protocol error.
impl From<ImapClientError> for TransportError {
    fn from(err: ImapClientError) -> Self {
        match err {
            ImapClientError::Io(e) => TransportError::Disconnected(e.to_string()),
            // Every SASL/LOGIN failure is an auth failure regardless of
            // mechanism; each variant wraps its own error type.
            ImapClientError::Login(e) => TransportError::Auth(e.to_string()),
            ImapClientError::AuthLogin(e) => TransportError::Auth(e.to_string()),
            ImapClientError::AuthPlain(e) => TransportError::Auth(e.to_string()),
            ImapClientError::AuthAnonymous(e) => TransportError::Auth(e.to_string()),
            ImapClientError::AuthOAuthBearer(e) => TransportError::Auth(e.to_string()),
            ImapClientError::AuthXOAuth2(e) => TransportError::Auth(e.to_string()),
            other => TransportError::Protocol(other.to_string()),
        }
    }
}

fn mailbox_str(mailbox: &Mailbox<'_>) -> String {
    match mailbox {
        Mailbox::Inbox => "INBOX".to_string(),
        Mailbox::Other(other) => String::from_utf8_lossy(other.inner().as_ref()).into_owned(),
    }
}

fn mailbox_owned(name: &str) -> TransportResult<Mailbox<'static>> {
    Mailbox::try_from(name.to_string())
        .map_err(|e| TransportError::Protocol(format!("invalid mailbox {name:?}: {e}")))
}

fn sequence_set(range: UidRange) -> TransportResult<String> {
    match range {
        UidRange::All => Ok("1:*".to_string()),
        UidRange::Interval { from, to } => Ok(format!("{from}:{to}")),
    }
}

fn sequence_set_of_uids(uids: &[u32]) -> TransportResult<String> {
    // Sort so the set stays canonical ("1,5,9" not "9,1,5"); servers accept
    // either but sorted sets read better in logs.
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    Ok(sorted
        .iter()
        .map(|u| u.to_string())
        .collect::<Vec<_>>()
        .join(","))
}

fn flags_of(items: Vec<FlagFetch<'_>>) -> Vec<String> {
    items
        .into_iter()
        .map(|f| match f {
            FlagFetch::Flag(flag) => flag.to_string(),
            FlagFetch::Recent => "\\Recent".to_string(),
        })
        .collect()
}

/// The header field names the backfill needs — exactly spec §4.3's list
/// (RFC 5322 core, threading chain, list unsubscribe). Requesting them
/// explicitly keeps the FETCH small. X-GM-THRID is absent: Gmail provides
/// it as a FETCH item, not a header, and io-imap does not model that item.
const HEADER_FIELDS: [&str; 12] = [
    "FROM",
    "TO",
    "CC",
    "SUBJECT",
    "DATE",
    "MESSAGE-ID",
    "IN-REPLY-TO",
    "REFERENCES",
    "REPLY-TO",
    "CONTENT-TYPE",
    "LIST-UNSUBSCRIBE",
    "LIST-UNSUBSCRIBE-POST",
];

fn header_section() -> Section<'static> {
    let names = HEADER_FIELDS
        .iter()
        .map(|f| AString::try_from(*f).expect("header field name is a valid astring"))
        .collect::<Vec<_>>();
    Section::HeaderFields(
        None,
        Vec1::try_from(names).expect("header field list is never empty"),
    )
}

fn fetch_options() -> ImapMessageFetchOptions {
    ImapMessageFetchOptions {
        uid: true,
        modifiers: vec![],
    }
}

impl MailTransport for ImapTransport {
    fn capabilities(&mut self) -> TransportResult<Vec<String>> {
        Ok(self
            .client
            .capability()?
            .iter()
            .map(|c| c.to_string())
            .collect())
    }

    fn list_folders(&mut self) -> TransportResult<Vec<FolderInfo>> {
        let reference = mailbox_owned("")?;
        let pattern =
            ListMailbox::try_from("*").map_err(|e| TransportError::Protocol(e.to_string()))?;
        let rows = self.client.list(reference, pattern)?;
        let subscribed: Vec<String> = self
            .client
            .lsub(
                mailbox_owned("")?,
                ListMailbox::try_from("*").map_err(|e| TransportError::Protocol(e.to_string()))?,
            )?
            .into_iter()
            .map(|(mb, _, _)| mailbox_str(&mb))
            .collect();

        let raw: Vec<RawListedFolder> = rows
            .into_iter()
            .map(|(mailbox, delimiter, attrs)| {
                let name = mailbox_str(&mailbox);
                let is_noselect = attrs
                    .iter()
                    .any(|a| matches!(a, FlagNameAttribute::Noselect));
                let attr_strings = attrs.iter().map(|a| a.to_string()).collect();
                let is_sub = subscribed.iter().any(|s| s == &name);
                RawListedFolder {
                    name,
                    delimiter: delimiter.map(|d| d.inner()),
                    attrs: attr_strings,
                    noselect: is_noselect,
                    subscribed: is_sub,
                }
            })
            .collect();
        Ok(classify_listed_folders(raw))
    }

    fn select(&mut self, mailbox: &str) -> TransportResult<SelectData> {
        let data = self.client.select(
            mailbox_owned(mailbox)?,
            ImapMailboxSelectOptions { parameters: vec![] },
        )?;
        Ok(SelectData {
            uidvalidity: data.uid_validity.map(|n| n.get()).unwrap_or(0),
            uidnext: data.uid_next.map(|n| n.get()).unwrap_or(0),
            highestmodseq: data.highest_mod_seq.map(|s| s.to_string()),
        })
    }

    fn uid_fetch_headers(&mut self, range: UidRange) -> TransportResult<Vec<FetchedMeta>> {
        let set = sequence_set(range)?;
        let items = MacroOrMessageDataItemNames::MessageDataItemNames(vec![
            MessageDataItemName::Uid,
            MessageDataItemName::Flags,
            MessageDataItemName::InternalDate,
            MessageDataItemName::Rfc822Size,
            MessageDataItemName::BodyExt {
                section: Some(header_section()),
                partial: None,
                peek: true,
            },
        ]);
        let map = self.client.fetch(
            set.as_str()
                .try_into()
                .map_err(|e| TransportError::Protocol(format!("bad sequence set {set:?}: {e}")))?,
            items,
            fetch_options(),
        )?;

        let mut metas: Vec<FetchedMeta> = map
            .into_iter()
            .map(|(seq, items)| extract_header_meta(seq.get(), items))
            .collect();

        if self.has_cap("X-GM-EXT-1") && !metas.is_empty() {
            let uids: Vec<u32> = metas.iter().map(|m| m.uid).collect();
            let mut gm_map = HashMap::new();
            for chunk in uids.chunks(200) {
                if let Ok(uid_set) = sequence_set_of_uids(chunk) {
                    let cmd = format!("XGM1 UID FETCH {uid_set} (UID X-GM-THRID X-GM-MSGID)\r\n");
                    match self.client.raw(cmd.as_bytes()) {
                        Ok(resp) => {
                            gm_map.extend(parse_gm_fetch_response(&resp));
                        }
                        Err(e) => {
                            crate::platform::applog::record(
                                "warn",
                                format!("X-GM-EXT-1 metadata fetch skipped: {e}"),
                            );
                        }
                    }
                }
            }
            for meta in &mut metas {
                if let Some((gm_thrid, gm_msgid)) = gm_map.remove(&meta.uid) {
                    if let Some(t) = gm_thrid {
                        meta.thrid = Some(format!("gm:{t}"));
                    }
                    meta.x_gm_msgid = gm_msgid;
                }
            }
        }

        Ok(metas)
    }

    fn status_unseen(&mut self, mailbox: &str) -> TransportResult<(u32, u32)> {
        let items = self.client.status(
            mailbox_owned(mailbox)?,
            Cow::Owned(vec![
                StatusDataItemName::Messages,
                StatusDataItemName::Unseen,
            ]),
        )?;
        let mut messages = 0u32;
        let mut unseen = 0u32;
        for item in items {
            match item {
                StatusDataItem::Messages(n) => messages = n,
                StatusDataItem::Unseen(n) => unseen = n,
                _ => {}
            }
        }
        Ok((messages, unseen))
    }

    fn uid_search_all(&mut self) -> TransportResult<Vec<u32>> {
        let keys = Vec1::try_from(vec![SearchKey::All]).expect("one search key is never empty");
        Ok(self
            .client
            .search(keys, ImapMessageSearchOptions { uid: true })?
            .into_iter()
            .map(|uid| uid.get())
            .collect())
    }

    fn fetch_flags(&mut self, range: UidRange) -> TransportResult<Vec<(u32, Vec<String>)>> {
        let set = sequence_set(range)?;
        let items = MacroOrMessageDataItemNames::MessageDataItemNames(vec![
            MessageDataItemName::Uid,
            MessageDataItemName::Flags,
        ]);
        let map = self.client.fetch(
            set.as_str()
                .try_into()
                .map_err(|e| TransportError::Protocol(format!("bad sequence set {set:?}: {e}")))?,
            items,
            fetch_options(),
        )?;
        Ok(map
            .into_iter()
            .map(|(seq, items)| extract_flag_entry(seq.get(), items))
            .collect())
    }

    fn uid_store_add(&mut self, uids: &[u32], flags: &[String]) -> TransportResult<()> {
        self.store_flags(uids, flags, StoreType::Add)
    }

    fn uid_store_remove(&mut self, uids: &[u32], flags: &[String]) -> TransportResult<()> {
        self.store_flags(uids, flags, StoreType::Remove)
    }

    fn uid_move(&mut self, uids: &[u32], mailbox: &str) -> TransportResult<u32> {
        if uids.is_empty() {
            return Ok(0);
        }
        let set = sequence_set_of_uids(uids)?;
        let copyuid = self.client.r#move(
            set.as_str()
                .try_into()
                .map_err(|e| TransportError::Protocol(format!("bad sequence set {set:?}: {e}")))?,
            mailbox_owned(mailbox)?,
            ImapMessageMoveOptions { uid: true },
        )?;
        Ok(copyuid
            .and_then(|(_, _, dest)| dest.first().copied())
            .unwrap_or(0))
    }

    fn fetch_body(&mut self, uid: u32) -> TransportResult<Option<BodyData>> {
        let set = uid.to_string();
        let items = MacroOrMessageDataItemNames::MessageDataItemNames(vec![
            MessageDataItemName::Uid,
            MessageDataItemName::BodyExt {
                section: None,
                partial: None,
                peek: true,
            },
        ]);
        let map = self.client.fetch(
            set.as_str()
                .try_into()
                .map_err(|e| TransportError::Protocol(format!("bad sequence set {set:?}: {e}")))?,
            items,
            fetch_options(),
        )?;
        // io-imap collects *every* untagged FETCH seen during the command
        // (unsolicited flag pushes included), keyed by sequence number. Prefer
        // exact UID match; allow a sole UID-less BodyExt response as fallback.
        let entries: Vec<_> = map.into_values().collect();
        let Some(items) = pick_body_items(entries, uid) else {
            return Ok(None);
        };
        let raw = items.into_iter().find_map(|item| match item {
            MessageDataItem::BodyExt { data, .. } => data.into_option(),
            _ => None,
        });
        let Some(raw) = raw else {
            // The server answered OK without a body (NIL literal): an empty
            // body is data, not an error.
            return Ok(Some(BodyData::default()));
        };

        // MIME extraction happens here, in the transport layer, so the store
        // keeps raw text/html exactly as spec §3 defines; sanitization is a
        // render-time concern.
        Ok(Some(super::mime::body_from_raw(&raw)))
    }

    fn idle_once(&mut self, timeout_secs: u64) -> TransportResult<IdleEvent> {
        self.client.noop()?;
        std::thread::sleep(std::time::Duration::from_secs(timeout_secs));
        Ok(IdleEvent::Quiet)
    }

    fn append(&mut self, mailbox: &str, message: &[u8], flags: &[String]) -> TransportResult<u32> {
        let flags = parse_flag_list(flags)?;
        let opts = ImapMessageAppendOptions {
            flags,
            date: None,
            non_sync: false,
        };
        // APPENDUID is (uid_validity, uid) for a single message; servers
        // without UIDPLUS return None and the caller sees 0.
        Ok(self
            .client
            .append(mailbox_owned(mailbox)?, message, opts)?
            .1
            .map_or(0, |(_, uid)| uid))
    }

    fn uid_search(&mut self, field: SearchField, needle: &str) -> TransportResult<Vec<u32>> {
        let astring = AString::try_from(needle.to_string())
            .map_err(|e| TransportError::Protocol(format!("bad search needle {needle:?}: {e}")))?;
        let key = match field {
            SearchField::Subject => SearchKey::Subject(astring),
            SearchField::From => SearchKey::From(astring),
            SearchField::To => SearchKey::To(astring),
            SearchField::Text => SearchKey::Text(astring),
        };
        Ok(self
            .client
            .search(
                Vec1::try_from(vec![key]).expect("one search key is never empty"),
                ImapMessageSearchOptions { uid: true },
            )?
            .into_iter()
            .map(|uid| uid.get())
            .collect())
    }
}

impl ImapTransport {
    fn store_flags(
        &mut self,
        uids: &[u32],
        flags: &[String],
        kind: StoreType,
    ) -> TransportResult<()> {
        if uids.is_empty() || flags.is_empty() {
            return Ok(());
        }
        let set = sequence_set_of_uids(uids)?;
        let flags = parse_flag_list(flags)?;
        let _echo = self.client.store(
            set.as_str()
                .try_into()
                .map_err(|e| TransportError::Protocol(format!("bad sequence set {set:?}: {e}")))?,
            kind,
            flags,
            ImapMessageStoreOptions { uid: true },
        )?;
        Ok(())
    }
}

/// `Flag<'static>` from owned strings: known system flags map to their
/// variants via `Flag::system`, `\…` others become `Extension`, bare words
/// become `Keyword` — exactly how `Flag::try_from(&str)` resolves, but on
/// owned data so the result outlives the input slice.
fn parse_flag_list(flags: &[String]) -> TransportResult<Vec<Flag<'static>>> {
    flags
        .iter()
        .map(|f| {
            let stripped = f.strip_prefix('\\').unwrap_or(f);
            let atom = Atom::try_from(stripped.to_owned())
                .map_err(|e| TransportError::Protocol(format!("invalid flag {f:?}: {e}")))?;
            Ok(if f.starts_with('\\') {
                Flag::system(atom)
            } else {
                Flag::keyword(atom)
            })
        })
        .collect()
}

struct RawListedFolder {
    name: String,
    delimiter: Option<char>,
    attrs: Vec<String>,
    noselect: bool,
    subscribed: bool,
}

fn rfc6154_role(name: &str, attrs: &[String]) -> Option<SpecialRole> {
    if name.eq_ignore_ascii_case("INBOX") {
        return Some(SpecialRole::Inbox);
    }
    attrs
        .iter()
        .find_map(|attr| match attr.to_ascii_lowercase().as_str() {
            "\\sent" => Some(SpecialRole::Sent),
            "\\drafts" => Some(SpecialRole::Drafts),
            "\\trash" => Some(SpecialRole::Trash),
            "\\junk" => Some(SpecialRole::Junk),
            "\\archive" => Some(SpecialRole::Archive),
            "\\all" => Some(SpecialRole::All),
            _ => None,
        })
}

/// Name/path fallback heuristics used ONLY when an account omits RFC 6154
/// `SPECIAL-USE` attributes for a given role.
fn fallback_role_for_name(name: &str, delimiter: Option<char>) -> Option<SpecialRole> {
    let full = name.trim().to_ascii_lowercase();
    if full == "inbox" {
        return Some(SpecialRole::Inbox);
    }
    let sep = delimiter.unwrap_or_else(|| {
        if full.contains('.') && !full.contains('/') {
            '.'
        } else {
            '/'
        }
    });
    let leaf = full.rsplit(sep).next().unwrap_or(&full).trim();

    match full.as_str() {
        "[gmail]/all mail" | "[googlemail]/all mail" | "all mail" => return Some(SpecialRole::All),
        "[gmail]/sent mail" | "[googlemail]/sent mail" => return Some(SpecialRole::Sent),
        "[gmail]/drafts" | "[googlemail]/drafts" => return Some(SpecialRole::Drafts),
        "[gmail]/spam" | "[googlemail]/spam" => return Some(SpecialRole::Junk),
        "[gmail]/trash" | "[gmail]/bin" | "[googlemail]/trash" | "[googlemail]/bin" => {
            return Some(SpecialRole::Trash)
        }
        "[gmail]/archive" | "[googlemail]/archive" => return Some(SpecialRole::Archive),
        _ => {}
    }

    match leaf {
        "sent" | "sent items" | "sent messages" | "sent mail" => Some(SpecialRole::Sent),
        "drafts" | "draft" => Some(SpecialRole::Drafts),
        "trash" | "deleted" | "deleted items" | "deleted messages" | "bin" => {
            Some(SpecialRole::Trash)
        }
        "junk" | "junk email" | "junk e-mail" | "spam" | "bulk" | "bulk mail" => {
            Some(SpecialRole::Junk)
        }
        "archive" | "archives" => Some(SpecialRole::Archive),
        _ => None,
    }
}

/// Filters out `\Noselect` structural nodes (such as `[Gmail]`) and resolves
/// each selectable mailbox's special-use role: case-insensitive RFC 6154
/// attributes always win, with exact provider name fallbacks filling only gaps.
fn classify_listed_folders(rows: Vec<RawListedFolder>) -> Vec<FolderInfo> {
    let selectable: Vec<RawListedFolder> = rows.into_iter().filter(|r| !r.noselect).collect();
    let mut roles: Vec<Option<SpecialRole>> = selectable
        .iter()
        .map(|r| rfc6154_role(&r.name, &r.attrs))
        .collect();

    for (idx, row) in selectable.iter().enumerate() {
        if roles[idx].is_some() {
            continue;
        }
        if let Some(candidate) = fallback_role_for_name(&row.name, row.delimiter) {
            if !roles.contains(&Some(candidate)) {
                roles[idx] = Some(candidate);
            }
        }
    }

    selectable
        .into_iter()
        .zip(roles)
        .map(|(r, role)| FolderInfo {
            name: r.name,
            role,
            subscribed: r.subscribed,
        })
        .collect()
}

fn extract_header_meta<'a>(
    seq: u32,
    items: impl IntoIterator<Item = MessageDataItem<'a>>,
) -> FetchedMeta {
    let mut meta = FetchedMeta {
        uid: seq,
        ..Default::default()
    };
    for item in items {
        match item {
            MessageDataItem::Uid(uid) => meta.uid = uid.get(),
            MessageDataItem::Flags(flags) => meta.flags = flags_of(flags),
            MessageDataItem::InternalDate(date) => {
                meta.internaldate_ms = date.as_ref().timestamp_millis();
            }
            MessageDataItem::Rfc822Size(size) => meta.size = u64::from(size),
            MessageDataItem::BodyExt { data, .. } => {
                if let Some(bytes) = data.into_option() {
                    meta.headers = decode_header_block(&bytes);
                }
            }
            _ => {}
        }
    }
    meta
}

fn pick_body_items<'a, T: AsRef<[MessageDataItem<'a>]>>(entries: Vec<T>, uid: u32) -> Option<T> {
    let mut fallback_idx = None;
    let total = entries.len();
    for (idx, items) in entries.iter().enumerate() {
        let slice = items.as_ref();
        if slice
            .iter()
            .any(|item| matches!(item, MessageDataItem::Uid(u) if u.get() == uid))
        {
            return entries.into_iter().nth(idx);
        }
        if total == 1
            && !slice
                .iter()
                .any(|item| matches!(item, MessageDataItem::Uid(_)))
            && slice
                .iter()
                .any(|item| matches!(item, MessageDataItem::BodyExt { .. }))
        {
            fallback_idx = Some(idx);
        }
    }
    fallback_idx.and_then(|i| entries.into_iter().nth(i))
}

fn extract_flag_entry<'a>(
    seq: u32,
    items: impl IntoIterator<Item = MessageDataItem<'a>>,
) -> (u32, Vec<String>) {
    let mut uid = seq;
    let mut flags = Vec::new();
    for item in items {
        match item {
            MessageDataItem::Uid(u) => uid = u.get(),
            MessageDataItem::Flags(f) => flags = flags_of(f),
            _ => {}
        }
    }
    (uid, flags)
}

/// Parses untagged `FETCH (... UID <u32> X-GM-THRID <dec> X-GM-MSGID <dec>)` lines
/// returned by Gmail's `X-GM-EXT-1` raw passthrough (B-5).
pub(crate) fn parse_gm_fetch_response(raw: &str) -> HashMap<u32, (Option<String>, Option<String>)> {
    let mut out = HashMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('*') {
            continue;
        }
        let Some(open) = trimmed.find("FETCH (") else {
            continue;
        };
        let body = trimmed[open + "FETCH (".len()..]
            .strip_suffix(')')
            .unwrap_or(&trimmed[open + "FETCH (".len()..]);
        let tokens: Vec<&str> = body
            .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
            .filter(|s| !s.is_empty())
            .collect();
        let mut uid: Option<u32> = None;
        let mut gm_thrid: Option<String> = None;
        let mut gm_msgid: Option<String> = None;
        let mut i = 0;
        while i + 1 < tokens.len() {
            let key = tokens[i];
            let val = tokens[i + 1].trim_matches('"');
            if key.eq_ignore_ascii_case("UID") {
                uid = val.parse::<u32>().ok();
                i += 2;
            } else if key.eq_ignore_ascii_case("X-GM-THRID") {
                if !val.is_empty() && val.chars().all(|c| c.is_ascii_digit()) {
                    gm_thrid = Some(val.to_string());
                }
                i += 2;
            } else if key.eq_ignore_ascii_case("X-GM-MSGID") {
                if !val.is_empty() && val.chars().all(|c| c.is_ascii_digit()) {
                    gm_msgid = Some(val.to_string());
                }
                i += 2;
            } else {
                i += 1;
            }
        }
        if let Some(u) = uid {
            if gm_thrid.is_some() || gm_msgid.is_some() {
                out.insert(u, (gm_thrid, gm_msgid));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU32;

    #[test]
    fn extract_header_meta_prefers_uid_item_over_sequence_number() {
        let items = vec![
            MessageDataItem::Rfc822Size(512),
            MessageDataItem::Uid(NonZeroU32::new(42).unwrap()),
        ];
        let meta = extract_header_meta(1, items);
        assert_eq!(meta.uid, 42);
        assert_eq!(meta.size, 512);
    }

    #[test]
    fn extract_flag_entry_prefers_uid_item_over_sequence_number() {
        let seen = FlagFetch::Flag(Flag::Seen);
        let items = vec![
            MessageDataItem::Flags(vec![seen]),
            MessageDataItem::Uid(NonZeroU32::new(99).unwrap()),
        ];
        let (uid, flags) = extract_flag_entry(2, items);
        assert_eq!(uid, 99);
        assert_eq!(flags, vec!["\\Seen".to_string()]);
    }

    #[test]
    fn uses_starttls_matches_imap_scheme_only() {
        let plain = Url::parse("imap://mail.example.com:143").unwrap();
        let implicit = Url::parse("imaps://imap.gmail.com:993").unwrap();
        assert!(uses_starttls(&plain));
        assert!(!uses_starttls(&implicit));
    }

    #[test]
    fn classify_folders_parses_case_insensitive_rfc6154_and_skips_noselect() {
        let folders = classify_listed_folders(vec![
            RawListedFolder {
                name: "[Gmail]".into(),
                delimiter: Some('/'),
                attrs: vec!["\\HasChildren".into()],
                noselect: true,
                subscribed: false,
            },
            RawListedFolder {
                name: "INBOX".into(),
                delimiter: Some('/'),
                attrs: vec![],
                noselect: false,
                subscribed: true,
            },
            RawListedFolder {
                name: "[Gmail]/Gesendet".into(),
                delimiter: Some('/'),
                attrs: vec!["\\SENT".into()],
                noselect: false,
                subscribed: true,
            },
            RawListedFolder {
                name: "Custom Sent Archive".into(),
                delimiter: Some('/'),
                attrs: vec![],
                noselect: false,
                subscribed: true,
            },
            RawListedFolder {
                name: "[Gmail]/Entwuerfe".into(),
                delimiter: Some('/'),
                attrs: vec!["\\drafts".into()],
                noselect: false,
                subscribed: true,
            },
            RawListedFolder {
                name: "[Gmail]/Alle Nachrichten".into(),
                delimiter: Some('/'),
                attrs: vec!["\\all".into()],
                noselect: false,
                subscribed: true,
            },
            RawListedFolder {
                name: "[Gmail]/Spam".into(),
                delimiter: Some('/'),
                attrs: vec!["\\JUNK".into()],
                noselect: false,
                subscribed: false,
            },
            RawListedFolder {
                name: "[Gmail]/Papierkorb".into(),
                delimiter: Some('/'),
                attrs: vec!["\\trash".into()],
                noselect: false,
                subscribed: false,
            },
        ]);

        assert!(
            folders.iter().all(|f| f.name != "[Gmail]"),
            "Noselect parent excluded"
        );
        let role_of = |name: &str| folders.iter().find(|f| f.name == name).unwrap().role;
        assert_eq!(role_of("INBOX"), Some(SpecialRole::Inbox));
        assert_eq!(role_of("[Gmail]/Gesendet"), Some(SpecialRole::Sent));
        assert_eq!(role_of("[Gmail]/Entwuerfe"), Some(SpecialRole::Drafts));
        assert_eq!(role_of("[Gmail]/Alle Nachrichten"), Some(SpecialRole::All));
        assert_eq!(role_of("[Gmail]/Spam"), Some(SpecialRole::Junk));
        assert_eq!(role_of("[Gmail]/Papierkorb"), Some(SpecialRole::Trash));
    }

    #[test]
    fn classify_folders_falls_back_by_provider_names_without_overriding_rfc6154() {
        let outlook_style = classify_listed_folders(vec![
            RawListedFolder {
                name: "INBOX".into(),
                delimiter: Some('/'),
                attrs: vec![],
                noselect: false,
                subscribed: true,
            },
            RawListedFolder {
                name: "Sent Items".into(),
                delimiter: Some('/'),
                attrs: vec![],
                noselect: false,
                subscribed: true,
            },
            RawListedFolder {
                name: "Deleted Items".into(),
                delimiter: Some('/'),
                attrs: vec![],
                noselect: false,
                subscribed: true,
            },
            RawListedFolder {
                name: "Junk Email".into(),
                delimiter: Some('/'),
                attrs: vec![],
                noselect: false,
                subscribed: true,
            },
            RawListedFolder {
                name: "Archive".into(),
                delimiter: Some('/'),
                attrs: vec![],
                noselect: false,
                subscribed: true,
            },
            // Yahoo style Bulk Mail + Zoho Spam + custom duplicate folder test
            RawListedFolder {
                name: "Sent".into(),
                delimiter: Some('/'),
                attrs: vec![],
                noselect: false,
                subscribed: true,
            },
        ]);
        let role_of = |name: &str| outlook_style.iter().find(|f| f.name == name).unwrap().role;
        assert_eq!(role_of("Sent Items"), Some(SpecialRole::Sent));
        assert_eq!(role_of("Deleted Items"), Some(SpecialRole::Trash));
        assert_eq!(role_of("Junk Email"), Some(SpecialRole::Junk));
        assert_eq!(role_of("Archive"), Some(SpecialRole::Archive));
        // Secondary "Sent" does not hijack already-claimed SentItems fallback.
        assert_eq!(role_of("Sent"), None);

        // RFC 6154 localized Sent wins over an unflagged "Sent" folder.
        let rfc_wins = classify_listed_folders(vec![
            RawListedFolder {
                name: "Sent".into(),
                delimiter: Some('/'),
                attrs: vec![],
                noselect: false,
                subscribed: true,
            },
            RawListedFolder {
                name: "Envoye".into(),
                delimiter: Some('/'),
                attrs: vec!["\\Sent".into()],
                noselect: false,
                subscribed: true,
            },
        ]);
        assert_eq!(rfc_wins[0].role, None);
        assert_eq!(rfc_wins[1].role, Some(SpecialRole::Sent));
    }

    #[test]
    fn parse_gm_fetch_response_extracts_thrid_and_msgid_by_uid() {
        let raw = concat!(
            "* 1 FETCH (X-GM-THRID 1789000000000001 X-GM-MSGID 1789000000000101 UID 42)\r\n",
            "* 2 FETCH (UID 43 X-GM-MSGID 1789000000000102 X-GM-THRID 1789000000000002)\r\n",
            "XGM1 OK Success\r\n",
        );
        let parsed = parse_gm_fetch_response(raw);
        assert_eq!(
            parsed.get(&42),
            Some(&(
                Some("1789000000000001".to_string()),
                Some("1789000000000101".to_string()),
            ))
        );
        assert_eq!(
            parsed.get(&43),
            Some(&(
                Some("1789000000000002".to_string()),
                Some("1789000000000102".to_string()),
            ))
        );
    }

    #[test]
    fn pick_body_items_handles_explicit_uid_and_uidless_fallback() {
        use io_imap::types::core::NString;
        let body_bytes: Vec<u8> = b"body".to_vec();
        let make_body = || MessageDataItem::BodyExt {
            section: None,
            origin: None,
            data: NString::try_from(body_bytes.as_slice()).unwrap(),
        };
        let wrong_uid = vec![MessageDataItem::Uid(99u32.try_into().unwrap()), make_body()];
        let right_uid = vec![MessageDataItem::Uid(42u32.try_into().unwrap()), make_body()];
        assert!(pick_body_items(vec![wrong_uid.clone()], 42).is_none());
        assert!(pick_body_items(vec![wrong_uid, right_uid], 42).is_some());

        let uidless = vec![make_body()];
        assert!(pick_body_items(vec![uidless], 42).is_some());
    }
}
