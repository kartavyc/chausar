//! What turns used and cost. Sums are made here, never by a model, and a cost nobody told us stays
//! unknown instead of becoming zero.

use crate::hub::RunUsage;
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{Ms, NewEvent, Result, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum By {
    Agent,
    Provider,
    Model,
    Workspace,
    /// Calendar days where the owner is.
    Day,
}
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct Span {
    /// Unix milliseconds, included.
    pub from: Ms,
    /// Unix milliseconds, not included.
    pub to: Ms,
    pub by: By,
    /// Only this workspace. All of them if left out.
    #[serde(default)]
    pub workspace_id: Option<String>,
    /// Only turns handled by this provider, agent or model. Empty matches unreported values.
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UsageRow {
    /// The id of what it is about, a model name, or a day as `2026-12-16`. Empty when not known.
    pub key: String,
    pub label: Option<String>,
    /// Tokens read, including those from a cache.
    pub tokens_in: i64,
    pub tokens_cached: i64,
    pub tokens_out: i64,
    /// Millionths of a US dollar, for the turns whose cost is known. Empty if none is.
    pub cost_micros: Option<i64>,
    /// Turns whose cost is not known, such as those covered by a plan.
    pub turns_without_cost: i64,
    /// Turns whose tokens were not counted. Some programs do not tell.
    pub turns_without_tokens: i64,
    pub turns: i64,
    pub runs: i64,
}

/// Safe to repeat: the same run and turn replaces what was there.
pub fn record(tx: &Tx, u: &RunUsage) -> Result<()> {
    record_turn(tx, u, false)
}

pub(crate) fn record_turn(tx: &Tx, u: &RunUsage, workflow_model: bool) -> Result<()> {
    let n = |x: u64| i64::try_from(x).unwrap_or(i64::MAX);
    let counted = u.usage.input_tokens > 0 || u.usage.output_tokens > 0;
    let tokens = |x: u64| counted.then(|| n(x));
    tx.execute(
        "INSERT INTO usage_records(run_id,turn,workspace_id,agent_id,provider_id,model,tokens_in,tokens_cached,tokens_out,cost_micros,at,usage_group)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
         ON CONFLICT(run_id,turn) DO UPDATE SET provider_id=?5, model=?6, tokens_in=?7, tokens_cached=?8, tokens_out=?9, cost_micros=?10",
        params![
            u.run_id,
            u.turn,
            u.workspace_id,
            u.agent_id,
            u.provider_id,
            u.model,
            tokens(u.usage.input_tokens),
            tokens(u.usage.cached_tokens),
            tokens(u.usage.output_tokens),
            u.usage.cost_micros.map(n),
            tx.now,
            workflow_model.then_some("@workflow-model")
        ],
    )?;
    tx.emit(NewEvent {
        workspace_id: Some(u.workspace_id.clone()),
        topic: "usage".into(),
        kind: "recorded".into(),
        entity_id: u.run_id.clone(),
        data: json!({}),
    })?;
    Ok(())
}

/// Every zone's offset is a multiple of this, so days can be put together from such pieces.
const PIECE: i64 = 15 * 60 * 1000;

// The chart, total and breakdown all use the same filters. The caller's
// workspace boundary is enforced by usage.summary before these are applied.
const FILTER: &str = "at>=?1 AND at<?2 AND (?3 IS NULL OR workspace_id=?3)
    AND (?4 IS NULL OR provider_id=?4)
    AND (?5 IS NULL OR COALESCE(usage_group,agent_id,'')=?5)
    AND (?6 IS NULL OR COALESCE(model,'')=?6)";

pub fn summary(c: &rusqlite::Connection, s: &Span) -> Result<Vec<UsageRow>> {
    let (key, label) = match s.by {
        By::Agent => ("COALESCE(u.usage_group,u.agent_id,'')", "NULL"),
        By::Provider => ("u.provider_id", "(SELECT name FROM providers p WHERE p.id=u.provider_id)"),
        By::Model => ("COALESCE(u.model,'')", "NULL"),
        By::Workspace => ("u.workspace_id", "(SELECT name FROM workspaces w WHERE w.id=u.workspace_id)"),
        By::Day => return by_day(c, s),
    };
    let sql = format!(
        "SELECT {key} AS key, {label} AS label, COALESCE(SUM(tokens_in),0), COALESCE(SUM(tokens_cached),0), COALESCE(SUM(tokens_out),0), SUM(cost_micros),
            SUM(cost_micros IS NULL), SUM(tokens_in IS NULL), COUNT(*), COUNT(DISTINCT run_id)
         FROM usage_records u WHERE {FILTER}
         GROUP BY 1 ORDER BY COALESCE(SUM(tokens_in),0)+COALESCE(SUM(tokens_out),0) DESC, COUNT(*) DESC, 1"
    );
    let mut q = c.prepare_cached(&sql)?;
    let rows =
        q.query_map(params![s.from, s.to, s.workspace_id, s.provider_id, s.agent_id, s.model], |r| {
            Ok(UsageRow {
                key: r.get(0)?,
                label: r.get(1)?,
                tokens_in: r.get(2)?,
                tokens_cached: r.get(3)?,
                tokens_out: r.get(4)?,
                cost_micros: r.get(5)?,
                turns_without_cost: r.get(6)?,
                turns_without_tokens: r.get(7)?,
                turns: r.get(8)?,
                runs: r.get(9)?,
            })
        })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn by_day(c: &rusqlite::Connection, s: &Span) -> Result<Vec<UsageRow>> {
    let zone: Option<String> = c
        .query_row(
            "SELECT timezone FROM workspaces WHERE ?1 IS NULL OR id=?1 ORDER BY created_at, rowid LIMIT 1",
            [&s.workspace_id],
            |r| r.get(0),
        )
        .optional()?;
    let zone: chrono_tz::Tz = zone.and_then(|z| z.parse().ok()).unwrap_or(chrono_tz::UTC);
    let day = |at: Ms| {
        let t = chrono::DateTime::from_timestamp_millis(at).unwrap_or_default();
        t.with_timezone(&zone).format("%Y-%m-%d").to_string()
    };
    let mut q = c.prepare_cached(&format!(
        "SELECT at/?7, run_id, COALESCE(SUM(tokens_in),0), COALESCE(SUM(tokens_cached),0), COALESCE(SUM(tokens_out),0),
            SUM(cost_micros), SUM(cost_micros IS NULL), SUM(tokens_in IS NULL), COUNT(*)
         FROM usage_records WHERE {FILTER} GROUP BY 1, 2",
    ))?;
    let mut days: BTreeMap<String, (UsageRow, std::collections::BTreeSet<String>)> = BTreeMap::new();
    let mut rows =
        q.query(params![s.from, s.to, s.workspace_id, s.provider_id, s.agent_id, s.model, PIECE])?;
    while let Some(r) = rows.next()? {
        let key = day(r.get::<_, i64>(0)? * PIECE);
        let (d, runs) = days.entry(key.clone()).or_default();
        d.key = key;
        d.tokens_in += r.get::<_, i64>(2)?;
        d.tokens_cached += r.get::<_, i64>(3)?;
        d.tokens_out += r.get::<_, i64>(4)?;
        if let Some(cost) = r.get::<_, Option<i64>>(5)? {
            *d.cost_micros.get_or_insert(0) += cost;
        }
        d.turns_without_cost += r.get::<_, i64>(6)?;
        d.turns_without_tokens += r.get::<_, i64>(7)?;
        d.turns += r.get::<_, i64>(8)?;
        runs.insert(r.get(1)?);
    }
    Ok(days.into_values().map(|(d, runs)| UsageRow { runs: runs.len() as i64, ..d }).collect())
}
