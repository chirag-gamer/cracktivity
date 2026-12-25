//! JWZ message threading (D-010) over the header fields the engine fetches.
//! Root identity = root message's Message-ID, or `subj:<normalized>` for
//! subject-grouped orphans. Provider-native X-GM-THRID short-circuits before
//! this runs (spec §4).

use std::collections::{HashMap, VecDeque};

const THIRTY_DAYS_MS: i64 = 30 * 86_400_000;
const REPLY_FWD_PREFIXES: &[&str] = &["re:", "fwd:", "fw:", "aw:", "sv:", "odp:", "antw:", "tr:"];

/// Inputs as persisted on `messages`.
#[derive(Debug, Clone, Default)]
pub struct ThreadInput {
    /// Message row id (used as the returned grouping key).
    pub id: i64,
    pub message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references_raw: Option<String>,
    pub subject: Option<String>,
    /// Lowercased participant email addresses (from + to + cc) for B-5 safe subject fallback.
    pub participants: Vec<String>,
    /// Message timestamp in epoch ms (`0` if absent in synthetic unit inputs).
    pub date_ms: i64,
    /// Provider-native Gmail thread ID (`"gm:<id>"`) when `X-GM-THRID` was fetched.
    pub gm_thrid: Option<String>,
}

/// Output: row id → thread identity, plus the normalized subject of that
/// thread (for the `threads.subject_norm` column).
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadAssignment {
    pub id: i64,
    pub thrid: String,
    pub subject_norm: Option<String>,
}

struct Container {
    msg: Option<usize>, // index into the input vec
    parent: Option<String>,
    children: Vec<String>,
}

pub fn has_reply_or_fwd_prefix(subject: Option<&str>) -> bool {
    let Some(s) = subject else {
        return false;
    };
    let lower = s.trim_start().to_ascii_lowercase();
    REPLY_FWD_PREFIXES.iter().any(|p| lower.starts_with(p))
}

/// Subject normalization per JWZ §6: strip reply/forward prefixes repeatedly,
/// drop list tags, lowercase, collapse whitespace, strip punctuation.
pub fn normalize_subject(subject: Option<&str>) -> Option<String> {
    let mut s = subject?.trim().to_string();
    loop {
        let lower = s.to_ascii_lowercase();
        let stripped = REPLY_FWD_PREFIXES.iter().find_map(|p| {
            // Case-insensitive prefix match; keep the original casing after it.
            lower
                .starts_with(*p)
                .then(|| s.get(p.len()..))?
                .map(|rest| rest.trim_start().to_string())
        });
        match stripped {
            Some(next) if !next.is_empty() => s = next,
            _ => break,
        }
    }
    // Drop mailing-list tags like [dev] at the start.
    if s.starts_with('[') {
        if let Some(end) = s.find(']') {
            s = s[end + 1..].trim_start().to_string();
        }
    }
    let cleaned: String = s
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn shares_participant(a: &[String], b: &[String]) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a.iter().any(|x| b.iter().any(|y| x == y))
}

fn can_subject_merge(a: &ThreadInput, b: &ThreadInput) -> bool {
    if !(has_reply_or_fwd_prefix(a.subject.as_deref())
        || has_reply_or_fwd_prefix(b.subject.as_deref()))
    {
        return false;
    }
    if !shares_participant(&a.participants, &b.participants) {
        return false;
    }
    a.date_ms == 0 || b.date_ms == 0 || (a.date_ms - b.date_ms).abs() <= THIRTY_DAYS_MS
}

fn clean_msg_id(raw: Option<&str>) -> Option<String> {
    raw.map(|s| s.trim().trim_matches(|c| c == '<' || c == '>').to_string())
        .filter(|s| !s.is_empty())
}

