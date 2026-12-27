//! Beginning a sequence. Refuses, before anyone spends time approving it, what could never be
//! sent, and gives back the one already open instead of making a second.

use super::edit::{MAX_STEPS, StepInput, add_step, check_step, judge, refusal};
use super::store::{self, ApprovalMode, Intent, Recipient, Seq};
use super::{Ended, SequenceState};
use crate::address::{Address, Family, family};
use crate::outside::Account;
use crate::preflight::{Block, BlockKind};
use crate::{About, Basis, Sender, calendar, consent, settings};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Error, NewEvent, Result, Tx, enum_str, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OutreachStart {
    pub recipient: Recipient,
    /// The connected account it goes out from, by `connection_id` or by `whose` (the client whose
    /// mailbox it is). Required when it is about someone; never guessed.
    #[serde(default)]
    pub from: Option<Sender>,
    /// The customer, job or deal it is about. One first message is ever sent per person about the same thing.
    #[serde(default)]
    pub about: Option<About>,
    /// What it is for, such as `outreach` or `follow_up`.
    pub purpose: String,
    /// Required for purposes within an existing relationship, such as a payment reminder: the
    /// invoice, order or booking behind it, or `{type: "message", id}` for something they wrote.
    #[serde(default)]
    pub basis: Option<Basis>,
    /// What replies may mean for you, such as `promise` or `dispute`. A usual list applies otherwise.
    #[serde(default)]
    pub intents: Vec<Intent>,
    pub steps: Vec<StepInput>,
    #[serde(default)]
    pub approval: ApprovalMode,
    /// A reply, a stop and a bounce always end it. Add `auto_reply` for out-of-office notes,
    /// `archived`, or `state:won` for the record it is about reaching a state.
    #[serde(default)]
    pub stop_on: Vec<String>,
    /// The recipient's timezone, such as `Europe/London`. The workspace's, if left out.
    #[serde(default)]
    pub timezone: Option<String>,
    /// Facts the messages rely on. Prices and percentages not found here are pointed out.
    #[serde(default)]
    pub evidence: Vec<String>,
    /// What to do when messages with other words to the same person about the same thing are
    /// still open. `refuse` unless the caller goes on to change the open one itself.
    #[serde(default)]
    pub if_open: IfOpen,
}

/// What happens when another message about the same thing is still open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IfOpen {
    /// Nothing is made, and the call says so.
    #[default]
    Refuse,
    /// The open one comes back with `existing` set, to be changed with `outreach.revise`.
    GiveBack,
}

