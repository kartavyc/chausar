//! What may be done with a plan.

use super::body::{self, Body, Risk};
use super::{Line, Plan, PlanChangeEvent, PlanChangeMachine, PlanEvent, PlanMachine, PlanState};
use super::{lines, meant, open, row, waiting, week, with};
use crate::diff::Change;
use crate::figures::Sums;
use crate::option::{self, OptionState};
use crate::{profile, said, switch};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{
    Actor, ById, Code, Ctx, Empty, Error, NewEvent, Op, Result, Setup, Tx, json_col, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct PlanSave {
    /// The plan to change. Leave it out to start one, or when there is only one.
    pub id: Option<String>,
    /// Start one from this chosen way to earn.
    pub option_id: Option<String>,
    /// The sections that change, each whole, by name. `figures` may name only the assumptions that
    /// change. Null empties a section.
    pub changes: Map<String, Value>,
    /// Why it changes, in one sentence.
    pub why: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanSaved {
    pub plan: Plan,
    /// What was kept differently from how it was given.
    pub notes: Vec<String>,
    /// It runs, so this waits for the person's yes and nothing has changed yet.
    pub waits: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct PlanAsk {
    /// Leave it out when there is only one, or for the one that runs.
    pub id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanChangesAsk {
    pub id: String,
    /// The version before the current one when left out.
    #[serde(default)]
    pub from: Option<u32>,
    #[serde(default)]
    pub to: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanChanges {
    pub from: u32,
    pub to: u32,
    pub why: String,
    pub changes: Vec<Change>,
    pub before: Option<Sums>,
    pub after: Option<Sums>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanVersion {
    pub version: u32,
    pub why: String,
    /// Who made it, as an actor.
    pub by: String,
    pub at: chausar_kernel::Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanAnswer {
    pub id: String,
    /// The change that was looked at. A newer one is not accepted unseen.
    pub change_id: String,
}

pub(crate) fn news(tx: &Tx, ws: &str, id: &str, conv: Option<&str>, what: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "plans", "plan", id, json!({ "what": what, "conversation_id": conv })))?;
    Ok(())
}
fn version(tx: &Tx, ws: &str, id: &str, n: u32, b: &Body, why: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO plan_versions(plan_id,version,workspace_id,body,why,actor,at) VALUES(?,?,?,?,?,?,?)",
        params![id, n, ws, serde_json::to_string(b)?, why, tx.actor().to_string(), tx.now],
    )?;
    Ok(())
}
/// Draft and ready follow from what is written. A running plan stays running.
fn settle(tx: &Tx, id: &str, state: PlanState, b: &Body) -> Result<()> {
    let whole = b.missing().is_empty();
    match state {
        PlanState::Draft if whole => _ = tx.advance::<PlanMachine>(id, PlanEvent::Complete, None)?,
        PlanState::Ready if !whole => _ = tx.advance::<PlanMachine>(id, PlanEvent::Reopen, None)?,
        _ => {}
    }
    Ok(())
}
/// A new version on top of `was`, unless somebody was quicker.
fn put(tx: &Tx, ws: &str, id: &str, was: u32, b: &Body, why: &str) -> Result<()> {
    let now = row(tx, ws, id)?;
    if now.version != was {
        return Err(Error::conflict("The plan changed while you were working on it. Look at it again."));
    }
    version(tx, ws, id, was + 1, b, why)?;
    tx.execute(
        "UPDATE plans SET version=?, title=?, updated_at=? WHERE id=?",
        params![was + 1, b.title, tx.now, id],
    )?;
    settle(tx, id, now.state, b)
}
fn refused(wrong: &[String]) -> Error {
    Error::invalid(format!("Not saved. {}", wrong.join(" ")))
}

/// What a plan takes over from the way to earn it works out.
fn from_option(b: option::Body) -> Body {
    Body {
        title: b.title,
        problem: b.problem,
        offer: b.offer,
        reach: vec![b.first_customer],
        why_you: b.why_you,
        facts: b.facts,
        depends: b.must_be_true,
        // What speaks against it does not get lost between the choice and the plan.
        risks: b
            .against
            .into_iter()
            .map(|what| Risk { what, sign: String::new(), then: String::new() })
            .collect(),
        figures: Some(b.figures),
        claims: b.claims,
        playbook: b.playbook,
        ..Default::default()
    }
}

async fn start(c: &Ctx, i: PlanSave) -> Result<PlanSaved> {
    let ws = c.workspace()?.to_string();
    let mut conv = said::conversation(c).await;
    let base = match &i.option_id {
        None => Body::default(),
        Some(o) => {
            let (way, there) = c.read(|db| {
                let way = option::row(db, &ws, o)?;
                let there: Option<String> = db
                    .query_row("SELECT id FROM plans WHERE option_id=? AND state<>'ended'", [o], |r| r.get(0))
                    .optional()?;
                Ok((way, there))
            })?;
            if let Some(id) = there {
                return Err(Error::conflict(format!("There is a plan for it already, {id}."))
                    .recovery("Change that one."));
            }
            if way.state != OptionState::Chosen {
                return Err(Error::new(Code::NotAllowedNow, "Nobody has chosen that way to earn yet.")
                    .recovery("Ask the person, then note their choice."));
            }
            // Started with the button, the plan goes on in the conversation where the way was found.
            conv = conv.or(way.conversation_id);
            from_option(way.body)
        }
    };
    let mut b: Body = option::patched(&base, &i.changes)?;
    // Taken over as a reminder: until somebody writes the sign and the answer, the risks are not done.
    let rough = b.risks == base.risks && !base.risks.is_empty();
    let risks = if rough { std::mem::take(&mut b.risks) } else { vec![] };
    let facts = c.read(|db| profile::all(db, &ws))?;
    let mut b = match body::check(c, conv.as_deref(), b, &base, &facts).await? {
        Ok((b, notes)) => (b, notes),
        Err(wrong) => return Err(refused(&wrong)),
    };
    if rough {
        b.1.push(format!(
            "Risks: {} spoke against it when it was chosen. Write each with its first sign and what to do then.",
            risks.iter().map(|r| format!("\"{}\"", r.what)).collect::<Vec<_>>().join(", ")
        ));
    }
    let id = new_id("plan");
    c.write(|tx| {
        tx.execute(
            "INSERT INTO plans(id,workspace_id,state,version,title,option_id,conversation_id,created_at,updated_at) VALUES(?1,?2,'draft',1,?3,?4,?5,?6,?6)",
            params![id, ws, b.0.title, i.option_id, conv, tx.now],
        )?;
        version(tx, &ws, &id, 1, &b.0, i.why.trim())?;
        settle(tx, &id, PlanState::Draft, &b.0)?;
        news(tx, &ws, &id, conv.as_deref(), "started")
    })?;
    Ok(PlanSaved { plan: open(c, &id).await?, notes: b.1, waits: false })
}

async fn save(c: &Ctx, i: PlanSave) -> Result<PlanSaved> {
    let ws = c.workspace()?.to_string();
    let owner = matches!(c.actor, Actor::Owner);
    let conv = said::conversation(c).await;
    if i.option_id.is_some() && i.id.is_none() {
        return start(c, i).await;
    }
    let old = match c.read(|db| meant(db, &ws, i.id.as_deref())) {
        Ok(r) => r,
        Err(e) if i.id.is_none() && e.code == Code::NotFound => return start(c, i).await,
        Err(e) => return Err(e),
    };
    c.read(|db| switch::still(db, &old.id))?;
    if old.state == PlanState::Ended {
        return Err(Error::new(Code::NotAllowedNow, "That plan is over.").recovery("Start a new one."));
    }
    if !owner && i.why.trim().is_empty() {
        return Err(Error::invalid("Say why it changes."));
    }
    let runs = matches!(old.state, PlanState::Active | PlanState::Paused);
    let b: Body = option::patched(&old.body, &i.changes)?;
    let facts = c.read(|db| profile::all(db, &ws))?;
    let (b, notes) = match body::check(c, conv.as_deref(), b, &old.body, &facts).await? {
        Ok(x) => x,
        Err(wrong) => return Err(refused(&wrong)),
    };
    if b == old.body {
        return Err(Error::invalid("Nothing in it would change."));
    }
    if runs && !b.missing().is_empty() {
        return Err(Error::invalid("The plan is running, so none of its parts can be left empty."));
    }
    let waits = runs && !owner;
    c.write(|tx| {
        if waits {
            // What was checked, section by section, so that it can go on top of what the person
            // changes until they answer.
            let (was, new) = (serde_json::to_value(&old.body)?, serde_json::to_value(&b)?);
            let keys = new.as_object().into_iter().flatten().filter(|(k, v)| was.get(*k) != Some(v));
            let mut parts: Map<String, Value> = keys.map(|(k, v)| (k.clone(), v.clone())).collect();
            for k in was.as_object().into_iter().flat_map(Map::keys).filter(|k| new.get(*k).is_none()) {
                parts.insert(k.clone(), Value::Null);
            }
            if let Some(w) = waiting(tx, &old.id)? {
                tx.advance::<PlanChangeMachine>(&w.id, PlanChangeEvent::Replace, None)?;
            }
            tx.execute(
                "INSERT INTO plan_changes(id,plan_id,workspace_id,state,body,why,actor,created_at,updated_at) VALUES(?1,?2,?3,'waiting',?4,?5,?6,?7,?7)",
                params![new_id("chg"), old.id, ws, serde_json::to_string(&parts)?, i.why.trim(), tx.actor().to_string(), tx.now],
            )?;
            return news(tx, &ws, &old.id, old.conversation_id.as_deref(), "change_waits");
        }
        put(tx, &ws, &old.id, old.version, &b, i.why.trim())?;
        news(tx, &ws, &old.id, old.conversation_id.as_deref(), "changed")
    })?;
    Ok(PlanSaved { plan: open(c, &old.id).await?, notes, waits })
}

/// The person's answer to a waiting change. What goes in is what the page showed: the change on top
/// of the plan as it stands.
async fn answer(c: &Ctx, i: PlanAnswer, yes: bool) -> Result<Plan> {
    let ws = c.workspace()?.to_string();
    c.write(|tx| {
        switch::still(tx, &i.id)?;
        let r = row(tx, &ws, &i.id)?;
        let w = waiting(tx, &r.id)?.filter(|w| w.id == i.change_id).ok_or_else(|| {
            Error::conflict("That change is no longer waiting.").recovery("Look at the plan again.")
        })?;
        if yes {
            let b = with(&r, &w)?;
            if !b.missing().is_empty() {
                return Err(Error::conflict("It no longer fits what you changed since.")
                    .recovery("Say no to it and ask for it again."));
            }
            put(tx, &ws, &r.id, r.version, &b, &w.why)?;
        }
        let e = if yes { PlanChangeEvent::Accept } else { PlanChangeEvent::Decline };
        tx.advance::<PlanChangeMachine>(&w.id, e, None)?;
        news(tx, &ws, &r.id, r.conversation_id.as_deref(), if yes { "changed" } else { "change_declined" })
    })?;
    open(c, &i.id).await
}

pub(crate) fn register(s: &mut Setup) {
    s.machine::<PlanMachine>();
    s.machine::<PlanChangeMachine>();
    s.ops.export::<Body>();
    let o = &mut s.ops;
    o.add(
        Op::write("plans.save", "Write the plan")
            .describe("Start the person's plan from the way to earn they chose, or change it: give only the sections that change. Use it whenever they want the plan changed, in any conversation. Chausar checks claims, figures and names, and works out every sum. A plan that runs does not change until the person has said yes to the difference. Switching it on is theirs alone, on the plan's page.")
            .timeout(120),
        |c: Ctx, i: PlanSave| async move { save(&c, i).await },
    );
    o.add(
        Op::read("plans.get", "Look at the plan")
            .describe("The plan with its sums, what is still missing, what waits for the person's yes and whether it runs."),
        |c: Ctx, i: PlanAsk| async move {
            let ws = c.workspace()?.to_string();
            let r = c.read(|db| meant(db, &ws, i.id.as_deref()))?;
            open(&c, &r.id).await
        },
    );
    o.add(Op::read("plans.list", "Plans"), |c: Ctx, _: Empty| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| lines(db, &ws)) as Result<Vec<Line>>
    });
    o.add(Op::read("plans.versions", "Earlier versions of a plan"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            let r = row(db, &ws, &i.id)?;
            let mut q = db.prepare("SELECT version, why, actor, at FROM plan_versions WHERE plan_id=? ORDER BY version DESC LIMIT 200")?;
            let all = q.query_map([&r.id], |r| Ok(PlanVersion { version: r.get(0)?, why: r.get(1)?, by: r.get(2)?, at: r.get(3)? }))?;
            Ok(all.collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?)
        })
    });
    o.add(
        Op::read("plans.changes", "What changed in a plan")
            .describe("The difference between two versions of a plan, with the sums before and after."),
        |c: Ctx, i: PlanChangesAsk| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let r = row(db, &ws, &i.id)?;
                let to = i.to.unwrap_or(r.version);
                let from = i.from.unwrap_or(to.saturating_sub(1).max(1));
                let at = |n: u32| -> Result<(Body, String)> {
                    db.query_row(
                        "SELECT body, why FROM plan_versions WHERE plan_id=? AND version=?",
                        params![r.id, n],
                        |r| Ok((json_col(r, "body")?, r.get("why")?)),
                    )
                    .optional()?
                    .ok_or_else(|| Error::not_found("version", &n.to_string()))
                };
                let ((a, _), (b, why)) = (at(from)?, at(to)?);
                let wants = profile::wants(&profile::all(db, &ws)?);
                Ok(PlanChanges {
                    from,
                    to,
                    why,
                    changes: body::changes(&a, &b)?,
                    before: body::sums(&a, &wants),
                    after: body::sums(&b, &wants),
                })
            })
        },
    );
    o.add(
        Op::write("plans.accept", "Say yes to a change in the plan").ui_only(),
        |c: Ctx, i: PlanAnswer| async move { answer(&c, i, true).await },
    );
    o.add(
        Op::write("plans.decline", "Say no to a change in the plan").ui_only(),
        |c: Ctx, i: PlanAnswer| async move { answer(&c, i, false).await },
    );
    week::register(o);
    super::print::register(o);
}
