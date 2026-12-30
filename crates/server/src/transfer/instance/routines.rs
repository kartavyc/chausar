//! A portable routine can only ask one exported agent a fixed question. Reject a
//! richer source body as a whole: dropping a check could make work unconditional.
use super::{
    InstanceAgents,
    archive::{public_text, shareable},
};
use chausar_kernel::{Ms, Result, Tx, rusqlite::Connection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_ROUTINES: usize = 500;

/// Workflows owns both the schedule parser and the paused machine transition.
pub struct InstanceRoutines {
    pub valid: fn(&InstanceSchedule, Ms) -> bool,
    pub add_paused: fn(&Tx, &str, &str, &PortableRoutine) -> Result<()>,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstanceSchedule {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cron: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crons: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub every: Option<String>,
    pub timezone: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PortableRoutine {
    pub agent: u16,
    pub title: String,
    pub prompt: String,
    pub schedule: InstanceSchedule,
    pub quiet: bool,
}

impl PortableRoutine {
    fn valid(&self, bridge: &InstanceAgents, workflows: &InstanceRoutines, now: Ms) -> bool {
        let s = &self.schedule;
        let plain = |v: &str, max: usize| {
            !v.is_empty()
                && v.len() <= max
                && v == v.trim()
                && !v.contains(['\n', '\r', '\t'])
                && shareable(v, bridge)
        };
        plain(&self.title, 512)
            && public_text(&self.title, bridge)
            && self.prompt.len() <= 16 * 1024
            && !self.prompt.trim().is_empty()
            && !["{{", "{%", "{#"].iter().any(|pattern| self.prompt.contains(pattern))
            && public_text(&self.prompt, bridge)
            && plain(&s.timezone, 128)
            && s.every.as_deref().is_none_or(|v| plain(v, 64))
            && s.cron.as_deref().is_none_or(|v| plain(v, 256))
            && s.crons.as_ref().is_none_or(|v| (1..=8).contains(&v.len()) && v.iter().all(|t| plain(t, 256)))
            && (workflows.valid)(s, now)
    }
}

#[derive(Serialize, JsonSchema)]
pub(super) struct InstanceRoutine {
    pub key: String,
    pub agent_key: String,
    pub agent_name: String,
    pub business: Option<String>,
    pub title: String,
    pub prompt: String,
    pub schedule: InstanceSchedule,
    pub quiet: bool,
}

impl super::Manifest {
    pub(super) fn review_routines(&self) -> Vec<InstanceRoutine> {
        self.routines
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let agent = &self.agents[usize::from(r.agent)];
                InstanceRoutine {
                    key: format!("routine-{i}"),
                    agent_key: r.agent.to_string(),
                    agent_name: agent.name.clone(),
                    business: agent.business.clone(),
                    title: r.title.clone(),
                    prompt: r.prompt.clone(),
                    schedule: r.schedule.clone(),
                    quiet: r.quiet,
                }
            })
            .collect()
    }

    pub(super) fn valid_routines(
        &self,
        bridge: &InstanceAgents,
        workflows: &InstanceRoutines,
        now: Ms,
    ) -> bool {
        self.routines.len() <= MAX_ROUTINES
            && self
                .routines
                .iter()
                .all(|r| usize::from(r.agent) < self.agents.len() && r.valid(bridge, workflows, now))
    }
}

// Deliberately narrower than RoutineBody. No scripts, routes, provider choices,
// checks, one-off times, deadlines, or custom catch-up/limit policies.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceBody {
    #[serde(rename = "do")]
    action: Ask,
    schedule: InstanceSchedule,
    #[serde(default)]
    quiet: bool,
    #[serde(default, rename = "catch_up")]
    _catch_up: Once,
}

#[derive(Default, Deserialize)]
enum Once {
    #[default]
    #[serde(rename = "once")]
    Once,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    agent_id: String,
    prompt: String,
}

pub(super) fn collect(
    db: &Connection,
    agents: &BTreeMap<(String, String), u16>,
    bridge: &InstanceAgents,
    workflows: &InstanceRoutines,
    now: Ms,
) -> Result<(Vec<PortableRoutine>, u32)> {
    let mut query = db.prepare(
        "SELECT w.id, CASE WHEN length(CAST(r.title AS BLOB))<=512 THEN r.title END,
                CASE WHEN r.origin='owner' AND r.hands='[]' AND length(CAST(r.body AS BLOB))<=32768 AND json_valid(r.body)
                     THEN json_set(r.body,'$.schedule.timezone',coalesce(r.body->>'$.schedule.timezone',w.timezone)) END
         FROM routines r JOIN workspaces w ON r.workspace_id=w.id
         WHERE r.state IN ('active','paused','failing') AND w.state='active'
           AND NOT EXISTS(SELECT 1 FROM holds WHERE workspace_id=w.id)
         ORDER BY w.id, r.id",
    )?;
    let mut rows = query.query([])?;
    let mut routines = Vec::new();
    let mut skipped = 0u32;
    while let Some(row) = rows.next()? {
        let ws = row.get::<_, String>(0)?;
        let title = row.get::<_, Option<String>>(1)?;
        let body = row.get::<_, Option<String>>(2)?;
        if routines.len() < MAX_ROUTINES
            && let (Some(title), Some(body)) = (title, body)
            && let Ok(body) = serde_json::from_str::<SourceBody>(&body)
            && let Some(&agent) = agents.get(&(ws, body.action.agent_id))
        {
            let routine = PortableRoutine {
                agent,
                title,
                prompt: body.action.prompt,
                schedule: body.schedule,
                quiet: body.quiet,
            };
            if routine.valid(bridge, workflows, now) {
                routines.push(routine);
                continue;
            }
        }
        skipped = skipped.saturating_add(1);
    }
    Ok((routines, skipped))
}
