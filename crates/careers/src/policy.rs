//! The rules agents work by. The owner saves them, and each saving is a new version. A run works by
//! the version it read: once a newer one is in force, nothing that run does for a candidate goes
//! through. Reading again can explain a change, but cannot rebuild an old run.

use crate::db::{opt, set, setting};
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

// Keep the content stamp alongside the per-run version, without storing a second copy of the rules.
fn stamp(run_id: &str) -> String {
    format!("policy_review:{run_id}")
}

/// Whether this run may do this for a candidate. Every operation that names one asks.
pub fn check(c: &Ctx, what: &str) -> Result<()> {
    let Actor::Agent { run_id, .. } = &c.actor else { return Ok(()) };
    let reads = c.k.ops().get(what).is_some_and(|o| o.spec.effect == Effect::Read);
    if reads || ALWAYS.contains(&what) {
        return Ok(());
    }
    let ws = c.workspace()?;
    let Some((now, read)) = c.read(|db| {
        let Some(active) = current(db, ws)? else { return Ok(None) };
        let read: Option<i64> = opt(
            db,
            "SELECT version FROM careers_policy_reads WHERE workspace_id=? AND run_id=?",
            [ws, run_id],
            |r| r.get(0),
        )?;
        if read == Some(active.version)
            && setting::<String>(db, ws, &stamp(run_id))? == Some(crate::text::sha(&active.text))
        {
            return Ok(None);
        }
        Ok(Some((active.version, read)))
    })?
    else {
        return Ok(());
    };
    crate::access::log(c, ws, None, what, "this run has not reviewed the rules in force")?;
    let words = match read {
        Some(v) if v == now => "This run could not verify the current rules.".to_string(),
        Some(v) => format!(
            "The service's rules changed. This run works by version {v}, and version {now} is in force."
        ),
        None => format!("This run has not read the service's rules. Version {now} is in force."),
    };
    let recovery = if read.is_some() {
        "Start a new run and read careers.policy before continuing."
    } else {
        "Read careers.policy, work by what it says now, then try again."
    };
    Err(Error::new(Code::NotAllowedNow, words)
        .recovery(recovery)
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
            .describe("Makes a new version. Start a new run for each agent working under earlier rules.")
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
            .describe("Read this first. If the rules change after you read them, start a new run."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            let Actor::Agent { run_id, .. } = &c.actor else {
                return c.read(|db| current(db, &ws));
            };
            c.write(|tx| {
                let p = current(tx, &ws)?;
                let first = tx.execute(
                    "INSERT INTO careers_policy_reads(workspace_id,run_id,version,at) VALUES(?,?,?,?) ON CONFLICT DO NOTHING",
                    params![ws, run_id, p.as_ref().map_or(0, |p| p.version), tx.now],
                )?;
                if first == 1 && let Some(policy) = &p {
                    set(tx, &ws, &stamp(run_id), &json!(crate::text::sha(&policy.text)))?;
                }
                Ok(p)
            })
        },
    );
}
