//! The workspace's extra approval is a real ask rule. It uses the normal approval
//! inbox, sees the full quote and never substitutes an allowance for an owner's yes.
use super::{Quote, pin, provider};
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::policy::{self, Limits, PolicyInput, Question, Rule, Scope};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Autonomy, Code, Ctx, Effect, Error, Facts, NewEvent, Result, Tx, base, json_col};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const ORIGIN: &str = "owner:paid-media";
const TOOL: &str = "content.generate";

fn scope() -> Scope {
    Scope { tools: vec![TOOL.into()], effects: vec![Effect::Spend], ..Default::default() }
}

/// A rule edited into something else in Permissions belongs to that screen now.
/// Never remove a separate ask, a denial or a spending allowance.
fn rules(db: &Connection, ws: &str) -> Result<Vec<String>> {
    let mut ids = policy::list(db, ws)?
        .into_iter()
        .filter(|p| {
            p.origin == ORIGIN
                && p.enabled
                && p.rule == Rule::Ask
                && p.scope == scope()
                && p.limits == Limits::default()
        })
        .map(|p| p.id)
        .collect::<Vec<_>>();
    ids.sort();
    Ok(ids)
}

pub(super) fn current(db: &Connection, ws: &str, limits: (u32, Option<u32>)) -> Result<(bool, String)> {
    let ids = rules(db, ws)?;
    let revision =
        pin::digest(&[ws.into(), limits.0.to_string(), serde_json::to_string(&limits.1)?, ids.join(",")]);
    Ok((!ids.is_empty(), revision))
}

pub(super) fn change(
    tx: &Tx,
    ws: &str,
    limits: (u32, Option<u32>),
    ask: Option<bool>,
    revision: Option<&str>,
) -> Result<()> {
    let (active, expected) = current(tx, ws, limits)?;
    if revision != Some(&expected) {
        return Err(Error::conflict(
            "Paid media settings changed. Check the current settings and try again.",
        ));
    }
    let Some(ask) = ask else { return Ok(()) };
    if active == ask {
        return Ok(());
    }
    if ask {
        policy::save(
            tx,
            ws,
            None,
            PolicyInput {
                // A saved permission's title is displayed verbatim.
                title: if base::workspace(tx, ws)?.language == "hi" {
                    "शुल्क वाला मीडिया बनवाने से पहले हर बार पूछें"
                } else {
                    "Ask before each paid media request"
                }
                .into(),
                rule: Rule::Ask,
                scope: scope(),
                limits: Limits::default(),
                enabled: true,
            },
            ORIGIN,
        )?;
    } else {
        for id in rules(tx, ws)? {
            tx.execute("DELETE FROM policies WHERE workspace_id=? AND id=?", [ws, &id])?;
            tx.emit(NewEvent::new(ws, "policies", "deleted", &id, json!({})))?;
        }
    }
    Ok(())
}

/// Private provenance, stripped when a workspace moves. New orders get it only
/// from the calling context, never from the serialized GenerateInput.
#[derive(Serialize, Deserialize)]
struct Review {
    agent_id: Option<String>,
    workflow_id: Option<String>,
    authors: Vec<String>,
    reviewed: bool,
    allowance: Option<String>,
}

fn changed() -> Error {
    Error::conflict("This request now needs owner approval. Nothing was sent. Ask again.")
}

/// The original decision counted any allowance. Never spend a second allowance
/// at dispatch, or let an explicit approval override a later denial.
fn check(tx: &Tx, ws: &str, quote: &Quote, review: &Review) -> Result<Option<String>> {
    let facts = Facts {
        amount: quote.amount.clone(),
        connector: provider(&quote.provider)?.connector.map(str::to_owned),
        effect: Some(Effect::Spend),
        ..Default::default()
    };
    let zone = base::workspace(tx, ws)?.timezone;
    let q = Question {
        workspace_id: ws,
        agent_id: review.agent_id.as_deref(),
        workflow_id: review.workflow_id.as_deref(),
        authors: &review.authors,
        tool: TOOL,
        usual: Effect::Write,
        effect: Effect::Spend,
        facts: &facts,
        // Spending always asks at every autonomy level unless a rule covers it.
        autonomy: Autonomy::Suggest,
        timezone: &zone,
    };
    let decision = policy::recheck(tx, tx.now, &q)?;
    match decision.rule {
        Rule::Deny => Err(Error::new(Code::Denied, decision.because)),
        _ if review.reviewed => Ok(None),
        Rule::Allow if decision.policy_id.is_some() => Ok(decision.policy_id),
        _ => Err(changed()),
    }
}

pub(super) fn bind(c: &Ctx, tx: &Tx, ws: &str, quote: &Quote, input: &mut Value) -> Result<()> {
    if c.actor.run_id().is_none() {
        return Ok(());
    }
    let mut review = Review {
        agent_id: c.actor.agent_id().map(str::to_owned),
        workflow_id: c.actor.workflow_id().map(str::to_owned),
        authors: c.hands(tx)?,
        reviewed: false,
        allowance: None,
    };
    if let Some(id) = c.approval() {
        let req = approval::get(tx, id)?;
        if req.tool == TOOL
            && req.workspace_id == ws
            && req.actor == c.actor
            && req.effect == Effect::Spend
            && req.state == ApprovalState::Approved
            && req.facts.bound.is_some()
        {
            review.reviewed = true;
            for author in req.agents {
                if !review.authors.contains(&author) {
                    review.authors.push(author);
                }
            }
        }
    }
    review.allowance = check(tx, ws, quote, &review)?;
    input["_review"] = serde_json::to_value(review)?;
    Ok(())
}

/// Only before the first submission. A changed rule cannot interrupt receipt recovery.
pub(super) fn before_dispatch(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let (automated, saved, quote): (bool, Option<String>, Quote) = tx.query_row(
        "SELECT paid_run IS NOT NULL, json_extract(input,'$._review'), quote
         FROM content_generations WHERE workspace_id=? AND id=?",
        [ws, id],
        |r| Ok((r.get(0)?, r.get(1)?, json_col(r, "quote")?)),
    )?;
    if !automated {
        return Ok(());
    }
    let Some(saved) = saved else {
        // Pre-upgrade orders have no proof of individual review.
        return if rules(tx, ws)?.is_empty() { Ok(()) } else { Err(changed()) };
    };
    let review: Review = serde_json::from_str(&saved)?;
    if check(tx, ws, &quote, &review)? != review.allowance {
        return Err(changed());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
