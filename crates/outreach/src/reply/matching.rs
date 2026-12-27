//! Which sequence a message answers: by conversation, then by the mail headers that name our
//! message, then by address. Anything less certain is put to a person, never guessed.

use super::Row;
use crate::address::Address;
use crate::sequence::store::{self, Seq, Step};
use crate::sequence::{StepState, is_live};
use chausar_kernel::Result;
use chausar_kernel::rusqlite::Connection;
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// `<abc@host>` and `abc@host` are the same message id.
pub fn bare_id(raw: &str) -> String {
    raw.trim().trim_start_matches('<').trim_end_matches('>').trim().to_string()
}

#[derive(Debug, Clone)]
pub enum Found {
    One(Box<Seq>),
    /// It may belong to any of these. A person decides.
    Several(Vec<Seq>),
    Nobody,
}
impl Found {
    pub fn one(&self) -> Option<&Seq> {
        if let Found::One(s) = self { Some(s) } else { None }
    }
}

fn written(steps: &[Step]) -> bool {
    steps.iter().any(|s| {
        matches!(s.state, StepState::Sent | StepState::Uncertain | StepState::Sending | StepState::Bounced)
    })
}
/// Among sequences that all fit: the one still going wins over ones that ended, and two still
/// going are a question.
fn settle(c: &Connection, all: Vec<Seq>) -> Result<Option<Found>> {
    let mut sent = vec![];
    for s in all {
        if written(&store::steps(c, &s.id)?) {
            sent.push(s);
        }
    }
    let live: Vec<Seq> = sent.iter().filter(|s| is_live(s.state)).cloned().collect();
    Ok(match live.len() {
        0 => sent.into_iter().max_by_key(|s| s.updated_at).map(|s| Found::One(Box::new(s))),
        1 => live.into_iter().next().map(|s| Found::One(Box::new(s))),
        _ => Some(Found::Several(live)),
    })
}

/// Message ids named in `In-Reply-To` and `References`, the nearest first.
pub fn named(headers: &Value) -> (Vec<String>, Vec<String>) {
    let ids = |v: &Value| -> Vec<String> {
        match v {
            Value::String(s) => s.split_whitespace().map(bare_id).filter(|s| !s.is_empty()).collect(),
            Value::Array(a) => {
                a.iter().filter_map(Value::as_str).map(bare_id).filter(|s| !s.is_empty()).collect()
            }
            _ => vec![],
        }
    };
    (ids(&headers["in_reply_to"]), ids(&headers["references"]).into_iter().rev().take(50).collect())
}

pub fn find(c: &Connection, r: &Row) -> Result<Found> {
    if let Some(t) = &r.thread_id
        && let Some(f) = settle(c, store::in_thread(c, &r.workspace_id, t)?)?
    {
        return Ok(f);
    }
    let (direct, earlier) = named(&r.headers);
    for ids in [direct, earlier] {
        let mut hit: Vec<Seq> = vec![];
        for id in &ids {
            if let Some((s, _)) = store::by_rfc_id(c, &r.workspace_id, id)?
                && !hit.iter().any(|h| h.id == s.id)
            {
                hit.push(s);
            }
        }
        if let Some(f) = settle(c, hit)? {
            return Ok(f);
        }
    }
    if let Some(k) = &r.match_key
        && let Some(f) = settle(c, store::all_to(c, &r.workspace_id, k)?)?
    {
        return Ok(f);
    }
    let maybe = colleagues(c, r)?;
    Ok(if maybe.is_empty() { Found::Nobody } else { Found::Several(maybe) })
}

