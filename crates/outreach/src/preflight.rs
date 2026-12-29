//! May this message go to this person now? One function answers it for everyone: the operation,
//! the sequence runner at the moment of sending, and `inbox.send` for every other message.
//!
//! `check` is pure: the same message and `World` always give the same verdict. `load` gathers the
//! world from the database, in the caller's transaction so nothing can change in between.

use crate::address::{Address, Family, consent_channel, domain_covers, family};
use crate::consent::{self, ConsentAnswer};
use crate::limits::{self, Counts};
use crate::outside::{self, Account};
use crate::rules::{self, Ready, RuleAction};
use crate::sequence::store::InFlight;
use crate::settings::{self, NeedsConsent, Purpose, Settings};
use crate::{About, Sender, calendar, suppression};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Kernel, Ms, Result, Writing};
use chrono_tz::Tz;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PreflightInput {
    /// `email`, `whatsapp`, `sms`... or the connected service, such as `gmail`.
    pub channel: String,
    pub to: String,
    /// Inbox only. The visible copies on one reviewed IMAP letter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<String>,
    /// The account it goes out from, by `connection_id` or `whose`. Required when it is about someone.
    #[serde(default)]
    pub from: Option<Sender>,
    #[serde(default)]
    pub subject: Option<String>,
    pub text: String,
    /// What it is for, such as `reply`, `follow_up`, `outreach` or `newsletter`.
    #[serde(default)]
    pub purpose: Option<String>,
    /// The customer on whose behalf it is sent.
    #[serde(default)]
    pub about: Option<About>,
    /// For purposes within an existing relationship: the invoice, order or booking behind it, or
    /// `{type: "message", id}` for something they wrote.
    #[serde(default)]
    pub basis: Option<About>,
    #[serde(default)]
    pub reply_to_thread: Option<String>,
    /// The inbox's dispatch key. A prepared employer email must match the actual send.
    #[serde(default)]
    pub send_key: Option<String>,
    /// Facts the message relies on. Prices and percentages not found here are pointed out.
    #[serde(default)]
    pub evidence: Vec<String>,
    /// The recipient's timezone, such as `Europe/London`. The workspace's, if left out.
    #[serde(default)]
    pub timezone: Option<String>,
}

