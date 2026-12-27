//! What the numbers screen shows beyond `careers.numbers`: who is at which stage, how many went on
//! from each stage to the next, and what each assistant of the service did and what it cost.
//!
//! Counted from records only, test people left out. A share is given only over ten cases or more,
//! and always with the counts behind it. People whose stage history does not start at the beginning
//! (some brought over from the old service) are left out of the steps and listed, so nothing is
//! divided over a history that is not there.

use crate::db::all;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Ctx, Empty, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The way through the service, in order. A step counts someone who reached the first stage and
/// later any stage after it: the service may skip a stage (an interview can come before a shortlist).
pub const WAY: &[&str] =
    &["picked", "opted_in", "onboarded", "targets_approved", "sent", "replied", "interview"];
/// No share is given over fewer cases than this.
pub const LEAST: usize = 10;

#[derive(Debug, Clone, Serialize, JsonSchema, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct StageNow {
    pub stage: String,
    pub people: Vec<Person>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct StageStep {
    pub from: String,
    pub to: String,
    /// Everyone with a whole history who reached `from`.
    pub reached: Vec<Person>,
    /// Of those, who reached `to` or a stage after it.
    pub went_on: Vec<Person>,
    /// Whole percent, only when `reached` has at least ten people.
    pub share: Option<i64>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Assistant {
    pub agent_id: String,
    pub name: String,
    pub runs: i64,
    /// Runs stopped by an error, or that could not get further by themselves.
    pub runs_failed: i64,
    /// Requests it put to the owner.
    pub asked: i64,
    /// The owner said yes (whether or not it then worked).
    pub said_yes: i64,
    /// The owner said no.
    pub refused: i64,
    /// Not answered in time, or no longer needed.
    pub not_answered: i64,
    /// Still waiting for the owner.
    pub waiting: i64,
    /// What its runs cost as the AI service reported it, in millionths of a US dollar. Absent when no
    /// run of it reported a cost.
    pub cost_micros: Option<i64>,
    /// Runs whose cost the AI service did not report.
    pub runs_without_cost: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct OldCost {
    pub kind: String,
    pub currency: String,
    pub micros: i64,
    pub entries: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Figures {
    /// Live people at each stage, in the order of the way through the service, then the others.
    pub stages: Vec<StageNow>,
    pub steps: Vec<StageStep>,
    /// People left out of the steps: their recorded history does not start at the beginning.
    pub without_history: Vec<Person>,
    /// The assistants given work in the service, with what they did.
    pub assistants: Vec<Assistant>,
    /// Costs brought over from the old service, as it recorded them. Not what Chausar spends.
    pub old_costs: Vec<OldCost>,
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("careers.figures", "See the job-search service's numbers in detail")
            .describe("Who is at which stage, how many went on from each stage to the next (a share only over ten people), and what each assistant of the service did, how often the owner said no, and what it cost where the AI service reported it. Test people are left out.")
            .ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| figures(db, &ws))
        },
    );
}

fn has_table(db: &Connection, name: &str) -> Result<bool> {
    Ok(crate::db::count(db, "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?", [name])? > 0)
}

