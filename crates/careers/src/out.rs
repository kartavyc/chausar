//! The only door out of this module. Everything that could reach a person or a company goes through
//! `call` or `submit`, so running beside the old system, or halfway through moving over, makes
//! sending impossible in one place.

use crate::db::{all, need, opt};
use chausar_kernel::approval::{self, ApprovalEvent, ApprovalMachine, ApprovalState};
use chausar_kernel::{
    Actor, Code, Ctx, Dispatch, Effect, Error, Event, Kernel, Receipt, Result, Subscriber, Tx, Writing,
    address::Address, rusqlite::Connection,
};
use serde_json::{Value, json};

/// Why nothing may go out for this candidate right now, if anything stops it.
///
/// Bringing records in closes the door by itself. It opens for the people you name while moving
/// over, and for everyone once the move is finished. Going back closes it for good.
pub fn shut(c: &Connection, ws: &str, candidate: &str) -> Result<Option<&'static str>> {
    let is = |sql: &str, p: &[&str]| -> Result<bool> {
        Ok(opt(c, sql, chausar_kernel::rusqlite::params_from_iter(p), |_| Ok(()))?.is_some())
    };
    if is("SELECT 1 FROM careers_shadows WHERE workspace_id=? AND state='running'", &[ws])? {
        return Ok(Some("Nothing can be sent while Chausar is running beside the old service."));
    }
    // A copy put back: which service is at work is never concluded from data that may be old.
    if crate::cutover::copy::unsettled(c, ws)? {
        return Ok(Some(crate::cutover::copy::ASK));
    }
    if let Some(why) = crate::cutover::copy::kept_shut(c, ws, candidate)? {
        return Ok(Some(why));
    }
    let moving: Option<String> = opt(
        c,
        "SELECT state FROM careers_cutovers WHERE workspace_id=? ORDER BY created_at DESC, id DESC LIMIT 1",
        [ws],
        |r| r.get(0),
    )?;
    Ok(match moving.as_deref() {
        Some("live" | "finished") => None,
        Some("rolling_back" | "rolled_back") => {
            Some("You went back to the old service, so nothing is sent from here.")
        }
        Some("enabling")
            if is(
                "SELECT 1 FROM careers_enabled WHERE workspace_id=? AND candidate_id=?",
                &[ws, candidate],
            )? =>
        {
            None
        }
        None if !is("SELECT 1 FROM careers_imports WHERE workspace_id=? AND state!='checked'", &[ws])? => {
            None
        }
        _ => Some("Sending is off until you turn it on for this person while moving over."),
    })
}
/// The last look before any message leaves, for whoever did not come through this module: an
/// assistant, a workflow or the owner writing by hand. The same answer as `shut`, for the person it
/// goes to, the person it is written for, and a company that was written to for somebody.
pub fn leave_alone(c: &Connection, ws: &str, m: &Writing) -> Result<Option<String>> {
    if let Some(why) = crate::conflicts::leave_alone(c, ws, m)? {
        return Ok(Some(why));
    }
    // Open for everybody, which is nearly always.
    let Some(closed) = shut(c, ws, "")? else { return Ok(None) };
    let key = m.to.key();
    let same = |raw: &Option<String>| {
        raw.as_deref().and_then(|a| Address::parse(a, None).ok()).is_some_and(|a| a.key() == key)
    };
    let mut whose: Vec<String> =
        all(c, "SELECT id, phone, email FROM careers_candidates WHERE workspace_id=?", [ws], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .into_iter()
        .filter(|(_, phone, email): &(String, Option<String>, Option<String>)| same(phone) || same(email))
        .map(|x| x.0)
        .collect();
    if let Some((kind, id)) = m.about {
        let of = |table: &str| {
            let sql = format!("SELECT candidate_id FROM {table} WHERE workspace_id=? AND id=?");
            opt(c, &sql, [ws, id], |r| r.get::<_, String>(0))
        };
        whose.extend(match kind {
            "candidate" => Some(crate::project::named(c, ws, id)?),
            "application" => of("careers_applications")?,
            "interview" => of("careers_interviews")?,
            "opportunity" => of("careers_opportunities")?,
            _ => None,
        });
    }
    if whose.is_empty() {
        whose = all(
            c,
            "SELECT candidate_id, contact_email FROM careers_opportunities WHERE workspace_id=?1 AND contact_email IS NOT NULL
             UNION SELECT candidate_id, recipient FROM careers_sends WHERE workspace_id=?1",
            [ws],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?
        .into_iter()
        .filter(|(_, to): &(String, Option<String>)| same(to))
        .map(|x| x.0)
        .collect();
    }
    for id in &whose {
        if let Some(why) = shut(c, ws, id)? {
            return Ok(Some(why.into()));
        }
    }
    // Somebody on the list who signed up with the old service and is not looked after from here yet.
    let signed_up = || -> Result<bool> {
        let phones = all(c, "SELECT phone FROM careers_leads WHERE workspace_id=?", [ws], |r| r.get(0))?;
        Ok(phones.iter().any(same))
    };
    Ok(if whose.is_empty() && signed_up()? { Some(closed.into()) } else { None })
}
/// The newest move to this Chausar, if there is one: its id and where it is.
pub fn moving(c: &Connection, ws: &str) -> Result<Option<(String, String)>> {
    opt(
        c,
        "SELECT id, state FROM careers_cutovers WHERE workspace_id=? ORDER BY created_at DESC, id DESC LIMIT 1",
        [ws],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}
/// Old records may come in only while the old service is the one at work. Once anybody is looked
/// after from here, its records are the stale ones.
pub fn may_import(c: &Connection, ws: &str) -> Result<()> {
    match moving(c, ws)?.map(|m| m.1).as_deref() {
        Some("enabling" | "live" | "finished") => Err(Error::new(
            Code::NotAllowedNow,
            "Chausar already looks after people here, so the old service's records are out of date.",
        )
        .recovery("Nothing was brought in.")),
        Some("rolling_back") => {
            Err(Error::new(Code::NotAllowedNow, "You are going back to the old service.")
                .recovery("Finish going back first."))
        }
        _ => Ok(()),
    }
}
/// Requests this module made that still wait for a yes.
pub fn waiting(c: &Connection, ws: &str) -> Result<Vec<approval::Approval>> {
    let mut all = approval::list(c, Some(ws), Some(ApprovalState::Pending))?;
    all.retain(|a| {
        a.tool.starts_with("careers.")
            || a.input["key"]
                .as_str()
                .is_some_and(|k| k.starts_with("careers:") || k.starts_with("managed:careers:"))
            || matches!(&a.actor, Actor::Workflow { workflow_id, .. } if workflow_id == "careers")
    });
    Ok(all)
}
/// A yes runs a request at once, past the door, and by the time the door opens again they are about
/// something that has long changed.
fn withdraw(tx: &Tx, ws: &str, why: &str) -> Result<()> {
    for a in waiting(tx, ws)? {
        tx.advance::<ApprovalMachine>(&a.id, ApprovalEvent::Withdraw, Some(why))?;
        tx.wake_jobs(&format!("approval:{}", a.id))?;
    }
    Ok(())
}
/// Stop what is already on its way, whoever asked for it. `shut` refuses everything this module
/// would do from now on; this is for what left it before, and for anybody who writes to people
/// without going through here.
pub async fn settle_down(c: &Ctx, why: &str) -> Result<()> {
    let ws = c.workspace()?.to_string();
    c.write(|tx| withdraw(tx, &ws, why))?;
    need(c, "outreach.hold_all", "Outreach", json!({ "reason": why })).await?;
    Ok(())
}
/// Nobody may switch sending on while the door is shut for everyone: an assistant can write to
/// people without asking this module, and the old service is still writing to the same ones.
pub struct KeepHeld;
#[async_trait::async_trait]
impl Subscriber for KeepHeld {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let (Some(ws), "resumed", true) = (&e.workspace_id, e.kind.as_str(), e.data["all"] == true) else {
            return Ok(());
        };
        if let Some(why) = k.db().read(|c| shut(c, ws, ""))?
            && (k.db().read(|c| crate::cutover::copy::unsettled(c, ws))?
                || !k.db().read(|c| Ok(moving(c, ws)?.is_some_and(|m| m.1 == "enabling")))?)
        {
            let c = k.ctx(Actor::system("careers"), Some(ws));
            need(&c, "outreach.hold_all", "Outreach", json!({ "reason": why })).await?;
        }
        Ok(())
    }
}
fn closed(c: &Ctx, candidate: &str) -> Result<()> {
    let ws = c.workspace()?;
    match c.read(|db| shut(db, ws, candidate))? {
        None => Ok(()),
        Some(why) => {
            Err(Error::new(Code::NotAllowedNow, why).recovery("Open Moving over to see what is left to do."))
        }
    }
}
/// Housekeeping in other modules whose input this module makes up itself. Chausar's own authority
/// skips every permission, so nothing that reaches a person may ever be on this list.
const FIXED: &[&str] = &["outreach.rules", "outreach.purpose_save", "outreach.exclusions_save"];
pub async fn fixed(c: &Ctx, candidate: &str, op: &str, what: &str, input: Value) -> Result<Value> {
    if !FIXED.contains(&op) {
        return Err(Error::internal(format!("{op} must run as whoever asked for it")));
    }
    call_as(&c.clone().with_actor(Actor::system("careers")), candidate, op, what, input).await
}
/// A write that nobody outside hears about. Judged by what it would really do this time: anything
/// more than that, on Chausar's own authority, is refused and left to a person.
pub async fn housekeeping(c: &Ctx, candidate: &str, op: &str, what: &str, input: Value) -> Result<Value> {
    if matches!(c.actor, Actor::System { .. })
        && c.facts(op, &input).await?.1.effect.is_some_and(|e| e > Effect::Write)
    {
        return Err(Error::new(Code::Denied, format!("{what} would tell other people about this."))
            .recovery("Do it yourself, so you can see who is told."));
    }
    call_as(c, candidate, op, what, input).await
}
/// As whoever is asking, so their own permissions decide.
pub async fn call_as(c: &Ctx, candidate: &str, op: &str, what: &str, input: Value) -> Result<Value> {
    closed(c, candidate)?;
    need(c, op, what, input).await
}
pub async fn submit<F, Fut>(
    c: &Ctx,
    candidate: &str,
    key: &str,
    summary: &str,
    request: Value,
    f: F,
) -> Result<Receipt>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Dispatch>,
{
    closed(c, candidate)?;
    c.external("careers.application_submit", key, summary, request, f).await
}
