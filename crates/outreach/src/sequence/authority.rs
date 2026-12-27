//! On whose say a message goes. A person approved these exact words, so it is sent as that person.
//! The owner's permission rules are asked again at the last moment. One that forbids it holds the
//! message, however and by whomever it was approved. One that says "ask first" has its answer
//! already: the approval is for this recipient, this account and every character of the text.

use super::store::{Seq, Step};
use crate::preflight::{Block, BlockKind, Verdict};
use chausar_kernel::policy::{self, Question, Rule};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Effect, Error, Facts, Result, Role, Tx};
use serde_json::{Value, json};

pub const SEND: &str = "inbox.send";

/// One message, as the inbox is asked to send it.
pub fn message(s: &Seq, st: &Step) -> Value {
    let mut m = json!({ "text": st.text, "purpose": s.purpose, "key": st.send_key(), "from": { "connection_id": s.connection_id } });
    if let Some(x) = &st.subject {
        m["subject"] = json!(x);
    } else if super::store::versioned(s)
        && crate::address::family(&s.channel) == crate::address::Family::Email
    {
        // An employer follow-up without a subject should not inherit different words from the inbox.
        m["subject"] = json!("");
    }
    if let Some(a) = &s.about {
        m["about"] = json!(a);
    }
    if let Some(t) = &st.template {
        m["template"] = json!(t);
    }
    // The files, and what each has to be when it is read: the inbox reads every file once, checks it
    // against this and sends those bytes.
    if !st.files.is_empty() {
        m["files"] = json!(st.files.iter().map(|f| &f.id).collect::<Vec<_>>());
        m["expect"] = json!(
            st.files
                .iter()
                .map(|f| json!({ "id": f.id, "name": f.name, "sha256": f.sha256, "path": f.path }))
                .collect::<Vec<_>>()
        );
    }
    match &s.thread_id {
        Some(t) => m["thread_id"] = json!(t),
        None => {
            m["to"] = json!(s.address);
            m["channel"] = json!(s.channel);
        }
    }
    m
}

/// What the rules compare, worked out by the inbox as for any other message.
pub async fn facts(c: &Ctx, message: &Value) -> Result<Facts> {
    if c.k.ops().get(SEND).is_none() {
        return Ok(Facts::default());
    }
    Ok(system(c)?.facts(SEND, message).await?.1)
}
/// For our own fixed questions to other modules. They are part of a check, so a rule about what an
/// agent may read neither stops them nor asks the owner about them, and the answer stays here.
pub(crate) fn system(c: &Ctx) -> Result<Ctx> {
    Ok(c.k.ctx(Actor::system("outreach"), Some(c.workspace()?)).with_cancel(c.cancel.clone()))
}

/// Remember the agents behind this change of the words: `ctx.hands`, which is whoever acts and
/// everyone who asked it, wrote, changed, started or joined the work (an agent asked by another).
pub fn wrote(tx: &Tx, sequence: &str, agents: &[String]) -> Result<()> {
    for a in agents {
        tx.execute(
            "UPDATE outreach_sequences SET authors=json_insert(authors,'$[#]',?2) WHERE id=?1 AND NOT EXISTS(SELECT 1 FROM json_each(authors) WHERE value=?2)",
            params![sequence, a],
        )?;
    }
    Ok(())
}

/// The rule that forbids this message now, in words. Counts towards the limits of a standing
/// permission that covers it, so ask once for each message that goes.
pub fn forbidden(tx: &Tx, s: &Seq, facts: &Facts) -> Result<Option<String>> {
    let mut facts = facts.clone();
    // What was approved, whatever the inbox makes of the conversation.
    match &facts.recipient {
        Some(r) if *r != s.address => facts.recipients.push(s.address.clone()),
        _ => facts.recipient = Some(s.address.clone()),
    }
    let zone: Option<String> = tx
        .query_row("SELECT timezone FROM workspaces WHERE id=?", [&s.workspace_id], |r| r.get(0))
        .optional()?;
    let d = policy::decide(
        tx,
        &Question {
            workspace_id: &s.workspace_id,
            // Rules about one agent or workflow hold for what it wrote.
            agent_id: s.authors.first().map(String::as_str),
            workflow_id: s.created_by.strip_prefix("workflow:"),
            authors: &s.authors,
            tool: SEND,
            usual: Effect::Send,
            effect: facts.effect.map_or(Effect::Send, |e| e.max(Effect::Send)),
            facts: &facts,
            autonomy: Autonomy::default(),
            timezone: zone.as_deref().unwrap_or("Asia/Kolkata"),
        },
    )?;
    Ok((d.rule == Rule::Deny).then_some(d.because))
}
/// The same question, leaving every limit as it was.
fn would_forbid(tx: &Tx, s: &Seq, facts: &Facts) -> Result<Option<String>> {
    tx.execute_batch("SAVEPOINT outreach_rules")?;
    let found = forbidden(tx, s, facts);
    tx.execute_batch("ROLLBACK TO outreach_rules; RELEASE outreach_rules")?;
    found
}

/// Put a rule that forbids this message among its checks, so it shows before anybody presses
/// Approve and not after. Only a rule that says no is shown: one that asks first has its answer in
/// the approval itself. Counts and records nothing.
pub async fn show_forbidden(c: &Ctx, s: &Seq, st: &Step, verdict: &mut Verdict) -> Result<()> {
    let any: bool = c.read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM policies WHERE workspace_id=? AND enabled=1 AND rule='deny')",
            [&s.workspace_id],
            |r| r.get(0),
        )?)
    })?;
    if !any {
        return Ok(());
    }
    // If the inbox cannot say what it would do, the approval will ask it again and say.
    let Ok(facts) = facts(c, &message(s, st)).await else { return Ok(()) };
    if let Some(why) = c.write(|tx| would_forbid(tx, s, &facts))? {
        verdict.blocks.push(Block {
            code: "permission_denies".into(),
            message: format!("{why} Change that permission first, or leave this message out."),
            kind: BlockKind::Setup,
            until: None,
        });
        verdict.ok = false;
    }
    Ok(())
}

/// Refuse early what would be refused when it is due. Leaves every limit as it was.
pub fn allowed(tx: &Tx, s: &Seq, facts: &Facts) -> Result<()> {
    match would_forbid(tx, s, facts)? {
        Some(why) => Err(Error::new(Code::Denied, format!("This message may not be sent: {why}"))
            .recovery("The owner can change that permission. Do not look for another way to send it.")),
        None => Ok(()),
    }
}

/// Whether whoever approved it may still approve. A device can be removed, or allowed less, after.
pub async fn stands(c: &Ctx, by: &Actor) -> Result<bool> {
    match by {
        Actor::Owner => Ok(true),
        Actor::Person { device_id, role } => {
            if !role.allows(Effect::Send) || c.k.ops().get("devices.list").is_none() {
                return Ok(role.allows(Effect::Send));
            }
            let all = system(c)?.call("devices.list", json!({})).await?;
            Ok(all.as_array().into_iter().flatten().any(|d| {
                d["id"] == device_id.as_str()
                    && d["revoked_at"].is_null()
                    && serde_json::from_value::<Role>(d["role"].clone()).is_ok_and(|r| r.allows(Effect::Send))
            }))
        }
        _ => Ok(false),
    }
}