/// Assigns thread identities for a batch of messages (any folder mix of one
/// account; JWZ threads span folders in classic clients, but our per-account
/// threads keep threading within one account, spec §3).
pub fn assign_threads(messages: &[ThreadInput]) -> Vec<ThreadAssignment> {
    let mut containers: HashMap<String, Container> = HashMap::new();
    let mut assigned: Vec<Option<String>> = vec![None; messages.len()];

    for (i, m) in messages.iter().enumerate() {
        if let Some(gm) = m.gm_thrid.as_deref().filter(|t| t.starts_with("gm:")) {
            assigned[i] = Some(gm.to_string());
            continue;
        }
        // Reference chain: References then In-Reply-To, deduped, self excluded.
        let mut refs: Vec<String> = Vec::new();
        if let Some(r) = &m.references_raw {
            for tok in r.split_whitespace() {
                let tok = tok.trim_matches(|c| c == '<' || c == '>');
                if !tok.is_empty() && !refs.iter().any(|x| x == tok) {
                    refs.push(tok.to_string());
                }
            }
        }
        if let Some(irt) = &m.in_reply_to {
            let tok = irt.trim().trim_matches(|c| c == '<' || c == '>');
            if !tok.is_empty() && !refs.iter().any(|x| x == tok) {
                refs.push(tok.to_string());
            }
        }

        let own_id = clean_msg_id(m.message_id.as_deref());

        let mut prev: Option<String> = None;
        for r in &refs {
            get_or_make(&mut containers, r);
            if let Some(p) = &prev {
                link(&mut containers, p, r);
            }
            prev = Some(r.clone());
        }

        // Own container (by Message-ID or a synthetic placeholder).
        let own_key = own_id.clone().unwrap_or_else(|| format!("#synthetic:{i}"));
        get_or_make(&mut containers, &own_key).msg = Some(i);
        if let Some(p) = &prev {
            // Guard against reference loops pointing back at ourselves.
            if *p != own_key {
                link(&mut containers, p, &own_key);
            }
        }
    }

    // Root set: containers whose parent chain terminates. Isolated singletons
    // wait for the strict subject fallback pass below.
    let mut isolated_by_subj: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, m) in messages.iter().enumerate() {
        if assigned[i].is_some() {
            continue;
        }
        let own_id = clean_msg_id(m.message_id.as_deref());
        let mut key = own_id.clone().unwrap_or_else(|| format!("#synthetic:{i}"));
        // Walk to the top of the reference chain.
        let mut hops = 0;
        while let Some(parent) = containers.get(&key).and_then(|c| c.parent.clone()) {
            key = parent;
            hops += 1;
            if hops > messages.len() + 1 {
                break; // defensive: loop guard for malformed reference cycles
            }
        }
        let root_msg = containers.get(&key).and_then(|c| c.msg);
        let isolated = containers
            .get(&key)
            .is_none_or(|c| c.parent.is_none() && c.children.is_empty());
        if isolated {
            if let Some(norm) = normalize_subject(m.subject.as_deref()) {
                isolated_by_subj.entry(norm).or_default().push(i);
            } else {
                assigned[i] = Some(format!("msg:{}", m.id));
            }
        } else {
            let thrid =
                match root_msg.and_then(|idx| clean_msg_id(messages[idx].message_id.as_deref())) {
                    Some(mid) => format!("<{mid}>"),
                    None => format!("ref:{key}"),
                };
            assigned[i] = Some(thrid);
        }
    }

    // Subject-merge fallback (B-5): only merge orphans when at least one has a
    // Re:/Fwd: prefix, they share a participant, and fall within 30 days.
    for (norm, idxs) in isolated_by_subj {
        if idxs.len() < 2 {
            let idx = idxs[0];
            assigned[idx] = Some(
                clean_msg_id(messages[idx].message_id.as_deref())
                    .map(|mid| format!("<{mid}>"))
                    .unwrap_or_else(|| format!("msg:{}", messages[idx].id)),
            );
            continue;
        }
        let mut visited = vec![false; idxs.len()];
        for start in 0..idxs.len() {
            if visited[start] {
                continue;
            }
            visited[start] = true;
            let mut comp = vec![idxs[start]];
            let mut q = VecDeque::new();
            q.push_back(start);
            while let Some(u_pos) = q.pop_front() {
                let u_idx = idxs[u_pos];
                for v_pos in 0..idxs.len() {
                    if !visited[v_pos]
                        && can_subject_merge(&messages[u_idx], &messages[idxs[v_pos]])
                    {
                        visited[v_pos] = true;
                        comp.push(idxs[v_pos]);
                        q.push_back(v_pos);
                    }
                }
            }
            if comp.len() == 1 {
                let idx = comp[0];
                assigned[idx] = Some(
                    clean_msg_id(messages[idx].message_id.as_deref())
                        .map(|mid| format!("<{mid}>"))
                        .unwrap_or_else(|| format!("msg:{}", messages[idx].id)),
                );
            } else {
                let min_id = comp.iter().map(|&idx| messages[idx].id).min().unwrap_or(0);
                let thrid = format!("subj:{norm}#{min_id}");
                for idx in comp {
                    assigned[idx] = Some(thrid.clone());
                }
            }
        }
    }

    messages
        .iter()
        .enumerate()
        .map(|(i, m)| ThreadAssignment {
            id: m.id,
            thrid: assigned[i]
                .clone()
                .unwrap_or_else(|| format!("msg:{}", m.id)),
            subject_norm: normalize_subject(m.subject.as_deref()),
        })
        .collect()
}

fn get_or_make<'a>(containers: &'a mut HashMap<String, Container>, id: &str) -> &'a mut Container {
    containers
        .entry(id.to_string())
        .or_insert_with(|| Container {
            msg: None,
            parent: None,
            children: Vec::new(),
        })
}

