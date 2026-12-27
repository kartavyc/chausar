//! The week of a running plan: its goals with what was done towards them, and the work under way.

use super::{PlanState, meant, news, row, rows};
use crate::plan::body::Milestone;
use chausar_kernel::op::Registry;
use chausar_kernel::rusqlite::{self, Connection, params};
use chausar_kernel::{Actor, Code, Ctx, Error, Ms, Op, Result, base, json_col, new_id};
use chrono::{DateTime, Datelike, Days, NaiveDate, NaiveTime, TimeZone};
use chrono_tz::Tz;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

fn zone(c: &Connection, ws: &str) -> Result<Tz> {
    Ok(base::workspace(c, ws)?.timezone.parse().unwrap_or(chrono_tz::Asia::Kolkata))
}
/// Six in the evening of a day, where the person is.
pub fn evening(c: &Ctx, day: NaiveDate) -> Result<Ms> {
    let ws = c.workspace()?.to_string();
    let tz = c.read(|db| zone(db, &ws))?;
    let at = day.and_time(NaiveTime::from_hms_opt(18, 0, 0).unwrap_or_default());
    Ok(tz
        .from_local_datetime(&at)
        .earliest()
        .map_or_else(|| at.and_utc().timestamp_millis(), |t| t.timestamp_millis()))
}
fn today(tz: Tz, now: Ms) -> NaiveDate {
    DateTime::from_timestamp_millis(now).unwrap_or_default().with_timezone(&tz).date_naive()
}
fn monday(d: NaiveDate) -> NaiveDate {
    d.checked_sub_days(Days::new(d.weekday().num_days_from_monday().into())).unwrap_or(d)
}