/// Someone else at the same company, answering under the same subject: likely forwarded, so a
/// person is asked, even when only one sequence fits.
fn colleagues(c: &Connection, r: &Row) -> Result<Vec<Seq>> {
    let Ok(who) = Address::parse(&r.address, Some(&r.channel)) else { return Ok(vec![]) };
    let (Some(host), false) = (who.domain(), who.is_personal()) else { return Ok(vec![]) };
    let subject = plain_subject(r.subject.as_deref().unwrap_or_default());
    if subject.is_empty() {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for s in store::live_at(c, &r.workspace_id, host)? {
        let steps = store::steps(c, &s.id)?;
        if written(&steps)
            && steps.iter().any(|st| st.subject.as_deref().map(plain_subject).as_ref() == Some(&subject))
        {
            out.push(s);
        }
    }
    out.truncate(20);
    Ok(out)
}
fn plain_subject(s: &str) -> String {
    static PREFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\s*(?:(?:re|fwd?|aw|wg|sv|tr|rv|antw)(?:\[\d+\])?\s*:\s*)+")
            .expect("built-in pattern")
    });
    PREFIX.replace(s, "").split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The message of ours that came back, when the notice names it: by its id, or by its conversation.
pub fn returned(c: &Connection, r: &Row, text: &str) -> Result<Option<(Seq, Step)>> {
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<([^<>\s@]{1,200}@[^<>\s]{1,200})>").expect("built-in pattern"));
    let (direct, earlier) = named(&r.headers);
    let quoted = ID.captures_iter(text).take(100).map(|m| m[1].to_string());
    for id in direct.into_iter().chain(earlier).chain(quoted) {
        if let Some(hit) = store::by_rfc_id(c, &r.workspace_id, &id)? {
            return Ok(Some(hit));
        }
    }
    let Some(t) = &r.thread_id else { return Ok(None) };
    // Only when the conversation belongs to one person: a notice must never be pinned on the wrong one.
    let all = store::in_thread(c, &r.workspace_id, t)?;
    if all.iter().any(|s| s.match_key != all[0].match_key) {
        return Ok(None);
    }
    let mut last: Option<(Seq, Step)> = None;
    for s in all {
        if let Some(st) = last_sent(c, &s)?
            && last.as_ref().is_none_or(|(_, l)| l.sending_at < st.sending_at)
        {
            last = Some((s, st));
        }
    }
    Ok(last)
}
/// The latest message of this sequence that left, or may have.
pub fn last_sent(c: &Connection, s: &Seq) -> Result<Option<Step>> {
    Ok(store::steps(c, &s.id)?
        .into_iter()
        .filter(|st| matches!(st.state, StepState::Sent | StepState::Uncertain))
        .max_by_key(|st| st.sending_at))
}

/// Addresses a bounce notice names, as compared, with how they were written.
pub fn addresses(text: &str) -> Vec<(String, String)> {
    static MAIL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)[a-z0-9._%+'-]{1,64}@(?:[a-z0-9-]{1,63}\.)+[a-z]{2,24}").expect("built-in pattern")
    });
    let mut seen = BTreeSet::new();
    MAIL.find_iter(text)
        .take(60)
        .filter_map(|m| Address::parse(m.as_str(), Some("email")).ok())
        .filter(|a| seen.insert(a.key()))
        .map(|a| (a.key(), a.text()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn subjects_compare_without_their_prefixes() {
        assert_eq!(plain_subject("RE: Fwd: Re[2]:  Your  garden plans"), "your garden plans");
        assert_eq!(plain_subject("Return of the plans"), "return of the plans");
        assert_eq!(plain_subject("Re:"), "");
    }
    #[test]
    fn ids_come_from_text_or_a_list() {
        let (d, e) = named(&json!({ "in_reply_to": " <a@x> ", "references": "<r1@x> <r2@x>" }));
        assert_eq!((d, e), (vec!["a@x".to_string()], vec!["r2@x".to_string(), "r1@x".to_string()]));
        let (d, e) = named(&json!({ "in_reply_to": null, "references": ["<r1@x>"] }));
        assert_eq!((d.len(), e), (0, vec!["r1@x".to_string()]));
    }
    #[test]
    fn a_notice_gives_the_addresses_it_names_once() {
        let got =
            addresses("Final-Recipient: rfc822; Asha@Example.com\nasha@example.com could not be reached");
        assert_eq!(
            got,
            [("asha@example.com".to_string(), Address::parse("Asha@Example.com", None).unwrap().text())]
        );
    }
}
