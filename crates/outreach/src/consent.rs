//! The consent ledger. Each row is something a person said, with the words, where they said it and
//! when. Nothing is ever inferred, edited or removed, and the answer to "may we?" is worked out
//! from the rows every time. Only who it was and their words go, when they ask to be forgotten.
//!
//! Scope is exact for a yes and generous for a no:
//! - a yes covers one purpose, on one channel, for the exact address it was given for;
//! - a no covers every way of writing that address, and `messages` or `*` covers every purpose.
//!
//! After a no, only a fresh yes from the person themselves counts: said later, recorded later.

mod yes;
use crate::address::{Address, consent_channel};
use crate::{About, sequence};
use chausar_kernel::forget::GONE;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, Row, params};
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Error, Facts, MINUTE, Ms, NewEvent, NewJob, Op, Result, Setup, Tx, enum_col,
    enum_str, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Purposes that mean "any contact at all" in a refusal. Never accepted in a yes.
pub const ANY: &str = "*";
/// How channels record a plain "stop".
pub const MESSAGES: &str = "messages";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GivenBy {
    /// They said it themselves (or a parent, for a child).
    Person,
    /// Someone else reported it, or it was not stated.
    #[default]
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ConsentEvidence")]
pub struct Evidence {
    /// Where it was said: `form:contact-page`, `inbox:msg_...`, `paper:2026-03-02`.
    pub source: String,
    /// The exact words they agreed to or wrote.
    #[serde(default)]
    pub text: String,
    /// Version of the wording they were shown.
    #[serde(default)]
    pub version: Option<String>,
    /// When they said it. Now, if left out.
    #[serde(default)]
    pub at: Option<Ms>,
    /// Whether the person said it themselves. Needed to undo an earlier refusal.
    #[serde(default)]
    pub given_by: GivenBy,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConsentRecordInput {
    /// Email address or phone number. Give this, `about`, or both.
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub about: Option<About>,
    /// What they agreed to, such as `newsletter` or `call_recording`. One record per purpose.
    pub purpose: String,
    /// `email`, `whatsapp`, `sms`, `call`... An email address implies `email`.
    #[serde(default)]
    pub channel: Option<String>,
    pub granted: bool,
    pub evidence: Evidence,
    /// When this agreement lapses, if they set an end.
    #[serde(default)]
    pub valid_until: Option<Ms>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConsentRecord {
    pub id: String,
    /// Order in the ledger.
    pub seq: i64,
    pub address: Option<String>,
    pub about: Option<About>,
    pub purpose: String,
    /// Absent: no channel was stated. For a refusal that means every channel.
    pub channel: Option<String>,
    pub granted: bool,
    pub evidence: Evidence,
    pub valid_until: Option<Ms>,
    pub recorded_by: String,
    pub recorded_at: Ms,
    #[serde(skip)]
    pub exact_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConsentQuery {
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub about: Option<About>,
    pub purpose: String,
    #[serde(default)]
    pub channel: Option<String>,
    /// Only count agreement to this version of the wording.
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConsentAnswer {
    pub allowed: bool,
    /// In plain words.
    pub why: String,
    /// They said no and have not said yes again since.
    pub withdrawn: bool,
    /// The record that decided it.
    pub record: Option<ConsentRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ConsentHistory {
    pub address: Option<String>,
    /// For chat ids, which mean nothing without their channel. `telegram:12345` works too.
    pub channel: Option<String>,
    pub about: Option<About>,
    pub purpose: Option<String>,
    pub limit: Option<u32>,
}

/// A question with its address already read.
pub struct Question<'a> {
    pub purpose: &'a str,
    pub channel: Option<&'a str>,
    pub exact_key: Option<&'a str>,
    pub about: Option<&'a About>,
    pub version: Option<&'a str>,
    pub now: Ms,
}

/// The rule itself, on the rows that concern this person. Order does not matter.
pub fn decide(rows: &[ConsentRecord], q: &Question) -> ConsentAnswer {
    let no_covers = |r: &&ConsentRecord| {
        !r.granted
            && (r.purpose == q.purpose || r.purpose == ANY || r.purpose == MESSAGES)
            && (r.channel.is_none() || q.channel.is_none() || r.channel.as_deref() == q.channel)
    };
    let at = |r: &ConsentRecord| r.evidence.at.unwrap_or(r.recorded_at);
    let no = rows.iter().filter(no_covers).max_by_key(|r| (at(r), r.seq));
    // Both senses of "earlier" lose: said before the refusal, or written down before it.
    let (no_at, no_seq) =
        rows.iter().filter(no_covers).fold((Ms::MIN, i64::MIN), |(a, s), r| (a.max(at(r)), s.max(r.seq)));
    let same_person = |r: &ConsentRecord| {
        (r.exact_key.is_some() && r.exact_key.as_deref() == q.exact_key)
            || (r.about.is_some() && r.about.as_ref() == q.about)
    };
    let yes: Vec<&ConsentRecord> =
        rows.iter().filter(|r| r.granted && r.purpose == q.purpose && same_person(r)).collect();
    let live = |r: &&&ConsentRecord| r.valid_until.is_none_or(|t| t > q.now);
    let worded = |r: &&&ConsentRecord| q.version.is_none() || r.evidence.version.as_deref() == q.version;
    let on_channel =
        |r: &&&ConsentRecord| r.channel.as_deref() == q.channel || r.channel.as_deref() == Some(ANY);
    let fresh = |r: &&&ConsentRecord| {
        no.is_none() || (at(r) > no_at && r.seq > no_seq && r.evidence.given_by == GivenBy::Person)
    };
    if let Some(r) =
        yes.iter().filter(live).filter(worded).filter(on_channel).filter(fresh).max_by_key(|r| r.seq)
    {
        return ConsentAnswer {
            allowed: true,
            why: "They agreed to this.".into(),
            withdrawn: false,
            record: Some((*r).clone()),
        };
    }
    let (why, record) = if let Some(no) = no {
        let again = yes.iter().any(|r| r.seq > no_seq);
        let why = if again {
            "They said no, and the later yes on record did not come from them after that."
        } else {
            "They said no. Only a new yes from them changes that."
        };
        (why.to_string(), Some(no.clone()))
    } else if let Some(r) = yes.iter().filter(live).filter(worded).max_by_key(|r| r.seq) {
        let why = match (&r.channel, q.channel) {
            (Some(c), Some(_)) => format!("They agreed on {c} only."),
            (Some(c), None) => format!("They agreed on {c} only. Say which channel you mean."),
            (None, _) => "They agreed, but the record does not say on which channel.".into(),
        };
        (why, Some((*r).clone()))
    } else if let Some(r) = yes.iter().filter(live).max_by_key(|r| r.seq) {
        ("They agreed to an earlier wording.".into(), Some((*r).clone()))
    } else if let Some(r) = yes.iter().max_by_key(|r| r.seq) {
        ("Their agreement has lapsed.".into(), Some((*r).clone()))
    } else {
        ("There is no record that they agreed to this.".into(), None)
    };
    ConsentAnswer { allowed: false, why, withdrawn: no.is_some(), record }
}

fn load(r: &Row) -> chausar_kernel::rusqlite::Result<ConsentRecord> {
    let about = match (r.get::<_, Option<String>>("about_type")?, r.get::<_, Option<String>>("about_id")?) {
        (Some(kind), Some(id)) => Some(About { kind, id }),
        _ => None,
    };
    Ok(ConsentRecord {
        id: r.get("id")?,
        seq: r.get("seq")?,
        address: r.get("address")?,
        about,
        purpose: r.get("purpose")?,
        channel: r.get("channel")?,
        granted: r.get("granted")?,
        evidence: Evidence {
            source: r.get("source")?,
            text: r.get("text")?,
            version: r.get("version")?,
            at: Some(r.get("at")?),
            given_by: enum_col(r, "given_by")?,
        },
        valid_until: r.get("valid_until")?,
        recorded_by: r.get("recorded_by")?,
        recorded_at: r.get("recorded_at")?,
        exact_key: r.get("exact_key")?,
    })
}
pub fn get(c: &Connection, id: &str) -> Result<ConsentRecord> {
    c.query_row("SELECT * FROM consent_records WHERE id=?", [id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("consent record", id))
}

/// Everything on record about a person: by any way of writing their address, or by record.
fn rows(c: &Connection, ws: &str, key: Option<&str>, about: Option<&About>) -> Result<Vec<ConsentRecord>> {
    let mut q = c.prepare_cached(
        "SELECT * FROM consent_records WHERE workspace_id=?1 AND match_key=?2
         UNION SELECT * FROM consent_records WHERE workspace_id=?1 AND about_type=?3 AND about_id=?4 ORDER BY seq",
    )?;
    let found = q.query_map(params![ws, key, about.map(|a| &a.kind), about.map(|a| &a.id)], load)?;
    Ok(found.collect::<chausar_kernel::rusqlite::Result<_>>()?)
}

pub fn check(c: &Connection, ws: &str, who: Option<&Address>, q: &Question) -> Result<ConsentAnswer> {
    let key = who.map(Address::key);
    // Phone review starts with a number. Read all of its direct links and
    // refusals in the same snapshot, even when the latest grant omitted the customer.
    // Only a refusal may follow a link. A yes still has to name the exact number.
    if q.channel == Some("call")
        && q.purpose == "service"
        && q.about.is_none()
        && let Some(key) = &key
    {
        let mut stmt = c.prepare_cached(
            "SELECT * FROM consent_records WHERE workspace_id=?1 AND match_key=?2
             UNION ALL SELECT * FROM consent_records WHERE workspace_id=?1 AND granted=0
               AND match_key IS NOT ?2 AND about_id IS NOT NULL
               AND (about_type, about_id) IN (
                 SELECT about_type, about_id FROM consent_records
                 WHERE workspace_id=?1 AND match_key=?2 AND about_id IS NOT NULL
               )",
        )?;
        let records =
            stmt.query_map([ws, key], load)?.collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
        return Ok(decide(&records, q));
    }
    Ok(decide(&rows(c, ws, key.as_deref(), q.about)?, q))
}

/// `Follow up!` and `follow_up` are the same purpose.
pub fn purpose_name(raw: &str) -> Result<String> {
    let p = raw.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join("_");
    let ok = !p.is_empty() && p.len() <= 60 && p.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c));
    if p == ANY || ok {
        Ok(p)
    } else {
        Err(Error::invalid("Say what it is for in a word or two, such as newsletter or call_recording."))
    }
}

fn channel_of(channel: Option<&str>, who: Option<&Address>, granted: bool) -> Option<String> {
    match (channel.map(str::trim).filter(|c| !c.is_empty()), who) {
        (Some(c), _) => Some(consent_channel(c)),
        // An email address can only be written to one way. A refusal with no channel covers them all.
        (None, Some(Address::Email { .. })) if granted => Some("email".into()),
        _ => None,
    }
}

pub fn record(tx: &Tx, ws: &str, actor: &str, i: ConsentRecordInput) -> Result<ConsentRecord> {
    let who = i
        .address
        .as_deref()
        .filter(|a| !a.trim().is_empty())
        .map(|a| Address::parse_in(a, i.channel.as_deref(), crate::settings::code(tx, ws)?.as_deref()))
        .transpose()?;
    if who.is_none() && i.about.is_none() {
        return Err(Error::invalid("Say who this is: an address, or the record it is about."));
    }
    let purpose = match i.purpose.trim().to_lowercase().as_str() {
        "all" | "any" | "everything" => ANY.into(),
        p => purpose_name(p)?,
    };
    if i.evidence.source.trim().is_empty() {
        return Err(Error::invalid("Say where they told you, such as a form, a message or a call."));
    }
    if i.granted {
        if purpose == ANY {
            return Err(Error::invalid("Agreement is always to something in particular.")
                .recovery("Record one purpose at a time, in the words they agreed to."));
        }
        if i.evidence.text.trim().is_empty() {
            return Err(Error::invalid("Include the exact words they agreed to.").recovery(
                "Without the words there is no proof. If you do not have them, ask the person again.",
            ));
        }
    }
    let at = i.evidence.at.unwrap_or(tx.now);
    if at > tx.now + 5 * MINUTE {
        return Err(Error::invalid("That date is in the future."));
    }
    let channel = channel_of(i.channel.as_deref(), who.as_ref(), i.granted);
    let (address, exact, key) =
        (who.as_ref().map(Address::text), who.as_ref().map(Address::exact), who.as_ref().map(Address::key));
    let forgotten =
        key.as_deref().map(|k| crate::suppression::forgotten(tx, ws, k)).transpose()?.unwrap_or(false);
    if forgotten && i.granted {
        return Err(Error::new(
            Code::NotAllowedNow,
            "They asked to be forgotten, so nothing they agree to is kept and they are not contacted.",
        ));
    }
    // One message is one statement, though the inbox and outreach may both report it. Nothing else is
    // ever taken for a repeat: the same words said again are a new decision.
    let source = i.evidence.source.trim();
    let same: Option<String> = if source.starts_with("inbox:") {
        tx.query_row(
            "SELECT id FROM consent_records WHERE workspace_id=?1 AND match_key IS ?2 AND purpose=?3 AND channel IS ?4 AND granted=?5 AND source=?6",
            params![ws, key, purpose, channel, i.granted, source],
            |r| r.get(0),
        )
        .optional()?
    } else {
        None
    };
    if let Some(id) = same {
        return get(tx, &id);
    }
    let id = new_id("cns");
    // Another no from someone already forgotten is noted like their others: without saying who.
    let said = |s: &str| if forgotten { GONE.to_string() } else { s.to_string() };
    let about = i.about.as_ref().filter(|_| !forgotten);
    let shown = if forgotten { (None, None, None) } else { (address, exact, key.clone()) };
    tx.execute(
        "INSERT INTO consent_records(id,workspace_id,address,exact_key,match_key,about_type,about_id,purpose,channel,granted,given_by,source,text,version,at,valid_until,recorded_by,recorded_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            id, ws, shown.0, shown.1, shown.2, about.map(|a| &a.kind), about.map(|a| &a.id), purpose, channel, i.granted,
            enum_str(&i.evidence.given_by)?, said(i.evidence.source.trim()), said(&i.evidence.text.chars().take(10_000).collect::<String>()), i.evidence.version, at, i.valid_until, actor, tx.now
        ],
    )?;
    tx.emit(NewEvent::new(
        ws,
        "consent",
        "recorded",
        &id,
        json!({ "purpose": purpose, "channel": channel, "granted": i.granted, "about": about }),
    ))?;
    if !forgotten {
        tx.enqueue(
            NewJob::new(ws, crate::project::CONSENT_JOB, json!({ "id": id }))
                .dedupe(format!("outreach.consent:{id}")),
        )?;
    }
    if !i.granted
        && let Some(k) = &key
    {
        sequence::refused(tx, ws, k, &purpose, channel.as_deref())?;
    }
    get(tx, &id)
}

pub fn history(c: &Connection, ws: &str, i: ConsentHistory) -> Result<Vec<ConsentRecord>> {
    let key = match (&i.address, &i.channel) {
        (Some(a), Some(ch)) => {
            let code = crate::settings::code(c, ws)?;
            Some(Address::parse_in(a, Some(ch), code.as_deref())?.key())
        }
        (Some(a), None) => Some(any_channel(c, ws, a)?),
        (None, _) => None,
    };
    if key.is_none() && i.about.is_none() {
        let mut q = c.prepare_cached("SELECT * FROM consent_records WHERE workspace_id=?1 AND (?2 IS NULL OR purpose=?2) ORDER BY seq DESC LIMIT ?3")?;
        let all = q.query_map(params![ws, i.purpose, i.limit.unwrap_or(200).min(1000)], load)?;
        return Ok(all.collect::<chausar_kernel::rusqlite::Result<_>>()?);
    }
    let mut found = rows(c, ws, key.as_deref(), i.about.as_ref())?;
    found.retain(|r| i.purpose.as_ref().is_none_or(|p| &r.purpose == p));
    found.reverse();
    found.truncate(i.limit.unwrap_or(200).min(1000) as usize);
    Ok(found)
}
/// The key for an address typed without saying the channel, including `telegram:12345`.
pub(crate) fn any_channel(c: &Connection, ws: &str, raw: &str) -> Result<String> {
    let code = crate::settings::code(c, ws)?;
    Address::parse_in(raw, None, code.as_deref()).map(|a| a.key()).or_else(|e| {
        match raw.trim().split_once(':') {
            Some((ch, id)) if !ch.is_empty() && !id.is_empty() => {
                Address::parse(id, Some(ch)).map(|a| a.key())
            }
            _ => Err(e),
        }
    })
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::write("consent.record", "Record what someone agreed to or refused")
            .describe("Add to the consent ledger: one purpose, one channel, the exact words, where and when they said it. Use granted=false for a stop or a withdrawal, which takes effect at once. Never record an agreement you only assume: there must be words from the person. Agents recording an agreement are checked by the owner.")
            .facts(|v| Facts {
                recipient: v["address"].as_str().map(Into::into),
                object_id: v["about"]["id"].as_str().map(Into::into),
                // A refusal only makes us do less. An agreement widens what may be sent.
                effect: (v["granted"] != json!(false)).then_some(Effect::Admin),
                summary: Some(format!(
                    "Record that {} {} \"{}\"",
                    v["address"].as_str().unwrap_or("someone"),
                    if v["granted"] == json!(false) { "refused" } else { "agreed to" },
                    v["purpose"].as_str().unwrap_or("something")
                )),
                ..Default::default()
            })
            .shows_or(yes::record),
        |c: Ctx, i: ConsentRecordInput| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| record(tx, &ws, &c.actor.to_string(), i))
        },
    );
    o.add(
        Op::read("consent.check", "Check whether someone agreed")
            .describe("Whether this person agreed to this purpose on this channel, and which record says so. No record means no."),
        |c: Ctx, i: ConsentQuery| async move {
            let ws = c.workspace()?.to_string();
            let purpose = purpose_name(&i.purpose)?;
            c.read(|db| {
                let code = crate::settings::code(db, &ws)?;
                let who = i.address.as_deref().map(|a| Address::parse_in(a, i.channel.as_deref(), code.as_deref())).transpose()?;
                if who.is_none() && i.about.is_none() {
                    return Err(Error::invalid("Say who this is: an address, or the record it is about."));
                }
                let channel = channel_of(i.channel.as_deref(), who.as_ref(), true);
                let exact = who.as_ref().map(Address::exact);
                let q = Question { purpose: &purpose, channel: channel.as_deref(), exact_key: exact.as_deref(), about: i.about.as_ref(), version: i.version.as_deref(), now: c.k.now() };
                check(db, &ws, who.as_ref(), &q)
            })
        },
    );
    o.add(
        Op::read("consent.history", "Consent history of a person")
            .describe("Everything on record for an address or a customer, newest first. Records are kept even after the customer is deleted."),
        |c: Ctx, i: ConsentHistory| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| history(db, &ws, i))
        },
    );
}