/// What shows that something was done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schemars(rename = "PlanEvidence")]
pub enum Evidence {
    /// A file here, by id and the current version selected as proof.
    File {
        id: String,
        /// Omitted only on older entries or by clients which did not select a version.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<u32>,
    },
    /// A record here, such as a customer or a deal, by id.
    Record { id: String },
    /// A finished task, by id.
    Task { id: String },
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanProgressNote")]
pub struct Progress {
    pub id: String,
    pub number: i64,
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Evidence>,
    /// Who counted it, as an actor.
    pub by: String,
    pub at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanGoalNow")]
pub struct GoalNow {
    pub what: String,
    pub target: u32,
    pub done: u32,
    pub notes: Vec<Progress>,
}
/// A piece of work the plan made.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanWork")]
pub struct Work {
    pub task_id: String,
    pub title: String,
    /// As the board has it: `todo`, `doing`, `done` and so on.
    pub state: String,
    /// Someone in this workspace follows up. No identity is included in the plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_person: Option<bool>,
    /// The agent working on the task, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// What came of it, or what is in the way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanWeek")]
pub struct Week {
    pub plan_id: String,
    pub version: u32,
    pub title: String,
    pub state: PlanState,
    /// The Monday and the Sunday, as `2026-03-30`.
    pub from: String,
    pub to: String,
    pub goals: Vec<GoalNow>,
    /// What is done on a working day.
    pub day: Vec<String>,
    /// The next one not past yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Milestone>,
    pub work: Vec<Work>,
    /// Somebody else wants the plan changed, and that waits for the person.
    pub waiting: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct PlanWeekAsk {
    /// The running plan when left out.
    pub id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanProgressCheck {
    /// The version shown by plans.week.
    pub version: u32,
    /// The first day of that week in the workspace.
    pub from: String,
    /// Number of entries already shown for this goal. The log is append-only.
    pub entries: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanProgress {
    #[serde(default)]
    pub id: Option<String>,
    /// The goal of the week, as the plan names it.
    pub goal: String,
    /// How many more. The person may take some back with a number below nothing.
    pub number: i64,
    #[serde(default)]
    pub note: String,
    /// For a progress form, give the plan id and the exact week and log that were shown.
    #[serde(default)]
    pub expect: Option<PlanProgressCheck>,
    /// What shows it. Required except for the owner.
    #[serde(default)]
    pub evidence: Option<Evidence>,
}

fn notes(c: &Connection, plan: &str, week: &str, goal: &str) -> Result<Vec<Progress>> {
    let mut q = c.prepare_cached(
        "SELECT * FROM plan_progress WHERE plan_id=? AND week=? AND goal=? ORDER BY at, rowid",
    )?;
    let all = q.query_map([plan, week, goal], |r| {
        Ok(Progress {
            id: r.get("id")?,
            number: r.get("number")?,
            note: r.get("note")?,
            evidence: if r.get_ref("evidence")? == rusqlite::types::ValueRef::Null {
                None
            } else {
                Some(json_col(r, "evidence")?)
            },
            by: r.get("actor")?,
            at: r.get("at")?,
        })
    })?;
    Ok(all.collect::<rusqlite::Result<_>>()?)
}

async fn week(c: &Ctx, id: Option<&str>) -> Result<Option<Week>> {
    let ws = c.workspace()?.to_string();
    let now = c.k.now();
    let found = c.read(|db| {
        let r = match id {
            Some(id) => Some(row(db, &ws, id)?),
            None => {
                rows(db, &ws)?.into_iter().find(|r| matches!(r.state, PlanState::Active | PlanState::Paused))
            }
        };
        let Some(r) = r else { return Ok(None) };
        let day = today(zone(db, &ws)?, now);
        let from = monday(day);
        let key = from.to_string();
        let goals = r.body.week.iter().map(|g| {
            let mut notes = notes(db, &r.id, &key, &g.what)?;
            if !matches!(c.actor, Actor::Owner) {
                // Paired device identifiers have no place in the shared history.
                for entry in &mut notes {
                    if entry.by.starts_with("person:") {
                        entry.by = "person".to_string();
                    }
                }
            }
            let done = notes.iter().map(|n| n.number).sum::<i64>().max(0);
            Ok(GoalNow {
                what: g.what.clone(),
                target: g.target,
                done: u32::try_from(done).unwrap_or(u32::MAX),
                notes,
            })
        });
        let goals = goals.collect::<Result<Vec<_>>>()?;
        let next = r
            .body
            .milestones
            .iter()
            .find(|m| crate::plan::body::day(&m.by).is_some_and(|d| d >= day))
            .cloned();
        let w = Week {
            waiting: super::waiting(db, &r.id)?.is_some(),
            plan_id: r.id.clone(),
            version: r.version,
            title: r.body.title,
            state: r.state,
            to: from.checked_add_days(Days::new(6)).unwrap_or(from).to_string(),
            from: key,
            goals,
            day: r.body.day,
            next,
            work: vec![],
        };
        Ok(Some((w, crate::switch::made(db, &r.id)?)))
    })?;
    let Some((mut w, made)) = found else { return Ok(None) };
    for m in made.iter().filter(|m| m.is_work()) {
        let Ok(t) = c.call("tasks.get", json!({ "id": m.id })).await else { continue };
        let get = |k: &str| t[k].as_str().filter(|s| !s.trim().is_empty()).map(str::to_string);
        w.work.push(Work {
            task_id: m.id.clone(),
            title: get("title").unwrap_or_else(|| m.title.clone()),
            state: get("state").unwrap_or_default(),
            agent_id: get("agent_id"),
            has_person: (matches!(&c.actor, Actor::Owner | Actor::Person { .. })
                && t["responsibility"]["person_key"].is_string())
            .then_some(true),
            result: get("result").or_else(|| get("problem")),
            conversation_id: get("conversation_id"),
        });
    }
    Ok(Some(w))
}

/// Check the proof as the person logging it. Pin the checked file even for a caller
/// without a version so a later edit cannot silently replace a reviewer’s evidence.
async fn checked(c: &Ctx, mut e: Evidence) -> Result<Evidence> {
    let (op, id) = match &e {
        Evidence::File { id, .. } => ("files.get", id),
        Evidence::Record { id } => ("objects.get", id),
        Evidence::Task { id } => ("tasks.get", id),
    };
    let unavailable =
        || Error::invalid("Choose an available finished task, completed file or current record.");
    if c.k.ops().get(op).is_none() {
        return Err(unavailable());
    }
    let v = match c.call(op, json!({ "id": id })).await {
        Ok(v) if v["id"] == *id && v["workspace_id"] == c.workspace()? => v,
        Ok(_) => return Err(unavailable()),
        Err(e) if matches!(e.code, Code::NotFound | Code::InvalidInput | Code::Denied) => {
            return Err(unavailable());
        }
        Err(e) => return Err(e),
    };
    match &mut e {
        Evidence::Task { .. } if v["state"] == "done" => {}
        Evidence::Record { .. }
            if v["archived"] != true && v["merged_into"].is_null() && v["state"] != "draft" => {}
        Evidence::File { version, .. }
            if v["state"] == "live"
                && v["draft"] != true
                && v["withheld"].is_null()
                && v["missing"].as_array().is_none_or(Vec::is_empty) =>
        {
            let actual = v["version"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(unavailable)?;
            if version.is_some_and(|expected| expected != actual) {
                return Err(Error::conflict(
                    "This file changed. Review the new version before choosing it again.",
                ));
            }
            *version = Some(actual);
        }
        _ => return Err(unavailable()),
    }
    Ok(e)
}

async fn progress(c: &Ctx, i: PlanProgress) -> Result<Week> {
    let ws = c.workspace()?.to_string();
    let r = c.read(|db| meant(db, &ws, i.id.as_deref()))?;
    if !matches!(r.state, PlanState::Active | PlanState::Paused) {
        return Err(Error::new(Code::NotAllowedNow, "The plan is not switched on."));
    }
    let Some(goal) = r.body.week.iter().find(|g| crate::words::flat(&g.what) == crate::words::flat(&i.goal))
    else {
        let all = r.body.week.iter().map(|g| format!("\"{}\"", g.what)).collect::<Vec<_>>().join(", ");
        return Err(Error::invalid("That is no goal of this week.").recovery(format!("The goals are {all}.")));
    };
    let owner = matches!(c.actor, Actor::Owner);
    if i.number == 0 || i.number.unsigned_abs() > 10_000 || (i.number < 0 && !owner) {
        return Err(Error::invalid("Enter a quantity from 1 to 10,000. Only the owner can subtract."));
    }
    if i.note.trim().chars().count() > 300 {
        return Err(Error::invalid("Keep the progress note to 300 characters."));
    }
    let evidence = match i.evidence {
        None if !owner => {
            return Err(Error::invalid("Show what was done: a file, a record or a finished task, by id."));
        }
        Some(e) => Some(serde_json::to_string(&checked(c, e).await?)?),
        None => None,
    };
    c.write(|tx| {
        let week = monday(today(zone(tx, &ws)?, tx.now)).to_string();
        // Other people can log progress while the proof is being checked. Compare entry
        // count rather than totals (a correction can undo a change) or client timestamps.
        let current = row(tx, &ws, &r.id)?;
        let (entries, total): (i64,i64) = tx.query_row(
            "SELECT COUNT(*), COALESCE(SUM(number),0) FROM plan_progress WHERE plan_id=? AND week=? AND goal=?",
            params![r.id,week,goal.what],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if current.version != r.version || !matches!(current.state, PlanState::Active | PlanState::Paused)
            || i.expect.is_some_and(|seen| i.id.as_ref()!=Some(&r.id) || seen.from != week || seen.version != current.version || seen.entries != entries) {
            return Err(Error::conflict("The plan, week or progress changed. Review the latest entries before logging again."));
        }
        if i.number < 0 && total < -i.number {
            return Err(Error::invalid("You cannot subtract more than this week’s total."));
        }
        // A new revision of the same file is still the same piece of work. Include
        // pre-version entries and prior weeks without disclosing their contents.
        let twice: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM plan_progress WHERE plan_id=?1 AND goal=?2
             AND json_extract(evidence,'$.kind')=json_extract(?3,'$.kind')
             AND json_extract(evidence,'$.id')=json_extract(?3,'$.id'))",
            params![r.id, goal.what, evidence],
            |r| r.get(0),
        )?;
        if twice {
            return Err(Error::conflict("That was counted already."));
        }
        let note = i.note.trim();
        tx.execute(
            "INSERT INTO plan_progress(id,plan_id,workspace_id,week,goal,number,note,evidence,actor,at) VALUES(?,?,?,?,?,?,?,?,?,?)",
            params![new_id("prog"), r.id, ws, week, goal.what, i.number, note, evidence, tx.actor().to_string(), tx.now],
        )?;
        news(tx, &ws, &r.id, r.conversation_id.as_deref(), "progress")
    })?;
    week(c, Some(&r.id)).await?.ok_or_else(|| Error::not_found("plan", &r.id))
}

pub(super) fn register(o: &mut Registry) {
    o.add(
        Op::read("plans.week", "This week in the plan")
            .describe("The goals of this week with what was done towards each, the next milestone, and the work the plan has under way. Nothing when no plan runs."),
        |c: Ctx, i: PlanWeekAsk| async move { week(&c, i.id.as_deref()).await },
    );
    o.add(
        Op::write("plans.progress", "Count something towards a goal of the week")
            .describe("Count what was really done towards a goal of this week, with the file, record or finished task that shows it."),
        |c: Ctx, i: PlanProgress| async move { progress(&c, i).await },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_week_starts_on_the_monday_where_the_person_is() {
        // Sunday 22:00 in London is Monday morning in Nagpur.
        let at = DateTime::parse_from_rfc3339("2026-03-29T22:00:00Z").expect("time").timestamp_millis();
        assert_eq!(monday(today(chrono_tz::Asia::Kolkata, at)).to_string(), "2026-03-30");
        assert_eq!(monday(today(chrono_tz::Europe::London, at)).to_string(), "2026-03-23");
    }
}