fn stop_rules(raw: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = vec![];
    for r in raw {
        let r = r.trim().to_lowercase();
        match r.as_str() {
            // Always on.
            "reply" | "stop" | "bounce" | "complaint" | "unsubscribe" => {}
            "auto_reply" | "archived" => out.push(r),
            s if s.strip_prefix("state:").is_some_and(|x| !x.is_empty()) => out.push(r),
            _ => {
                return Err(Error::invalid(format!("\"{r}\" is not something that can stop a sequence."))
                    .recovery(
                        "Use auto_reply, archived, or state: and the name of a state, such as state:won.",
                    ));
            }
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// `true` when the sequence already existed. `basis_exists` is what the record lookup said.
pub fn start(
    tx: &Tx,
    ws: &str,
    i: OutreachStart,
    account: &Account,
    accounts: &[Account],
    basis_exists: bool,
    client: Option<&About>,
) -> Result<(String, bool)> {
    let channel = account.connector.clone();
    let code = settings::code(tx, ws)?;
    let who = Address::parse_in(&i.recipient.address, Some(&channel), code.as_deref())?;
    let purpose = consent::purpose_name(&i.purpose)?;
    if purpose == consent::ANY || purpose == consent::MESSAGES {
        return Err(Error::invalid("Say what it is for, such as outreach or follow_up."));
    }
    if i.steps.is_empty() || i.steps.len() > MAX_STEPS {
        return Err(Error::invalid(format!("A sequence has between one and {MAX_STEPS} messages.")));
    }
    let email = family(&channel) == Family::Email;
    for (n, s) in i.steps.iter().enumerate() {
        check_step(n == 0, s, email)?;
    }
    super::edit::check_times(i.steps.iter().filter_map(|s| s.at))?;
    calendar::zone(tx, ws, i.timezone.as_deref())?;
    let kind = settings::purpose(tx, ws, &purpose)?;
    if let Some(required) = i.basis.as_ref().and_then(|b| b.requires.as_ref())
        && (kind.unasked
            || !email
            || purpose != "service"
            || i.about.as_ref().is_none_or(|about| about.kind != "js_client")
            || required.record.kind != "application"
            || required.record.id.is_empty()
            || required.version.is_empty())
    {
        return Err(Error::invalid("An application can only be required for an email to a candidate file."));
    }
    let basis =
        if kind.unasked { None } else { Some(grounds(tx, ws, &kind, i.basis.as_ref(), &who, basis_exists)?) };
    // Somebody who may never be written to gets no sequence, not even the open one we would return.
    if let Some(why) = crate::suppression::barred(tx, ws, &who)? {
        return Err(refusal(&[Block {
            code: "suppressed".into(),
            message: format!("They are on your do-not-contact list. Reason: {why}"),
            kind: BlockKind::Person,
            until: None,
        }]));
    }
    let first_key = super::first_key(i.about.as_ref(), &kind);
    if let Some(open) = earlier(tx, ws, &first_key, &who, &purpose, kind.unasked)? {
        // The same words again are a repeated call. Other words are another message, and whoever
        // asked for it must hear that it was not made.
        if i.if_open == IfOpen::Refuse
            && (!same_words(&store::steps(tx, &open)?, &i.steps)
                || store::get(tx, &open)?.basis.and_then(|b| b.requires)
                    != basis.as_ref().and_then(|b| b.requires.clone()))
        {
            return Err(Error::conflict(
                "A message to them about this is still open, so this one was not made.",
            )
            .recovery("Change or end the open one, or write about another record.")
            .data(json!({ "sequence_id": open })));
        }
        return Ok((open, true));
    }
    let intents = checked_intents(&i.intents)?;
    let id = new_id("seq");
    let name = i.recipient.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
    tx.execute(
        "INSERT INTO outreach_sequences(id,workspace_id,state,name,address,match_key,domain,channel,connection_id,sender,about_type,about_id,first_key,purpose,unasked,basis,intents,approval,stop_on,timezone,evidence,plan,rev,created_by,created_at,updated_at,client_type,client_id)
         VALUES(?,?,'needs_approval',?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,0,0,?,?,?,?,?)",
        params![
            id, ws, name, who.text(), who.key(), who.domain(), channel, account.id, account.label, i.about.as_ref().map(|a| &a.kind), i.about.as_ref().map(|a| &a.id), first_key, purpose,
            kind.unasked, basis.map(|b| serde_json::to_string(&b)).transpose()?, serde_json::to_string(&intents)?,
            enum_str(&i.approval)?, serde_json::to_string(&stop_rules(&i.stop_on)?)?, i.timezone.as_deref().map(str::trim).filter(|t| !t.is_empty()), serde_json::to_string(&i.evidence)?, tx.actor(), tx.now, tx.now,
            client.map(|a| &a.kind), client.map(|a| &a.id)
        ],
    )?;
    for (n, s) in i.steps.iter().enumerate() {
        add_step(tx, ws, &id, n as u32 + 1, s)?;
    }
    let s = store::get(tx, &id)?;
    // Somebody who may never be written to is refused now, not after the work is approved.
    let verdict = judge(tx, &s, &store::steps(tx, &id)?[0], accounts, tx.now, false)?;
    let never: Vec<Block> = verdict
        .blocks
        .into_iter()
        .filter(|b| b.kind == BlockKind::Person || b.code == "suppression_unreadable")
        .collect();
    if !never.is_empty() {
        return Err(refusal(&never));
    }
    tx.emit(NewEvent::new(ws, "outreach_sequences", "created", &id, json!({})))?;
    super::touch(tx, &s)?;
    Ok((id, false))
}

/// Whether the messages of an open sequence say what is asked for now.
fn same_words(open: &[store::Step], asked: &[StepInput]) -> bool {
    let plain = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let subject = |t: Option<&str>| t.map(plain).filter(|t| !t.is_empty());
    open.len() == asked.len()
        && open.iter().zip(asked).all(|(o, a)| {
            plain(&o.text) == plain(&a.text) && subject(o.subject.as_deref()) == subject(a.subject.as_deref())
        })
}

/// A reminder needs something to remind them of. It has to exist, not just be named.
fn grounds(
    tx: &Tx,
    ws: &str,
    p: &settings::Purpose,
    basis: Option<&Basis>,
    who: &Address,
    exists: bool,
) -> Result<Basis> {
    let Some(b) = basis else {
        return Err(Error::invalid(format!("{}: say what this rests on.", p.title))
            .recovery("Pass basis with the invoice, order or booking, or {type: \"message\", id} for something they wrote. For someone you have no business with yet, use the purpose outreach."));
    };
    let real = if b.record.kind == "message" {
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM outreach_replies WHERE workspace_id=? AND id=? AND match_key=?)",
            params![ws, b.record.id, who.key()],
            |r| r.get(0),
        )?
    } else {
        exists
    };
    if !real {
        return Err(Error::invalid("What this rests on could not be found.").recovery(
            "Check the id. A message has to be one they sent you, and a record has to exist with that type.",
        ));
    }
    Ok(b.clone())
}

/// What came before between us about this. `Some` is a sequence still open, to go on with.
fn earlier(
    tx: &Tx,
    ws: &str,
    first_key: &str,
    who: &Address,
    purpose: &str,
    unasked: bool,
) -> Result<Option<String>> {
    let mut q = tx.prepare_cached("SELECT id FROM outreach_sequences WHERE workspace_id=? AND first_key=? AND match_key=? ORDER BY created_at DESC, id DESC")?;
    let ids: Vec<String> = q
        .query_map(params![ws, first_key, who.key()], |r| r.get(0))?
        .collect::<chausar_kernel::rusqlite::Result<_>>()?;
    let found = ids.iter().map(|id| store::get(tx, id)).collect::<Result<Vec<Seq>>>()?;
    let no =
        |m: &str, r: &str, s: &str| Err(Error::conflict(m).recovery(r).data(json!({ "sequence_id": s })));
    if let Some(s) = found.iter().find(|s| super::is_live(s.state) && s.state != SequenceState::Finished) {
        if s.purpose == purpose {
            return Ok(Some(s.id.clone()));
        }
        return no(
            "They already have a sequence about this, under another purpose.",
            "Go on with that one.",
            &s.id,
        );
    }
    if unasked {
        let first: Option<String> = tx
            .query_row("SELECT sequence_id FROM outreach_firsts WHERE workspace_id=? AND first_key=? AND match_key=?", params![ws, first_key, who.key()], |r| r.get(0))
            .optional()?;
        return match first {
            Some(id) => no(
                "They already had a first message about this.",
                "A person gets one, ever, whatever it is called. Answer them in the conversation if they wrote back.",
                &id,
            ),
            None => Ok(None),
        };
    }
    match found.first().and_then(|s| s.ended_by.map(|e| (e, &s.id))) {
        Some((Ended::Stop, id)) => no(
            "They asked you to stop the last time.",
            "Leave them alone, or speak to them another way they have agreed to.",
            id,
        ),
        Some((Ended::Complaint, id)) => no("They complained the last time.", "Leave them alone.", id),
        Some((Ended::Bounce, id)) => {
            no("The last message to this address came back.", "Find their current address first.", id)
        }
        _ => Ok(None),
    }
}

pub fn checked_intents(raw: &[Intent]) -> Result<Vec<Intent>> {
    let ok = |s: &str| {
        !s.is_empty()
            && s.len() <= 40
            && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    if raw.len() > 20 || raw.iter().any(|i| !ok(&i.id) || i.means.trim().is_empty() || i.means.len() > 300) {
        return Err(Error::invalid(
            "Each thing a reply may mean has a short id, such as promise, and a sentence saying what it means. Use at most 20.",
        ));
    }
    let mut ids: Vec<&str> = raw.iter().map(|i| i.id.as_str()).collect();
    ids.sort_unstable();
    if ids.windows(2).any(|w| w[0] == w[1]) {
        return Err(Error::invalid("Two of those have the same id."));
    }
    Ok(raw.to_vec())
}
