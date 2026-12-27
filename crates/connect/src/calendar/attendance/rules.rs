use super::{
    changed, notify,
    source::{self, Entry},
};
use crate::content_hash;
use chausar_kernel::{
    Ctx, Error, Result, new_id,
    rusqlite::{Connection as Db, OptionalExtension, params},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum Scope {
    Event,
    Series,
    Calendar,
}

impl Scope {
    fn as_str(self) -> &'static str {
        match self {
            Self::Event => "event",
            Self::Series => "series",
            Self::Calendar => "calendar",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum Choice {
    Inherit,
    Attend,
    Skip,
}

#[derive(Serialize)]
pub(super) struct Rule {
    pub choice: Choice,
    pub revision: String,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Choices {
    event: Choice,
    series: Choice,
    calendar: Choice,
    pub effective: Choice,
    from: Option<Scope>,
    pub seen: String,
}

fn get(db: &Db, ws: &str, cal: &str, scope: Scope, target: &str) -> Result<Option<Rule>> {
    Ok(db
        .query_row(
            "SELECT choice,revision FROM cal_attendance_rules
              WHERE workspace_id=? AND calendar_id=? AND scope=? AND target=?",
            params![ws, cal, scope.as_str(), target],
            |r| Ok(Rule { choice: chausar_kernel::db::enum_col(r, "choice")?, revision: r.get(1)? }),
        )
        .optional()?)
}

fn rules(db: &Db, ws: &str, cal: &str, entry: Option<&Entry>) -> Result<[Option<Rule>; 3]> {
    let exact = entry.map(|e| get(db, ws, cal, Scope::Event, &e.event.id)).transpose()?.flatten();
    let series = entry
        .and_then(|e| e.series.as_deref())
        .map(|id| get(db, ws, cal, Scope::Series, id))
        .transpose()?
        .flatten();
    Ok([exact, series, get(db, ws, cal, Scope::Calendar, "")?])
}

pub(super) fn effective(db: &Db, ws: &str, entry: &Entry) -> Result<Option<Rule>> {
    Ok(rules(db, ws, &entry.event.calendar_id, Some(entry))?.into_iter().flatten().next())
}

pub(super) fn choices(db: &Db, ws: &str, cal: &str, entry: Option<&Entry>) -> Result<Choices> {
    let (calendar, connection) = source::connected(db, ws, cal)?;
    if entry.is_some_and(|e| e.event.calendar_id != cal || e.event.external_id.is_none()) {
        return Err(changed());
    }
    let configured = rules(db, ws, cal, entry)?;
    let choice = |n: usize| configured[n].as_ref().map_or(Choice::Inherit, |r| r.choice);
    let selected = configured.iter().position(Option::is_some);
    Ok(Choices {
        event: choice(0),
        series: choice(1),
        calendar: choice(2),
        effective: selected.map_or(Choice::Inherit, choice),
        from: selected.map(|n| [Scope::Event, Scope::Series, Scope::Calendar][n]),
        seen: content_hash(&json!([
            ws,
            calendar.id,
            connection.account,
            connection.config,
            entry.map(|e| (&e.event.id, &e.series)),
            configured
        ])),
    })
}

#[derive(Deserialize, JsonSchema)]
pub(super) struct SetRule {
    pub calendar_id: String,
    pub event_id: Option<String>,
    pub scope: Scope,
    pub choice: Choice,
    pub seen: String,
}

pub(super) fn save(c: &Ctx, i: SetRule) -> Result<Choices> {
    let ws = crate::meetings::owner(c)?;
    c.write(|tx| {
        let entry = i.event_id.as_deref().map(|id| Entry::read(tx, ws, id)).transpose()?;
        if choices(tx, ws, &i.calendar_id, entry.as_ref())?.seen != i.seen {
            return Err(changed());
        }
        let target = match i.scope {
            Scope::Calendar => Some(""),
            Scope::Event => entry.as_ref().map(|e| e.event.id.as_str()),
            Scope::Series => entry.as_ref().and_then(|e| e.series.as_deref()),
        }
        .ok_or_else(|| Error::invalid("Choose a calendar event that has the selected scope."))?;
        let current = get(tx, ws, &i.calendar_id, i.scope, target)?;
        if current.as_ref().map_or(Choice::Inherit, |r| r.choice) != i.choice {
            if i.choice == Choice::Inherit {
                tx.execute(
                    "DELETE FROM cal_attendance_rules WHERE workspace_id=? AND calendar_id=? AND scope=? AND target=?",
                    params![ws, i.calendar_id, i.scope.as_str(), target],
                )?;
            } else {
                let choice = if i.choice == Choice::Attend { "attend" } else { "skip" };
                tx.execute(
                    "INSERT INTO cal_attendance_rules(workspace_id,calendar_id,scope,target,choice,revision)
                     VALUES(?,?,?,?,?,?) ON CONFLICT DO UPDATE SET choice=excluded.choice,revision=excluded.revision",
                    params![ws, i.calendar_id, i.scope.as_str(), target, choice, new_id("at_rule")],
                )?;
            }
            let mut q = tx.prepare(
                "SELECT e.id,g.rule_revision FROM cal_attendance_grants g JOIN cal_events e ON g.event_id=e.id
                 WHERE g.workspace_id=? AND e.calendar_id=? AND g.finding IS NULL",
            )?;
            let pending = q.query_map(params![ws, i.calendar_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
            for (id, revision) in pending {
                let entry = Entry::read(tx, ws, &id)?;
                if effective(tx, ws, &entry)?.is_none_or(|r| r.revision != revision) {
                    tx.execute("UPDATE cal_attendance_grants SET finding='revoked' WHERE event_id=?", [&id])?;
                }
            }
            notify(tx, ws, &i.calendar_id)?;
        }
        choices(tx, ws, &i.calendar_id, entry.as_ref())
    })
}
