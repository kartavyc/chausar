//! The rules agents work by. The owner saves them, and each saving is a new version. A run works by
//! the version it read: once a newer one is in force, nothing that run does for a candidate goes
//! through until it has read the rules again. Without saved rules there is nothing to compare.

use crate::db::opt;
use crate::heard;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, Code, Ctx, Effect, Empty, Error, Ms, NewEvent, Op, Result, Setup, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Policy {
    pub version: i64,
    pub text: String,
    pub at: Ms,
}
pub fn current(c: &Connection, ws: &str) -> Result<Option<Policy>> {
    opt(
        c,
        "SELECT version, text, at FROM careers_policies WHERE workspace_id=? ORDER BY version DESC LIMIT 1",
        [ws],
        |r| Ok(Policy { version: r.get(0)?, text: r.get(1)?, at: r.get(2)? }),
    )
}
/// What somebody asks for themselves is never refused because of our paperwork.
const ALWAYS: &[&str] = &["careers.candidate_opt_out", "careers.candidate_pause"];

/// Whether this run may do this for a candidate. Every operation that names one asks.
pub fn check(c: &Ctx, what: &str) -> Result<()> {
    let Actor::Agent { run_id, .. } = &c.actor else { return Ok(()) };
    let reads = c.k.ops().get(what).is_some_and(|o| o.spec.effect == Effect::Read);
    if reads || ALWAYS.contains(&what) {
        return Ok(());
    }
    let ws = c.workspace()?;
    let (now, read) = c.read(|db| {
        let read: Option<i64> = opt(
            db,
            "SELECT version FROM careers_policy_reads WHERE workspace_id=? AND run_id=?",
            [ws, run_id],
            |r| r.get(0),
        )?;
        Ok((current(db, ws)?.map(|p| p.version), read))
    })?;
    let Some(now) = now.filter(|v| read != Some(*v)) else { return Ok(()) };
    crate::access::log(c, ws, None, what, "the rules are newer than the ones this run works by")?;
    let words = match read {
        Some(v) => format!(
            "The service's rules changed. This run works by version {v}, and version {now} is in force."
        ),
        None => format!("This run has not read the service's rules. Version {now} is in force."),
    };
    Err(Error::new(Code::NotAllowedNow, words)
        .recovery("Read careers.policy, work by what it says now, then try again.")
        .data(json!({ "active": now, "read": read })))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PolicySave {
    /// The whole text. It replaces the version in force.
    pub text: String,
}
pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.policy_save", "Change the rules agents work by")
            .describe("Makes a new version. Agents already at work have to read it before they do anything more.")
            .ui_only(),
        |c: Ctx, i: PolicySave| async move {
            heard::owner_only(&c, "change the rules")?;
            let ws = c.workspace()?.to_string();
            let text = i.text.trim().to_string();
            if text.is_empty() {
                return Err(Error::invalid("Write the rules first."));
            }
            let who = c.actor.to_string();
            c.write(|tx| {
                let before = current(tx, &ws)?;
                if let Some(same) = before.clone().filter(|p| p.text == text) {
                    return Ok(same);
                }
                let p = Policy { version: before.map_or(1, |p| p.version + 1), text, at: tx.now };
                let id = new_id("pol");
                tx.execute(
                    "INSERT INTO careers_policies(id,workspace_id,version,text,saved_by,at) VALUES(?,?,?,?,?,?)",
                    params![id, ws, p.version, p.text, who, p.at],
                )?;
                tx.emit(NewEvent::new(&ws, "careers_policies", "changed", &id, json!({ "version": p.version })))?;
                Ok(p)
            })
        },
    );
    s.ops.add(
        Op::read("careers.policy", "Read the rules of the service")
            .describe("Read this first. What you do for a candidate is refused until you have read the version in force."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            let p = c.read(|db| current(db, &ws))?;
            if let (Some(p), Actor::Agent { run_id, .. }) = (&p, &c.actor) {
                c.write(|tx| {
                    tx.execute(
                        "INSERT INTO careers_policy_reads VALUES(?,?,?,?) ON CONFLICT DO UPDATE SET version=excluded.version, at=excluded.at",
                        params![ws, run_id, p.version, tx.now],
                    )?;
                    Ok(())
                })?;
            }
            Ok(p)
        },
    );
}
