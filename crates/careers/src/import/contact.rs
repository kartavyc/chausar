//! Who may not be contacted, and who agreed to what. This goes first and is checked before any
//! other record is brought in. It runs again on every import: somebody who says stop between two
//! imports is stopped, whatever else has already been carried over.

use super::old::{Old, Row};
use crate::db::need;
use crate::{stages::RETENTION, text};
use chausar_kernel::{Code, Ctx, DAY, Error, Ms, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What happens to everything about one person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// Comes over. `content` is what they told us, which needs their agreement on record.
    Bring { content: bool },
    /// Only the block comes over.
    Stopped(String),
    /// Nothing comes over until somebody has asked them.
    AskFirst(String),
    /// Nothing comes over.
    Leave(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Options {
    /// References of the founders' own test accounts. They are marked as tests and never counted.
    pub test_refs: Vec<String>,
    /// The notice people saw when they signed up allows moving their details to a new system. If it
    /// does not, people still waiting are left behind and have to be invited again.
    pub notice_allows_transfer: bool,
    /// Emails the old service has down as approved, by their number there, that were found in a Sent
    /// folder. It can stop between sending one and writing that down.
    #[serde(default)]
    pub found_sent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// Import key, so the same record is never written twice.
    pub key: String,
    pub address: String,
    pub purpose: String,
    pub granted: bool,
    pub source: String,
    pub text: String,
    pub version: Option<String>,
    pub at: Ms,
}

pub struct Contact {
    /// Phone, email or domain to block, with the reason and when it dates from.
    pub blocks: BTreeMap<String, String>,
    /// Refusals first, then agreements, each oldest first.
    pub said: Vec<Said>,
    pub people: BTreeMap<String, Standing>,
    pub phones: HashMap<String, String>,
    /// Phones of people who asked to stop.
    pub stopped: BTreeSet<String>,
    /// Phones that answered to a sign-up, and whether that sign-up may come over.
    pub waiting: BTreeMap<String, Standing>,
}

const ASK: [&str; 8] = ["under_18", "under18", "minor", "distress", "data", "erase", "delete", "deletion"];

fn clean(value: &str) -> String {
    text::email(value).or_else(|| text::phone(value)).unwrap_or_else(|| value.trim().to_lowercase())
}

impl Contact {
    /// Somebody erased in this Chausar stays erased, though the old service still has them. They are
    /// left out with the reason, and everybody else comes over.
    pub fn leave(&mut self, erased: impl Fn(&str) -> Result<bool>) -> Result<()> {
        let why = || Standing::Leave("they were erased here, and stay erased".into());
        for (who, phone) in &self.phones {
            if let Some(s @ (Standing::Bring { .. } | Standing::AskFirst(_))) = self.people.get_mut(who)
                && erased(phone)?
            {
                *s = why();
            }
        }
        for (phone, s) in &mut self.waiting {
            if matches!(s, Standing::Bring { .. } | Standing::AskFirst(_)) && erased(phone)? {
                *s = why();
            }
        }
        Ok(())
    }
    pub fn read(old: &Old, opt: &Options, now: Ms) -> Result<Contact> {
        let mut c = Contact {
            blocks: BTreeMap::new(),
            said: vec![],
            people: BTreeMap::new(),
            phones: HashMap::new(),
            stopped: BTreeSet::new(),
            waiting: BTreeMap::new(),
        };
        let mut no: Vec<Said> = vec![];
        for r in old.rows("resources.do_not_contact")? {
            let v = clean(&r.say("value"));
            if v.starts_with('+') {
                c.stopped.insert(v.clone());
            }
            c.blocks.insert(v, r.text("reason").unwrap_or_else(|| "On the old service's list".into()));
        }
        // An employer who asked to be left alone should be on that list already. If one is not, the
        // list was behind, and the request still stands.
        for r in old.rows("outbox.replies")? {
            if matches!(r.say("kind").as_str(), "stop" | "complaint")
                && let Some(e) = r.email("from_addr")
            {
                c.blocks.entry(e).or_insert_with(|| "They asked not to be written to".into());
            }
        }
        let mut stop = |phone: Option<String>, given: Option<Ms>, words: &str, from: &str| {
            let Some(p) = phone else { return };
            c.blocks.entry(p.clone()).or_insert_with(|| "They asked the old service to stop".into());
            let at = given.unwrap_or(now);
            no.push(Said {
                // A row that gains a date later is a new statement; one without never repeats itself.
                key: format!("{from}#stop:{}", given.map_or_else(|| "undated".into(), |t| t.to_string())),
                address: p.clone(),
                purpose: "*".into(),
                granted: false,
                source: format!("switchkar:{from}"),
                text: words.into(),
                version: None,
                at,
            });
            c.stopped.insert(p);
        };
        for r in old.rows("wa.contacts")? {
            if r.say("state") == "opted_out" || r.at("opted_out_at").is_some() {
                stop(
                    r.phone("phone"),
                    r.at("opted_out_at"),
                    "They opted out on WhatsApp.",
                    &format!("contacts/{}", r.key),
                );
            }
        }
        let members = old.rows("case.members")?;
        for r in &members {
            if r.at("opted_out_at").is_some() {
                stop(
                    r.phone("phone"),
                    r.at("opted_out_at"),
                    "They opted out of the service.",
                    &format!("members/{}", r.key),
                );
            }
        }
        let signups = old.rows("signups.signups")?;
        for r in signups.iter().filter(|r| matches!(r.say("status").as_str(), "opted_out" | "erased")) {
            stop(
                r.phone("phone_e164"),
                r.at("updated_at"),
                "Their sign-up was withdrawn.",
                &format!("signups/{}", r.key),
            );
        }
        let consents = old.rows("signups.consents")?;
        for r in consents.iter().filter(|r| !r.yes("granted")) {
            stop(r.phone("phone_e164"), r.at("at"), &r.say("text"), &format!("consents/{}", r.key));
        }
        let erased: BTreeSet<String> = old.rows("case.tombstones")?.into_iter().map(|r| r.key).collect();
        let mut ask: HashMap<String, String> = HashMap::new();
        for r in old.rows("case.flags")? {
            let kind = r.say("kind").to_lowercase();
            if ASK.iter().any(|a| kind.contains(a))
                && let Some(who) = r.text("ref")
            {
                ask.insert(who, kind.replace('_', " "));
            }
        }
        let young: BTreeSet<String> = signups
            .iter()
            .filter(|r| !r.yes("age_confirmed"))
            .filter_map(|r| r.phone("phone_e164"))
            .collect();

        let mut yes: Vec<Said> = vec![];
        for r in &members {
            let phone = r.phone("phone");
            let standing = standing(r, phone.as_deref(), &c.stopped, &erased, &ask, &young, now);
            if let Some(p) = &phone {
                c.phones.insert(r.key.clone(), p.clone());
                // Agreement is only ever what is written down. A stage, or a gap, proves nothing.
                if let (Standing::Bring { .. }, Some(at)) = (&standing, r.at("opted_in_at")) {
                    let version = r.text("consent_version");
                    let words = consents
                        .iter()
                        .filter(|x| x.text("version") == version && x.phone("phone_e164") == phone)
                        .find_map(|x| x.text("text"))
                        .unwrap_or_else(|| "They answered the old service's invitation on WhatsApp. Its wording is kept under the version named here.".into());
                    yes.push(Said {
                        key: format!("members/{}#yes", r.key),
                        address: p.clone(),
                        purpose: "service".into(),
                        granted: true,
                        source: format!("switchkar:members/{}", r.key),
                        text: words,
                        version,
                        at,
                    });
                }
            }
            c.people.insert(r.key.clone(), standing);
        }
        for r in &signups {
            if let Some(p) = r.phone("phone_e164") {
                let s = c.signup(r, &p, &young, opt);
                c.waiting.insert(p, s);
            }
        }
        for r in consents.iter().filter(|r| r.yes("granted")) {
            let Some(p) = r.phone("phone_e164") else { continue };
            if !matches!(c.waiting.get(&p), Some(Standing::Bring { .. })) || c.stopped.contains(&p) {
                continue;
            }
            yes.push(Said {
                key: format!("consents/{}", r.key),
                address: p,
                purpose: r.say("purpose"),
                granted: true,
                source: format!("switchkar:{}", r.text("source").unwrap_or_else(|| "consents".into())),
                text: r.say("text"),
                version: r.text("version"),
                at: r.at("at").unwrap_or(now),
            });
        }
        no.sort_by_key(|s| s.at);
        yes.sort_by_key(|s| s.at);
        c.said = no.into_iter().chain(yes).collect();
        Ok(c)
    }
    fn signup(&self, r: &Row, phone: &str, young: &BTreeSet<String>, opt: &Options) -> Standing {
        if self.stopped.contains(phone) {
            return Standing::Stopped("they asked to stop".into());
        }
        if young.contains(phone) {
            return Standing::AskFirst("they did not confirm they are 18".into());
        }
        if r.say("role") == "employer" {
            return Standing::Leave("an employer, not somebody looking for work".into());
        }
        match self.phones.iter().find(|(_, p)| *p == phone).map(|(who, _)| &self.people[who]) {
            Some(s) => s.clone(),
            None if opt.notice_allows_transfer => Standing::Bring { content: true },
            None => Standing::Leave(
                "the notice they saw does not cover moving to a new system, so invite them again".into(),
            ),
        }
    }
    /// What happens to rows about this person.
    pub fn of(&self, who: &str) -> Standing {
        self.people.get(who).cloned().unwrap_or_else(|| Standing::Leave("nobody by that reference".into()))
    }
}

fn standing(
    r: &Row,
    phone: Option<&str>,
    stopped: &BTreeSet<String>,
    erased: &BTreeSet<String>,
    ask: &HashMap<String, String>,
    young: &BTreeSet<String>,
    now: Ms,
) -> Standing {
    if erased.contains(&r.key) {
        return Standing::Leave("their record was erased".into());
    }
    let Some(phone) = phone else { return Standing::AskFirst("their phone number cannot be read".into()) };
    if stopped.contains(phone) {
        return Standing::Stopped("they asked to stop".into());
    }
    if let Some(k) = ask.get(&r.key) {
        return Standing::AskFirst(format!("the old service has a note about them: {k}"));
    }
    if young.contains(phone) {
        return Standing::AskFirst("they did not confirm they are 18".into());
    }
    let closed = r.say("stage") == "closed";
    let ended = r.at("stage_at").or(r.at("updated_at"));
    // Without a date there is no telling whether it is too old to keep.
    if closed && ended.is_none_or(|t| now - t > RETENTION) {
        return Standing::Leave(format!("closed more than {} days ago", RETENTION / DAY));
    }
    Standing::Bring { content: r.at("opted_in_at").is_some() && !closed }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Safety {
    /// Phones, emails and domains on the do-not-contact list.
    pub blocks: u32,
    /// Written to Chausar's list and read back from it.
    pub blocks_checked: u32,
    pub refusals: u32,
    pub agreements: u32,
}

/// Write the blocks and the consent record through the module that owns them, then read the blocks
/// back. Any entry that cannot be read stops the import: an incomplete list is worse than none.
pub async fn carry(
    c: &Ctx,
    contact: &Contact,
    erased: impl Fn(&str) -> Result<bool>,
    seen: impl Fn(&str) -> Result<bool>,
    mark: impl Fn(&Said) -> Result<()>,
) -> Result<Safety> {
    let mut s = Safety { blocks: contact.blocks.len() as u32, ..Safety::default() };
    for (value, reason) in &contact.blocks {
        // Somebody erased here may be blocked by a fingerprint alone. Adding them again would
        // write the number back.
        if erased(value)? {
            let v = need(c, "suppression.check", "The do-not-contact list", json!({ "addresses": [value] }))
                .await?;
            if v[0]["suppressed"] == true {
                s.blocks_checked += 1;
                continue;
            }
        }
        let added = need(
            c,
            "suppression.add",
            "The do-not-contact list",
            json!({"value": value, "reason": reason, "source": "switchkar"}),
        )
        .await
        .map_err(|e| {
            Error::new(
                Code::InvalidInput,
                format!("The old do-not-contact list has an entry that cannot be read: {value}"),
            )
            .recovery("Correct it in the copy, or add it here by hand first. Nothing was brought in.")
            .detail(e.message)
        })?;
        s.blocks_checked +=
            u32::from(added["entry"]["removed_at"].is_null() && added["entry"]["value"].is_string());
    }
    let addresses: Vec<&String> = contact
        .blocks
        .keys()
        .filter(|v| v.starts_with('+') || (v.contains('@') && !v.starts_with('@')))
        .collect();
    for part in addresses.chunks(200) {
        let v = need(c, "suppression.check", "The do-not-contact list", json!({ "addresses": part })).await?;
        let list = v.as_array().or_else(|| v["answers"].as_array()).cloned().unwrap_or_default();
        let held = list.iter().filter(|a| a["suppressed"] == true).count();
        if held != part.len() {
            return Err(Error::new(
                Code::Conflict,
                "Some numbers or addresses did not reach the do-not-contact list.",
            )
            .recovery("Nothing else was brought in. Run the import again."));
        }
    }
    if s.blocks_checked != s.blocks {
        return Err(Error::new(
            Code::Conflict,
            "The do-not-contact list does not hold every entry from the old one.",
        )
        .recovery("Somebody may have taken an entry off. Put it back, then run the import again."));
    }
    for x in &contact.said {
        if x.granted {
            s.agreements += 1;
        } else {
            s.refusals += 1;
        }
        // Somebody erased here agrees to nothing, and a refusal would write their number back.
        if seen(&x.key)? || erased(&x.address)? || recorded(c, x).await? {
            mark(x)?;
            continue;
        }
        need(c, "consent.record", "Recording consent", json!({
            "address": x.address, "purpose": x.purpose, "channel": x.granted.then_some("whatsapp"), "granted": x.granted,
            "evidence": {"source": x.source, "text": x.text, "version": x.version, "at": x.at, "given_by": "person"}
        }))
        .await?;
        mark(x)?;
    }
    Ok(s)
}
/// Whether an import that stopped halfway already wrote this one.
async fn recorded(c: &Ctx, x: &Said) -> Result<bool> {
    let v =
        need(c, "consent.history", "Recording consent", json!({"address": x.address, "limit": 500})).await?;
    let list = v.as_array().or_else(|| v["records"].as_array()).cloned().unwrap_or_default();
    Ok(list.iter().any(|r: &Value| {
        r["evidence"]["source"] == x.source.as_str()
            && r["evidence"]["at"] == x.at
            && r["granted"] == x.granted
    }))
}