/// What would have to change before it could go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "MessageBlockKind")]
pub enum BlockKind {
    /// This person may not be written to.
    Person,
    /// The words need changing.
    Text,
    /// It may go later.
    Wait,
    /// Someone has to look at the sending settings.
    Setup,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MessageBlock")]
pub struct Block {
    pub code: String,
    pub message: String,
    pub kind: BlockKind,
    /// When it may be tried again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Ms>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MessageWarning")]
pub struct Warning {
    pub code: String,
    pub message: String,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MessageChecks")]
pub struct Verdict {
    pub ok: bool,
    pub blocks: Vec<Block>,
    pub warnings: Vec<Warning>,
}

impl Verdict {
    /// Another reason why it may not go.
    pub fn stop(&mut self, code: &str, kind: BlockKind, message: String) {
        self.ok = false;
        self.blocks.push(Block { code: code.into(), message, kind, until: None });
    }
}

/// Whether they are in conversation with us, judged from messages that actually arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Talking {
    No,
    /// They wrote and we have not answered, or they wrote within a day.
    Answering,
    /// They wrote within the last half hour.
    JustNow,
}

pub struct World {
    pub now: Ms,
    /// The recipient's timezone, for quiet hours.
    pub tz: Tz,
    /// The workspace's, for daily limits.
    pub home_tz: Tz,
    pub settings: Settings,
    pub purpose: Purpose,
    /// The purpose was not stated.
    pub purpose_missing: bool,
    /// `Err` when the list could not be read, which stops everything.
    pub suppressed: std::result::Result<Option<String>, ()>,
    pub consent: ConsentAnswer,
    /// Domains this customer wants left alone. `None`: nobody has said.
    pub exclusions: Option<Vec<String>>,
    pub own: Vec<String>,
    pub talking: Talking,
    /// When they last wrote to us.
    pub heard: Option<Ms>,
    pub sent: Counts,
    pub breaker: Option<String>,
    pub rules: Vec<Ready>,
    /// A person approved exactly these words for exactly this recipient.
    pub approved: bool,
    /// A message being sent now has these words but was approved for someone else.
    pub other_recipient: bool,
    /// What is wrong with the account it goes out from: a code and words.
    pub sender_problem: Option<(&'static str, String)>,
    /// A relationship purpose was claimed without anything to show for it.
    pub no_basis: bool,
    /// Too little time since our last message to them: when it is fine again.
    pub too_soon: Option<Ms>,
    /// What this message depends on no longer holds: why.
    pub condition: Option<String>,
}

/// Whether a built-in finding stops a message. The others only warn.
pub fn stops(code: &str) -> bool {
    !matches!(code, "maybe_card" | "unproven_number" | "odd_link")
}

fn say(code: &str, shown: &str) -> String {
    match code {
        "card_number" | "bank_details" | "national_id" | "one_time_code" | "secret" => {
            format!("The message contains {shown}. Take it out before sending.")
        }
        "placeholder" => format!("\"{shown}\" has not been filled in."),
        "promise" => format!(
            "\"{shown}\" promises something you have not approved. Reword it, or approve the wording."
        ),
        "link_not_allowed" => format!("The link {shown} is not on your list of allowed links."),
        "odd_link" => format!("{shown} is an unusual link. Check that it goes where you expect."),
        "maybe_card" => format!("The message may contain {shown}. Check that it is only a reference."),
        "unproven_number" => format!("Nothing on record backs up \"{shown}\"."),
        _ => format!("\"{shown}\" is not allowed by one of your rules."),
    }
}

pub fn check(m: &PreflightInput, who: &Result<Address>, w: &World) -> Verdict {
    let mut blocks: Vec<Block> = vec![];
    let mut warnings: Vec<Warning> = vec![];
    let mut stop = |code: &str, kind: BlockKind, message: String, until: Option<Ms>| {
        if !blocks.iter().any(|b: &Block| b.code == code && b.message == message) {
            blocks.push(Block { code: code.into(), message, kind, until });
        }
    };
    let mut warn = |code: &str, message: String| {
        if !warnings.iter().any(|x: &Warning| x.message == message) {
            warnings.push(Warning { code: code.into(), message });
        }
    };
    use BlockKind::{Person, Setup, Text, Wait};

    // Who. A list we cannot read is treated as if everyone were on it.
    match &w.suppressed {
        Err(()) => stop(
            "suppression_unreadable",
            Setup,
            "The do-not-contact list could not be read, so nothing can be sent until it can.".into(),
            None,
        ),
        Ok(Some(why)) => {
            stop("suppressed", Person, format!("They are on your do-not-contact list. Reason: {why}"), None)
        }
        Ok(None) => {}
    }
    if w.other_recipient {
        stop("recipient_changed", Person, "This message was approved for a different address.".into(), None);
    }
    if let Some((code, message)) = &w.sender_problem {
        stop(code, Setup, message.clone(), None);
    }
    if let Some(why) = &w.condition {
        stop("condition_changed", Wait, why.clone(), None);
    }
    // They just wrote to us and this answers them. Agreement to marketing is never read into that.
    let answering = w.talking != Talking::No && w.purpose.consent != NeedsConsent::Always;
    let email = family(&m.channel) == Family::Email;
    match who {
        Err(e) => stop("invalid_address", Person, e.message.clone(), None),
        Ok(a) => {
            if w.own.contains(&a.key()) {
                stop("own_address", Person, "This is one of your own addresses.".into(), None);
            }
            let needs = match w.purpose.consent {
                // Calling it a delivery does not make it one.
                NeedsConsent::Never if w.no_basis => !email,
                NeedsConsent::Always => true,
                NeedsConsent::ExceptEmail => !email,
                NeedsConsent::Never => false,
            };
            // Writing to us after having said stop is a new conversation, and we may answer it.
            let wrote_since = answering && w.heard > w.consent.record.as_ref().and_then(|r| r.evidence.at);
            if w.consent.withdrawn && !wrote_since {
                stop("no_consent", Person, format!("They asked you to stop. {}", w.consent.why), None);
            } else if needs && !answering && !w.consent.allowed {
                stop(
                    "no_consent",
                    Person,
                    format!("{}: this needs their agreement first. {}", w.purpose.title, w.consent.why),
                    None,
                );
            }
            if let Some(host) = a.domain() {
                if w.exclusions.as_ref().is_some_and(|l| l.iter().any(|d| domain_covers(d, host, true))) {
                    stop(
                        "excluded_domain",
                        Person,
                        format!("{host} is on the list of places this customer wants left alone."),
                        None,
                    );
                }
                if a.is_personal() && w.purpose.unasked && !answering {
                    warn(
                        "personal_mailbox",
                        format!("{} is a personal mailbox, not a work address.", a.text()),
                    );
                }
            }
            if w.purpose.needs_exclusions && w.exclusions.is_none() {
                stop(
                    "exclusions_unknown",
                    Setup,
                    "Nobody has recorded which places this customer wants left alone.".into(),
                    None,
                );
            }
        }
    }

    // When. Answering someone is never held back by limits meant for starting conversations.
    if !answering {
        if let Some(why) = &w.breaker {
            stop("breaker_open", Setup, format!("Sending is paused: {why}"), None);
        }
        let tomorrow = calendar::next_midnight(w.now, w.home_tz);
        let s = &w.settings;
        let mut over = |code: &str, limit: Option<u32>, sent: u32, what: &str| {
            if limit.is_some_and(|l| sent >= l) {
                stop(
                    code,
                    Wait,
                    format!("The limit of {} a day {what} is reached.", limit.unwrap_or(0)),
                    Some(tomorrow),
                );
            }
        };
        over("limit_day", s.daily, w.sent.day, "in all");
        over("limit_domain", s.domain_daily, w.sent.domain, "to one company");
        over("limit_recipient", s.recipient_daily, w.sent.recipient, "to one person");
        if let Some(until) = w.too_soon {
            stop("too_soon", Wait, "They had a message from you very recently.".into(), Some(until));
        }
    }
    if w.no_basis {
        warn(
            "no_basis",
            format!(
                "{}: nothing shows that they have this business with you, so it is treated as a first message.",
                w.purpose.title
            ),
        );
    }
    if (w.purpose.our_timing || w.no_basis)
        && !email
        && w.talking != Talking::JustNow
        && !(answering && w.purpose.name == "reply")
        && let Some(until) = calendar::quiet_until(w.now, w.tz, &w.settings)
    {
        stop(
            "quiet_hours",
            Wait,
            format!("It is between {} and {} for them.", w.settings.quiet_from, w.settings.quiet_to),
            Some(until),
        );
    }
    if w.purpose_missing && !answering {
        warn(
            "no_purpose",
            "The message does not say what it is for, so it is treated as one they did not ask for.".into(),
        );
    }

    // What.
    if m.text.trim().is_empty() {
        stop("empty", Text, "There is no message.".into(), None);
    }
    let text = rules::plain(&format!("{}\n{}", m.subject.as_deref().unwrap_or(""), m.text));
    let found = rules::run(
        &text,
        &w.purpose.name,
        &m.channel,
        w.settings.link_domains.as_deref(),
        &m.evidence,
        &w.rules,
    );
    for f in &found.findings {
        // Someone read these exact words and approved them, promise included.
        let settled = w.approved && matches!(f.code.as_str(), "promise" | "bank_details");
        if stops(&f.code) && !settled {
            stop(&f.code, Text, say(&f.code, &f.shown), None);
        } else {
            let message = if f.code == "promise" {
                format!("\"{}\" is a promise. You approved this wording.", f.shown)
            } else {
                say(&f.code, &f.shown)
            };
            warn(&f.code, message);
        }
    }
    for (action, f, message) in &found.custom {
        let message = message.clone().unwrap_or_else(|| say(&f.code, &f.shown));
        if *action == RuleAction::Block { stop(&f.code, Text, message, None) } else { warn(&f.code, message) }
    }
    let chars = m.text.chars().count();
    let long = match family(&m.channel) {
        Family::Email => m.text.split_whitespace().count() > 300,
        _ if consent_channel(&m.channel) == "sms" => chars > 320,
        _ => chars > 700,
    };
    if long {
        warn("long", "This is long. Shorter messages are answered more often.".into());
    }
    Verdict { ok: blocks.is_empty(), blocks, warnings }
}

/// What `load` is asked about.
pub struct Asked<'a> {
    pub message: &'a PreflightInput,
    pub who: &'a Result<Address>,
    /// The accounts connected right now.
    pub accounts: &'a [Account],
    /// The approved step this is, when it is one.
    pub step: Option<&'a InFlight>,
    /// The record named as its basis was found.
    pub basis_found: bool,
    /// Reservation keys already taken in this envelope's transaction.
    pub reserved: &'a [String],
}

/// `suppression::barred` for a message on this channel.
pub(crate) fn barred_on(c: &Connection, ws: &str, channel: &str, a: &Address) -> Result<Option<String>> {
    let reason = suppression::barred(c, ws, a)?;
    // Linked numbers used to be stored as channel handles. A stop
    // recorded before phone matching was added still applies.
    if reason.is_none() && channel == "whatsapp_device" && matches!(a, Address::Phone(_)) {
        let legacy = Address::Handle { channel: channel.into(), id: a.text() };
        return suppression::barred(c, ws, &legacy);
    }
    Ok(reason)
}

/// Read what `check` needs. Any error means the message must not go.
pub fn load(c: &Connection, ws: &str, now: Ms, q: &Asked) -> Result<World> {
    let Asked { message: m, who, accounts, step, basis_found, .. } = *q;
    let settings = settings::load(c, ws)?;
    let tz = calendar::zone(c, ws, m.timezone.as_deref())?;
    let home_tz = calendar::zone(c, ws, None)?;
    let heard = who.as_ref().ok().map(|a| limits::last_heard(c, ws, &a.key())).transpose()?.flatten();
    let name = m.purpose.as_deref().map(consent::purpose_name).transpose()?;
    let purpose = settings::purpose(c, ws, name.as_deref().unwrap_or("direct"))?;
    let code = settings::code(c, ws)?;
    let mut own: Vec<String> = accounts.iter().flat_map(|a| a.keys.clone()).collect();
    own.extend(
        settings
            .own_addresses
            .iter()
            .filter_map(|a| Address::parse_in(a, None, code.as_deref()).ok())
            .map(|a| a.key()),
    );
    let (suppressed, consent, talking, sent) = match who {
        Ok(a) => {
            let channel = consent_channel(&m.channel);
            let exact = a.exact();
            let consent_question = consent::Question {
                purpose: &purpose.name,
                channel: Some(&channel),
                exact_key: Some(&exact),
                about: None,
                version: None,
                now,
            };
            let suppressed = barred_on(c, ws, &m.channel, a).map_err(|e| {
                tracing::error!(error = ?e, "the do-not-contact list could not be read");
            });
            (
                suppressed,
                consent::check(c, ws, Some(a), &consent_question)?,
                limits::talking(c, ws, a, now)?,
                limits::counts(c, ws, a, now, home_tz, q)?,
            )
        }
        // Still prove the list can be read, so a broken list is never hidden behind a bad address.
        Err(_) => {
            let probe = Address::Phone("+0".into());
            let none = ConsentAnswer { allowed: false, why: String::new(), withdrawn: false, record: None };
            (
                suppression::barred(c, ws, &probe).map(|_| None).map_err(|_| ()),
                none,
                Talking::No,
                Counts::default(),
            )
        }
    };
    // An earlier message from them is basis enough, and our own records show it.
    let no_basis = !purpose.unasked && !basis_found && step.is_none() && heard.is_none();
    let too_soon = match (who, step) {
        (Ok(a), Some(st)) if !st.timed => limits::too_soon(c, ws, a, now, tz, &settings, &st.send_key)?,
        _ => None,
    };
    Ok(World {
        now,
        tz,
        home_tz,
        heard,
        purpose_missing: name.is_none(),
        purpose,
        suppressed,
        consent,
        exclusions: m.about.as_ref().map(|a| settings::exclusions(c, ws, a)).transpose()?.flatten(),
        own,
        talking,
        sent,
        breaker: limits::breaker_reason(c, ws)?,
        rules: rules::ready(c, ws)?,
        approved: step.is_some(),
        other_recipient: false,
        sender_problem: sender_problem(m, accounts, step),
        no_basis,
        too_soon,
        condition: match step {
            Some(st) if !st.only_while.is_empty() => crate::condition::broken(c, ws, &st.only_while)?,
            _ => None,
        },
        settings,
    })
}

/// Why another part of Chausar wants this person left alone for now, whoever is writing.
pub fn leave_alone(
    k: &Kernel,
    c: &Connection,
    ws: &str,
    to: &Address,
    about: Option<&About>,
) -> Result<Option<String>> {
    k.leave_alone(c, ws, &Writing { to, about: about.map(|a| (a.kind.as_str(), a.id.as_str())) })
}

/// Read the address the way this message would use it.
pub fn recipient(c: &Connection, ws: &str, m: &PreflightInput) -> Result<Address> {
    let code = settings::code(c, ws)?;
    Address::parse_in(&m.to, Some(&m.channel), code.as_deref())
}

/// The account has to be named when writing for someone, still connected, and the approved one.
fn sender_problem(
    m: &PreflightInput,
    accounts: &[Account],
    step: Option<&InFlight>,
) -> Option<(&'static str, String)> {
    if let Some(s) = step
        && m.from.as_ref().and_then(|f| f.connection_id.as_ref()) != Some(&s.connection_id)
    {
        return Some((
            "sender_changed",
            "This message was approved to go out from a different account.".into(),
        ));
    }
    if m.from.is_none() && m.about.is_none() {
        return None;
    }
    let from = m
        .from
        .as_ref()
        .and_then(|f| f.connection_id.as_ref())
        .map(|id| crate::From { connection_id: id.clone() });
    outside::choose(accounts, &m.channel, from.as_ref(), true).err().map(|e| {
        let words = [Some(e.message), e.recovery].into_iter().flatten().collect::<Vec<_>>().join(" ");
        (if m.from.is_none() { "sender_missing" } else { "sender_gone" }, words)
    })
}