/// Record a stop that arrived as a message.
pub fn stopped(tx: &Tx, ws: &str, channel: &str, address: &str, message_id: &str, text: &str) -> Result<()> {
    let input = ConsentRecordInput {
        address: Some(address.into()),
        about: None,
        purpose: MESSAGES.into(),
        channel: Some(channel.into()),
        granted: false,
        evidence: Evidence {
            source: format!("inbox:{message_id}"),
            text: text.chars().take(500).collect(),
            version: None,
            at: None,
            given_by: GivenBy::Person,
        },
        valid_until: None,
    };
    record(tx, ws, &Actor::system("outreach").to_string(), input).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn row(
        seq: i64,
        at: Ms,
        granted: bool,
        purpose: &str,
        channel: Option<&str>,
        given_by: GivenBy,
    ) -> ConsentRecord {
        ConsentRecord {
            id: format!("c{seq}"),
            seq,
            address: None,
            about: None,
            purpose: purpose.into(),
            channel: channel.map(Into::into),
            granted,
            evidence: Evidence {
                source: "t".into(),
                text: "ok".into(),
                version: None,
                at: Some(at),
                given_by,
            },
            valid_until: None,
            recorded_by: "owner".into(),
            recorded_at: at,
            exact_key: Some("a@x.example".into()),
        }
    }
    fn ask<'a>(purpose: &'a str, channel: Option<&'a str>) -> Question<'a> {
        Question { purpose, channel, exact_key: Some("a@x.example"), about: None, version: None, now: 1_000 }
    }
    use GivenBy::{Other, Person};

    #[test]
    fn a_yes_never_widens() {
        let yes = [row(1, 10, true, "newsletter", Some("email"), Person)];
        assert!(decide(&yes, &ask("newsletter", Some("email"))).allowed);
        assert!(!decide(&yes, &ask("marketing", Some("email"))).allowed);
        assert!(!decide(&yes, &ask("newsletter", Some("sms"))).allowed);
        assert!(!decide(&yes, &ask("newsletter", None)).allowed, "a channel must be named");
        let mut other = ask("newsletter", Some("email"));
        other.exact_key = Some("a+x@x.example");
        assert!(!decide(&yes, &other).allowed, "given for one address");
        assert!(!decide(&[], &ask("newsletter", Some("email"))).allowed);
    }

    #[test]
    fn a_no_wins_until_they_say_yes_again() {
        let yes = row(1, 10, true, "newsletter", Some("email"), Person);
        let no = row(2, 20, false, MESSAGES, None, Person);
        let q = ask("newsletter", Some("email"));
        let a = decide(&[yes.clone(), no.clone()], &q);
        assert!(!a.allowed && a.withdrawn);
        // Reported by staff, or an old paper form typed in later, or a yes noted before the no.
        assert!(!decide(&[no.clone(), row(3, 30, true, "newsletter", Some("email"), Other)], &q).allowed);
        assert!(!decide(&[no.clone(), row(3, 15, true, "newsletter", Some("email"), Person)], &q).allowed);
        assert!(!decide(&[row(1, 30, true, "newsletter", Some("email"), Person), no.clone()], &q).allowed);
        let a = decide(&[no, row(3, 30, true, "newsletter", Some("email"), Person)], &q);
        assert!(a.allowed && !a.withdrawn);
    }

    #[test]
    fn agreement_can_lapse_and_wording_can_change() {
        let mut r = row(1, 10, true, "voice", None, Person);
        r.valid_until = Some(999);
        assert_eq!(decide(&[r.clone()], &ask("voice", None)).why, "Their agreement has lapsed.");
        r.valid_until = Some(2_000);
        r.evidence.version = Some("1".into());
        let mut q = ask("voice", None);
        assert!(decide(&[r.clone()], &q).allowed);
        q.version = Some("2");
        assert!(!decide(&[r], &q).allowed);
    }

    proptest! {
        /// For any history: a yes is found only if a matching yes exists, and never when the last
        /// thing recorded about this purpose was a refusal.
        #[test]
        fn any_history(h in prop::collection::vec((any::<bool>(), 0i64..50, 0usize..4, 0usize..3, any::<bool>()), 0..12)) {
            let purposes = ["newsletter", "marketing", MESSAGES, ANY];
            let channels = [None, Some("email"), Some("sms")];
            let rows: Vec<_> = h.iter().enumerate().map(|(i, (g, at, p, c, me))| row(i as i64, *at, *g, if *g { purposes[p % 2] } else { purposes[*p] }, channels[*c], if *me { Person } else { Other })).collect();
            let q = ask("newsletter", Some("email"));
            let a = decide(&rows, &q);
            let covers = |r: &ConsentRecord| !r.granted && r.purpose != "marketing" && r.channel.as_deref() != Some("sms");
            let last_no = rows.iter().filter(|r| covers(r)).map(|r| r.seq).max();
            let good = |r: &&ConsentRecord| r.granted && r.purpose == "newsletter" && r.channel.as_deref() == Some("email");
            if a.allowed {
                let r = a.record.clone().unwrap();
                prop_assert!(good(&&r));
                for no in rows.iter().filter(|r| covers(r)) {
                    prop_assert!(r.seq > no.seq && r.evidence.at > no.evidence.at && r.evidence.given_by == Person);
                }
            } else if last_no.is_none() {
                prop_assert!(!rows.iter().any(|r| good(&r)));
            }
            prop_assert_eq!(a.withdrawn, last_no.is_some() && !a.allowed);
        }
    }
}