fn link(containers: &mut HashMap<String, Container>, parent: &str, child: &str) {
    if parent == child {
        return;
    }
    // Prevent cycles: never make an ancestor a child of its own descendant.
    let mut cursor = child.to_string();
    let mut hops = 0;
    while let Some(p) = containers.get(&cursor).and_then(|c| c.parent.clone()) {
        if p == parent {
            return; // already linked; would create a cycle
        }
        cursor = p;
        hops += 1;
        if hops > 10_000 {
            return;
        }
    }
    if let Some(c) = containers.get_mut(child) {
        c.parent = Some(parent.to_string());
    }
    if let Some(p) = containers.get_mut(parent) {
        p.children.push(child.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: i64, mid: &str, irt: Option<&str>, subject: &str) -> ThreadInput {
        ThreadInput {
            id,
            message_id: Some(mid.to_string()),
            in_reply_to: irt.map(|s| s.to_string()),
            references_raw: None,
            subject: Some(subject.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn reply_chain_groups_under_root() {
        let msgs = vec![
            msg(1, "a@x", None, "Launch plan"),
            msg(2, "b@x", Some("a@x"), "Re: Launch plan"),
            msg(3, "c@x", Some("b@x"), "Re: Launch plan"),
        ];
        let out = assign_threads(&msgs);
        assert_eq!(out[0].thrid, "<a@x>");
        assert_eq!(out[1].thrid, "<a@x>");
        assert_eq!(out[2].thrid, "<a@x>");
    }

    #[test]
    fn references_chain_outranks_missing_in_reply_to() {
        let msgs = vec![
            ThreadInput {
                id: 1,
                message_id: Some("a@x".into()),
                in_reply_to: None,
                references_raw: None,
                subject: Some("S".into()),
                ..Default::default()
            },
            ThreadInput {
                id: 2,
                message_id: Some("c@x".into()),
                in_reply_to: None,
                references_raw: Some("<a@x> <b@x>".into()),
                subject: Some("S".into()),
                ..Default::default()
            },
        ];
        let out = assign_threads(&msgs);
        assert_eq!(out[1].thrid, "<a@x>");
    }

    #[test]
    fn orphan_messages_group_by_normalized_subject() {
        let mut m1 = msg(1, "a@x", None, "Re: [list] Meeting Notes!");
        m1.participants = vec!["alice@x".into()];
        let mut m2 = msg(2, "b@x", None, "meeting notes");
        m2.participants = vec!["alice@x".into()];
        let out = assign_threads(&[m1, m2]);
        assert_eq!(out[0].thrid, out[1].thrid);
        assert!(out[0].thrid.starts_with("subj:meeting notes"));
    }

    #[test]
    fn fifty_seven_same_subject_notifications_without_references_stay_separate() {
        let base_ts = 1_760_000_000_000i64;
        let msgs: Vec<ThreadInput> = (1..=57)
            .map(|i| ThreadInput {
                id: i,
                message_id: Some(format!("alert-{i}@accounts.google.com")),
                subject: Some("Security alert".into()),
                participants: vec!["no-reply@accounts.google.com".into(), "me@gmail.com".into()],
                date_ms: base_ts + i * 60_000,
                ..Default::default()
            })
            .collect();
        let out = assign_threads(&msgs);
        let unique: std::collections::HashSet<&str> =
            out.iter().map(|a| a.thrid.as_str()).collect();
        assert_eq!(unique.len(), 57);
    }

    #[test]
    fn orphans_without_shared_participant_or_beyond_30_days_stay_separate() {
        let mut r1 = msg(1, "a@x", None, "Re: Invoice");
        r1.participants = vec!["alice@x".into()];
        r1.date_ms = 1_760_000_000_000;
        let mut r2 = msg(2, "b@x", None, "Re: Invoice");
        r2.participants = vec!["bob@y".into()];
        r2.date_ms = 1_760_000_000_000;
        let mut r3 = msg(3, "c@x", None, "Re: Invoice");
        r3.participants = vec!["alice@x".into()];
        r3.date_ms = 1_760_000_000_000 + 31 * 86_400_000;
        let out = assign_threads(&[r1, r2, r3]);
        assert_ne!(out[0].thrid, out[1].thrid);
        assert_ne!(out[0].thrid, out[2].thrid);
    }

    #[test]
    fn gmail_thrid_short_circuits_jwz() {
        let mut m = msg(1, "gm1@x", None, "Security alert");
        m.gm_thrid = Some("gm:1789000000000001".into());
        let out = assign_threads(&[m]);
        assert_eq!(out[0].thrid, "gm:1789000000000001");
    }

    #[test]
    fn forward_prefixes_normalize() {
        assert_eq!(
            normalize_subject(Some("FWD: AW: Re: Hello World")),
            normalize_subject(Some("hello world"))
        );
    }

    #[test]
    fn cyclic_references_terminate() {
        let msgs = vec![
            ThreadInput {
                id: 1,
                message_id: Some("a@x".into()),
                in_reply_to: Some("b@x".into()),
                references_raw: Some("<a@x>".into()),
                subject: Some("loop".into()),
                ..Default::default()
            },
            ThreadInput {
                id: 2,
                message_id: Some("b@x".into()),
                in_reply_to: Some("a@x".into()),
                references_raw: Some("<b@x>".into()),
                subject: Some("loop".into()),
                ..Default::default()
            },
        ];
        let out = assign_threads(&msgs);
        // Both must terminate on *some* identity without hanging.
        assert!(!out.is_empty());
    }
}
