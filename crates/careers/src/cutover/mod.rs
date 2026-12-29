//! Moving a running service over, and going back.
//!
//! The old service is stopped, copied and brought in, checked, and only then are people turned on
//! here, one test person first and a few at a time. Each step is the owner's decision. What code can
//! find out for itself is checked again at that moment and never taken on anybody's word; what only
//! a person can see is asked in a sentence of its own. Chausar never touches the old service: the
//! owner stops it, starts it and loads what is written out for it.

mod back;
pub mod copy;
mod enable;
mod gates;
mod old_sql;

pub use gates::{Ask, Check, Gate};

use crate::db::{all, opt, strings};
use crate::import::OldFile;
use crate::machines::*;
use crate::{flags, heard, out, shadow};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    ById, Ctx, Empty, Error, Machine, Ms, NewEvent, Op, Result, Setup, Tx, enum_col, enum_str, json_col,
    new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Decision {
    pub gate: String,
    pub approved: bool,
    pub note: Option<String>,
    /// What was checked and what was confirmed, as it was at the time.
    pub checks: Value,
    pub by: String,
    pub at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Cutover {
    pub id: String,
    pub state: CutoverState,
    pub explain: String,
    pub shadow_id: Option<String>,
    pub import_id: Option<String>,
    /// The copies made after the old service was stopped.
    pub folder: Option<String>,
    pub files: Vec<OldFile>,
    /// Where the files for the old service were written, when going back.
    pub export_path: Option<String>,
    pub decisions: Vec<Decision>,
    /// People looked after from here already.
    pub enabled: Vec<String>,
    pub still_to_enable: Vec<String>,
    /// What the next decision rests on.
    pub next: Option<Gate>,
    /// What the owner was shown the last time they looked (`careers.cutover_seen`), to say what
    /// changed since. Kept across reloads and devices.
    pub seen: Option<Seen>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Seen {
    pub at: Ms,
    pub step: CutoverState,
    pub checks: Vec<gates::Check>,
    pub confirm: Vec<gates::Ask>,
}
/// What is under way, for a screen that kept no ids.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Moving {
    pub shadow: Option<shadow::Shadow>,
    pub cutover: Option<Cutover>,
    /// The data was put back from a copy and nobody has said which service is at work
    /// (`careers.after_copy`, `careers.service_at_work`). Nothing is sent from here until then.
    pub copy_put_back: bool,
}
fn line(r: &Row) -> rusqlite::Result<Cutover> {
    let state: CutoverState = enum_col(r, "state")?;
    Ok(Cutover {
        id: r.get("id")?,
        state,
        explain: CutoverMachine::explain(state).into(),
        shadow_id: r.get("shadow_id")?,
        import_id: r.get("import_id")?,
        folder: r.get("folder")?,
        files: json_col(r, "files")?,
        export_path: r.get("export_path")?,
        decisions: vec![],
        enabled: vec![],
        still_to_enable: vec![],
        next: None,
        seen: None,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
/// Everybody who still takes part.
const ACTIVE: &str =
    "SELECT id FROM careers_candidates WHERE workspace_id=?1 AND state!='closed' AND name!='Erased'";
pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Cutover> {
    let mut x = opt(c, "SELECT * FROM careers_cutovers WHERE id=? AND workspace_id=?", [id, ws], line)?
        .ok_or_else(|| Error::not_found("move", id))?;
    x.decisions = all(c, "SELECT * FROM careers_gate_decisions WHERE cutover_id=? ORDER BY id", [id], |r| {
        Ok(Decision {
            gate: r.get("gate")?,
            approved: r.get("approved")?,
            note: r.get("note")?,
            checks: json_col(r, "checks")?,
            by: r.get("by")?,
            at: r.get("at")?,
        })
    })?;
    let on = "IN (SELECT candidate_id FROM careers_enabled WHERE workspace_id=?1)";
    x.enabled = strings(c, &format!("{ACTIVE} AND id {on}"), [ws])?;
    x.still_to_enable = strings(c, &format!("{ACTIVE} AND id NOT {on}"), [ws])?;
    x.seen = crate::db::setting(c, ws, &format!("cutover.seen.{id}"))?;
    Ok(x)
}
/// When a step was last agreed to.
fn agreed(x: &Cutover, gate: CutoverState) -> Option<Ms> {
    x.decisions.iter().rev().find(|d| d.approved && d.gate == gate.as_str()).map(|d| d.at)
}
fn note(
    tx: &Tx,
    x: &Cutover,
    ws: &str,
    gate: &str,
    yes: bool,
    why: Option<&str>,
    checks: &Value,
) -> Result<()> {
    tx.execute(
        "INSERT INTO careers_gate_decisions(cutover_id,workspace_id,gate,approved,note,checks,by,at) VALUES(?,?,?,?,?,?,?,?)",
        params![x.id, ws, gate, yes, why, checks.to_string(), tx.actor(), tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "careers_cutovers", "decided", &x.id, json!({"gate": gate, "approved": yes})))?;
    Ok(())
}

fn start(c: &Ctx) -> Result<Cutover> {
    let ws = c.workspace()?.to_string();
    c.write(|tx| {
        if let Some((_, s)) = out::moving(tx, &ws)?.filter(|m| m.1 != "rolled_back") {
            return Err(Error::conflict("There is a move already.").detail(s));
        }
        let beside = shadow::newest(tx, &ws)?.filter(|s| s.state == ShadowState::Running).ok_or_else(|| {
            Error::conflict("Chausar is not running beside the old service.")
                .recovery("Start that first. The move needs seven good days in a row.")
        })?;
        let id = new_id("cut");
        tx.execute(
            "INSERT INTO careers_cutovers(id,workspace_id,state,shadow_id,created_at,updated_at) VALUES(?,?,'planned',?,?,?)",
            params![id, ws, beside.id, tx.now, tx.now],
        )?;
        tx.emit(NewEvent::new(&ws, "careers_cutovers", "created", &id, json!({})))?;
        get(tx, &ws, &id)
    })
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct Decide {
    pub id: String,
    /// The step this decision is about, as you see it. Refused if the move has gone on since.
    pub step: String,
    /// False writes down that you looked and did not agree. Nothing else changes.
    pub approve: bool,
    pub note: Option<String>,
    /// The codes of the sentences you confirm.
    #[serde(default)]
    pub confirmed: Vec<String>,
    /// The folder with copies of the old databases, for the steps that look at them.
    pub folder: Option<String>,
    /// The import of those copies.
    pub import_id: Option<String>,
}
async fn decide(c: &Ctx, i: Decide) -> Result<Cutover> {
    let ws = c.workspace()?.to_string();
    let x = c.read(|db| get(db, &ws, &i.id))?;
    if x.state.as_str() != i.step {
        return Err(Error::conflict("The move is at another step now.").recovery("Look at it again first."));
    }
    let g = gates::look(c, &x, &i).await?;
    let record = json!({"checks": g.checks, "confirmed": i.confirmed, "asked": g.confirm});
    if !i.approve {
        return c.write(|tx| {
            note(tx, &x, &ws, x.state.as_str(), false, i.note.as_deref(), &record)?;
            get(tx, &ws, &x.id)
        });
    }
    let wrong: Vec<&Check> = g.checks.iter().filter(|k| !k.ok).collect();
    if let Some(first) = wrong.first() {
        let more = if wrong.len() > 1 { format!(" And {} more.", wrong.len() - 1) } else { String::new() };
        return Err(Error::conflict(format!("This step is not ready: {}.{more}", first.what))
            .recovery("Put that right, then decide again.")
            .data(json!({ "next": g })));
    }
    if let Some(open) = g.confirm.iter().find(|a| !i.confirmed.contains(&a.code)) {
        return Err(
            Error::invalid(format!("You have not confirmed this: {}", open.text)).data(json!({ "next": g }))
        );
    }
    c.write(|tx| {
        // The state machine lets each step be taken once, however often the button is pressed.
        let now: CutoverState =
            tx.query_row("SELECT state FROM careers_cutovers WHERE id=?", [&x.id], |r| enum_col(r, "state"))?;
        if now != x.state {
            return Err(Error::conflict("The move is at another step now."));
        }
        gates::settle(tx, &ws, &x, &i, &g)?;
        note(tx, &x, &ws, x.state.as_str(), true, i.note.as_deref(), &record)?;
        let event = match x.state {
            CutoverState::Live | CutoverState::RollingBack => CutoverEvent::Finish,
            _ => CutoverEvent::Approve,
        };
        tx.advance::<CutoverMachine>(&x.id, event, i.note.as_deref())?;
        get(tx, &ws, &x.id)
    })
}

/// A harmless question to the owner, to see that questions reach them.
const ALERT: &str = "alert_test";
fn test_alert(c: &Ctx, id: &str) -> Result<flags::Flag> {
    let ws = c.workspace()?.to_string();
    c.write(|tx| {
        let x = get(tx, &ws, id)?;
        if x.state != CutoverState::TemplatesChecked {
            return Err(Error::conflict("The move is not at this step."));
        }
        flags::raise(
            tx,
            &ws,
            None,
            ALERT,
            &format!("{id}:{}", tx.now),
            "This is a test. Answer it wherever it reached you.",
        )?;
        flags::newest(tx, &ws, ALERT)?.ok_or_else(|| Error::internal("the test question was not kept"))
    })
}

pub fn register(s: &mut Setup) {
    copy::register(s);
    s.ops.add(
        Op::write("careers.cutover_start", "Plan the move from the old service")
            .describe("Begins the checklist. Nothing changes for anybody yet.")
            .ui_only(),
        |c: Ctx, _: Empty| async move {
            heard::owner_only(&c, "move the service over")?;
            start(&c)
        },
    );
    s.ops.add(
        Op::read("careers.moving", "See the comparison and the move under way")
            .describe("The newest side-by-side run and the newest move, so any screen finds them without keeping their ids.")
            .ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            let newest = |table: &str| {
                format!("SELECT id FROM {table} WHERE workspace_id=? ORDER BY created_at DESC, id DESC LIMIT 1")
            };
            let (shadow, cut) = c.read(|db| {
                let s = strings(db, &newest("careers_shadows"), [&ws])?.pop();
                let x = strings(db, &newest("careers_cutovers"), [&ws])?.pop();
                Ok((s.map(|id| shadow::get(db, &ws, &id)).transpose()?, x.map(|id| get(db, &ws, &id)).transpose()?))
            })?;
            let cutover = match cut {
                Some(mut x) => {
                    let ask = Decide { id: x.id.clone(), step: enum_str(&x.state)?, ..Default::default() };
                    x.next = match x.state {
                        CutoverState::Finished | CutoverState::RolledBack => None,
                        _ => Some(gates::look(&c, &x, &ask).await?),
                    };
                    Some(x)
                }
                None => None,
            };
            let copy_put_back = c.read(|db| copy::unsettled(db, &ws))?;
            Ok(Moving { shadow, cutover, copy_put_back })
        },
    );
    s.ops.add(
        Op::write("careers.cutover_seen", "Keep what the move shows now")
            .describe("Called when the owner has looked at the next step, so the next look can say what changed since. Changes nothing else.")
            .ui_only(),
        |c: Ctx, i: ById| async move {
            heard::owner_only(&c, "move the service over")?;
            let ws = c.workspace()?.to_string();
            let x = c.read(|db| get(db, &ws, &i.id))?;
            let ask = Decide { id: i.id.clone(), step: enum_str(&x.state)?, ..Default::default() };
            let g = match x.state {
                CutoverState::Finished | CutoverState::RolledBack => Gate::default(),
                _ => gates::look(&c, &x, &ask).await?,
            };
            let seen = Seen { at: c.k.now(), step: x.state, checks: g.checks, confirm: g.confirm };
            c.write(|tx| crate::db::set(tx, &ws, &format!("cutover.seen.{}", i.id), &serde_json::to_value(&seen)?))?;
            Ok(seen)
        },
    );
    s.ops.add(
        Op::read("careers.cutover", "See the move and what its next step needs").ui_only(),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            let mut x = c.read(|db| get(db, &ws, &i.id))?;
            let ask = Decide { id: i.id, step: enum_str(&x.state)?, ..Default::default() };
            x.next = match x.state {
                CutoverState::Finished | CutoverState::RolledBack => None,
                _ => Some(gates::look(&c, &x, &ask).await?),
            };
            Ok(x)
        },
    );
    s.ops.add(
        Op::write("careers.cutover_decide", "Decide the next step of the move")
            .describe("Checks everything the step rests on again, then takes it. Only for the owner.")
            .ui_only()
            .timeout(600),
        |c: Ctx, i: Decide| async move {
            heard::owner_only(&c, "decide this")?;
            decide(&c, i).await
        },
    );
    s.ops.add(
        Op::write("careers.cutover_test_alert", "Send yourself a test question").ui_only(),
        |c: Ctx, i: ById| async move {
            heard::owner_only(&c, "test this")?;
            test_alert(&c, &i.id)
        },
    );
    enable::register(s);
    back::register(s);
}
