//! Turning people on here: one test person first, then a few at a time, with the owner watching.

use super::{Cutover, get};
use crate::db::{need, opt};
use crate::heard;
use crate::machines::*;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Ctx, DAY, Error, NewEvent, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

const BATCH: usize = 5;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Enable {
    pub id: String,
    /// One test person to begin with. Then up to five.
    pub candidate_ids: Vec<String>,
    /// The test person got a message and an email from here, and both were right.
    #[serde(default)]
    pub tested: bool,
}
async fn enable(c: &Ctx, i: Enable) -> Result<Cutover> {
    let ws = c.workspace()?.to_string();
    let mut who = i.candidate_ids;
    who.sort();
    who.dedup();
    if who.is_empty() || who.len() > BATCH {
        return Err(Error::invalid(format!("Turn on between one and {BATCH} people at a time.")));
    }
    let first = c.read(|db| {
        Ok(opt(db, "SELECT 1 FROM careers_enabled WHERE workspace_id=? LIMIT 1", [&ws], |_| Ok(()))?
            .is_none())
    })?;
    if !first {
        if !i.tested {
            return Err(Error::invalid(
                "Check first that the test person got a message and an email, and that both were right.",
            ));
        }
        // It opens by itself when emails bounce or somebody complains. Nobody is added while it is.
        let h = need(c, "outreach.health", "Outreach", json!({})).await?;
        if h["breaker"]["state"] != "closed" {
            return Err(Error::conflict("Sending is switched off.")
                .recovery("Find out why, switch it on again, then go on."));
        }
    }
    c.write(|tx| {
        let x = get(tx, &ws, &i.id)?;
        if x.state != CutoverState::Enabling {
            return Err(Error::conflict("The move is not at the step where people are turned on."));
        }
        for id in &who {
            if !x.still_to_enable.contains(id) && !x.enabled.contains(id) {
                return Err(Error::not_found("person who takes part", id));
            }
        }
        let test = |id: &str| -> Result<bool> {
            Ok(tx.query_row("SELECT is_test FROM careers_candidates WHERE id=?", [id], |r| r.get(0))?)
        };
        if x.enabled.is_empty() && (who.len() != 1 || !test(&who[0])?) {
            return Err(Error::invalid("Begin with one test person.").recovery(
                "Add yourself as a test person, or name your test account when you bring the records in.",
            ));
        }
        for id in who.iter().filter(|w| !x.enabled.contains(w)) {
            tx.execute(
                "INSERT INTO careers_enabled(workspace_id,candidate_id,at) VALUES(?,?,?)",
                params![ws, id, tx.now],
            )?;
            // Whatever fell due while everything stood still would otherwise go out to all of them now.
            tx.execute(
                "UPDATE careers_candidates SET deadline_at=?1, updated_at=?2 WHERE id=?3 AND deadline_at<?1",
                params![tx.now + DAY, tx.now, id],
            )?;
            tx.emit(NewEvent::new(&ws, "careers_candidates", "enabled", id, json!({"cutover_id": x.id})))?;
        }
        get(tx, &ws, &x.id)
    })
}
pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.cutover_enable", "Look after people from here")
            .describe("Opens sending for exactly the people named. One test person first, then up to five at a time. Sending itself is switched on separately.")
            .ui_only(),
        |c: Ctx, i: Enable| async move {
            heard::owner_only(&c, "turn people on")?;
            enable(&c, i).await
        },
    );
}