pub fn figures(db: &Connection, ws: &str) -> Result<Figures> {
    let people: Vec<(String, String, String)> = all(
        db,
        "SELECT id, name, state FROM careers_candidates WHERE workspace_id=? AND is_test=0 ORDER BY name, id",
        [ws],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let who: HashMap<&str, &str> = people.iter().map(|(i, n, _)| (i.as_str(), n.as_str())).collect();
    let person = |id: &str| Person { id: id.into(), name: who.get(id).copied().unwrap_or_default().into() };

    // Now: live people by stage.
    let mut now: BTreeMap<usize, StageNow> = BTreeMap::new();
    for (id, _, state) in people.iter().filter(|p| p.2 != "closed") {
        let at = WAY.iter().position(|w| w == state).unwrap_or(WAY.len() + state.len());
        now.entry(at)
            .or_insert_with(|| StageNow { stage: state.clone(), people: vec![] })
            .people
            .push(person(id));
    }

    // The steps, from each person's own history.
    let log: Vec<(String, Option<String>, String)> = all(
        db,
        "SELECT l.candidate_id, l.from_stage, l.to_stage FROM careers_stage_log l
         JOIN careers_candidates c ON c.id=l.candidate_id AND c.is_test=0
         WHERE l.workspace_id=? ORDER BY l.candidate_id, l.at, l.id",
        [ws],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let mut first: HashMap<&str, bool> = HashMap::new();
    let mut reached: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (id, from, to) in &log {
        first.entry(id.as_str()).or_insert(from.is_none());
        let seen = reached.entry(id.as_str()).or_default();
        if let Some(f) = from {
            seen.insert(f.as_str());
        }
        seen.insert(to.as_str());
    }
    let whole = |id: &str| first.get(id).copied().unwrap_or(false);
    let without_history: Vec<Person> = people.iter().filter(|p| !whole(&p.0)).map(|p| person(&p.0)).collect();
    let mut steps = vec![];
    for (n, pair) in WAY.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        let mut there = vec![];
        let mut on = vec![];
        for (id, _, _) in people.iter().filter(|p| whole(&p.0)) {
            let seen = &reached[id.as_str()];
            if !seen.contains(a) {
                continue;
            }
            there.push(person(id));
            if WAY[n + 1..].iter().any(|later| seen.contains(later)) {
                on.push(person(id));
            }
        }
        let share = (there.len() >= LEAST)
            .then(|| (on.len() as i64 * 100 + there.len() as i64 / 2) / there.len() as i64);
        steps.push(StageStep { from: a.into(), to: b.into(), reached: there, went_on: on, share });
    }

    Ok(Figures {
        stages: now.into_values().collect(),
        steps,
        without_history,
        assistants: assistants(db, ws)?,
        old_costs: all(
            db,
            "SELECT kind, currency, sum(micros), count(*) FROM careers_costs WHERE workspace_id=? GROUP BY kind, currency ORDER BY kind, currency",
            [ws],
            |r| Ok(OldCost { kind: r.get(0)?, currency: r.get(1)?, micros: r.get(2)?, entries: r.get(3)? }),
        )?,
    })
}

/// The assistants given work in the service (`careers_access`), with their runs and what they asked.
fn assistants(db: &Connection, ws: &str) -> Result<Vec<Assistant>> {
    let ids = crate::db::strings(
        db,
        "SELECT agent_id FROM careers_access WHERE workspace_id=? ORDER BY agent_id",
        [ws],
    )?;
    let agents = has_table(db, "agents")?;
    let runs = has_table(db, "runs")?;
    let mut out = vec![];
    for id in ids {
        let name = if agents {
            all(db, "SELECT name FROM agents WHERE id=?", [&id], |r| r.get::<_, String>(0))?.pop()
        } else {
            None
        }
        .unwrap_or_else(|| id.clone());
        let (mut n, mut failed, mut no_cost, mut cost) = (0, 0, 0, None::<i64>);
        if runs {
            let rows: Vec<(String, String)> = all(
                db,
                "SELECT state, used FROM runs WHERE workspace_id=? AND agent_id=?",
                [ws, &id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            for (state, used) in rows {
                n += 1;
                if matches!(state.as_str(), "failed" | "blocked") {
                    failed += 1;
                }
                let micros = serde_json::from_str::<serde_json::Value>(&used)
                    .ok()
                    .and_then(|u| u["cost_micros"].as_i64())
                    .filter(|m| *m > 0);
                match micros {
                    Some(m) => cost = Some(cost.unwrap_or(0) + m),
                    None => no_cost += 1,
                }
            }
        }
        // Who asked is kept as the actor; an agent's requests name its id.
        let mut by_state: HashMap<String, i64> = HashMap::new();
        for (state, k) in all(
            db,
            "SELECT state, count(*) FROM approvals WHERE workspace_id=? AND json_extract(actor,'$.kind')='agent' AND json_extract(actor,'$.agent_id')=? GROUP BY state",
            [ws, &id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
        )? {
            by_state.insert(state, k);
        }
        let s = |names: &[&str]| names.iter().map(|x| by_state.get(*x).copied().unwrap_or(0)).sum::<i64>();
        out.push(Assistant {
            agent_id: id,
            name,
            runs: n,
            runs_failed: failed,
            asked: by_state.values().sum(),
            said_yes: s(&["approved", "done", "failed"]),
            refused: s(&["declined"]),
            not_answered: s(&["expired", "withdrawn"]),
            waiting: s(&["pending"]),
            cost_micros: cost,
            runs_without_cost: no_cost,
        });
    }
    Ok(out)
}
