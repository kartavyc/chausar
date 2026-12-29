//! Running beside the old service, to see whether both come to the same answers before anybody is
//! moved.
//!
//! Nothing can leave while this runs, whatever any setting says: `out::shut` refuses every message,
//! booking and application for everyone, the clock does not act on anybody, and outreach is held and
//! held again if somebody switches it on. Each day the owner brings in fresh copies and compares. The
//! comparison reads the copies and this module's records, and writes only its own report. Reports
//! hold references from the old service and never names or words.

mod compare;
mod lists;

pub use compare::{Line, Verdict, left};

use crate::db::{all, opt};
use crate::machines::*;
use crate::{flags, heard, import, out, time};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    ById, Code, Ctx, DAY, Empty, Error, MINUTE, Ms, NewEvent, Op, Result, Setup, enum_col, json_col, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Day {
    pub day: String,
    /// Everything that could be compared and has to match did.
    pub clean: bool,
    /// Things that have to match and could not be looked at. Going ahead without them is the owner's
    /// decision, by name.
    pub not_compared: Vec<String>,
    pub lines: Vec<Line>,
    pub import_id: String,
    pub at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Shadow {
    pub id: String,
    pub state: ShadowState,
    pub explain: String,
    pub stopped_why: Option<String>,
    /// Newest first.
    pub days: Vec<Day>,
    /// Clean days in a row, up to the newest one.
    pub clean_in_a_row: u32,
    pub created_at: Ms,
}
/// What a day's report keeps, next to its columns.
#[derive(Serialize, Deserialize)]
struct Kept {
    lines: Vec<Line>,
    import_id: String,
    taken_at: Ms,
}
fn day_row(r: &Row) -> rusqlite::Result<(Day, Ms)> {
    let k: Kept = json_col(r, "report")?;
    let not_compared = k
        .lines
        .iter()
        .filter(|l| l.must && l.verdict == Verdict::NotCompared)
        .map(|l| l.what.clone())
        .collect();
    let d = Day {
        day: r.get("day")?,
        clean: r.get("clean")?,
        not_compared,
        lines: k.lines,
        import_id: k.import_id,
        at: r.get("at")?,
    };
    Ok((d, k.taken_at))
}
fn days(c: &Connection, ws: &str, id: &str) -> Result<Vec<(Day, Ms)>> {
    all(
        c,
        "SELECT * FROM careers_shadow_days WHERE workspace_id=? AND shadow_id=? ORDER BY day DESC",
        [ws, id],
        day_row,
    )
}
/// Clean days that follow each other without a gap, counted back from the newest.
fn in_a_row(days: &[Day]) -> u32 {
    let mut n = 0;
    let mut last: Option<chrono::NaiveDate> = None;
    for d in days {
        let Ok(date) = d.day.parse::<chrono::NaiveDate>() else { break };
        if !d.clean || last.is_some_and(|l| l.pred_opt() != Some(date)) {
            break;
        }
        (n, last) = (n + 1, Some(date));
    }
    n
}
pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Shadow> {
    let days: Vec<Day> = days(c, ws, id)?.into_iter().map(|d| d.0).collect();
    opt(c, "SELECT * FROM careers_shadows WHERE workspace_id=? AND id=?", [ws, id], |r| {
        let state: ShadowState = enum_col(r, "state")?;
        Ok(Shadow {
            id: r.get("id")?,
            state,
            explain: <ShadowMachine as chausar_kernel::Machine>::explain(state).into(),
            stopped_why: r.get("stopped_why")?,
            clean_in_a_row: in_a_row(&days),
            days,
            created_at: r.get("created_at")?,
        })
    })?
    .ok_or_else(|| Error::not_found("comparison", id))
}
pub fn newest(c: &Connection, ws: &str) -> Result<Option<Shadow>> {
    let id: Option<String> = opt(
        c,
        "SELECT id FROM careers_shadows WHERE workspace_id=? ORDER BY created_at DESC, id DESC LIMIT 1",
        [ws],
        |r| r.get(0),
    )?;
    id.map(|id| get(c, ws, &id)).transpose()
}

async fn start(c: &Ctx) -> Result<Shadow> {
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        if let Some((_, s)) = out::moving(db, &ws)?.filter(|m| m.1 != "rolled_back") {
            return Err(Error::conflict("Moving over has already begun.")
                .recovery("Running side by side comes before it.")
                .detail(s));
        }
        opt(
            db,
            "SELECT id FROM careers_imports WHERE workspace_id=? AND state='done' LIMIT 1",
            [&ws],
            |_| Ok(()),
        )?
        .ok_or_else(|| {
            Error::new(Code::Missing, "There is nothing to compare yet.")
                .recovery("Bring in a first copy of the old service's records.")
        })
    })?;
    let s = c.write(|tx| {
        if opt(tx, "SELECT 1 FROM careers_shadows WHERE workspace_id=? AND state='running'", [&ws], |_| Ok(()))?
            .is_some()
        {
            return Err(Error::conflict("Chausar is already running beside the old service."));
        }
        let id = new_id("shd");
        tx.execute(
            "INSERT INTO careers_shadows(id,workspace_id,state,created_at,updated_at) VALUES(?,?,'running',?,?)",
            params![id, ws, tx.now, tx.now],
        )?;
        tx.emit(NewEvent::new(&ws, "careers_shadows", "created", &id, json!({})))?;
        get(tx, &ws, &id)
    })?;
    // The door is shut from that moment. Now whatever was already on its way.
    out::settle_down(c, "Sending is off while Chausar runs beside the old service.").await?;
    Ok(s)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Compare {
    pub id: String,
    /// The import of the day's copies. The copies have to be where they were.
    pub import_id: String,
    /// When the copies were made, if that was well before they were checked.
    pub taken_at: Option<Ms>,
}
async fn compare(c: &Ctx, i: Compare) -> Result<Day> {
    let ws = c.workspace()?.to_string();
    let (s, imp, before, zone) = c.read(|db| {
        let s = get(db, &ws, &i.id)?;
        if opt(
            db,
            "SELECT 1 FROM careers_imports WHERE workspace_id=? AND id=?",
            [&ws, &i.import_id],
            |_| Ok(()),
        )?
        .is_none()
        {
            return Err(Error::not_found("import", &i.import_id));
        }
        Ok((s, import::get(db, &i.import_id)?, days(db, &ws, &i.id)?, flags::zone(db, &ws)?))
    })?;
    if s.state != ShadowState::Running {
        return Err(Error::conflict("This comparison is over."));
    }
    if imp.state != ImportState::Done {
        return Err(Error::conflict("Those copies have not been brought in."));
    }
    let newest: Option<String> = c.read(|db| {
        opt(db, "SELECT id FROM careers_imports WHERE workspace_id=? AND state='done' ORDER BY created_at DESC, id DESC LIMIT 1", [&ws], |r| r.get(0))
    })?;
    if newest.as_ref() != Some(&imp.id) {
        return Err(Error::conflict("There is a newer import.").recovery("Compare that one."));
    }
    let old = import::Old::open(&imp.folder)?;
    if old.files != imp.files {
        return Err(Error::conflict("The copies have changed since they were brought in.")
            .recovery("Make new ones, and bring them in first."));
    }
    let now = c.k.now();
    let taken = i.taken_at.unwrap_or(imp.created_at);
    let today = time::day(now, &zone);
    // The same day looked at again covers the same time.
    let last = before.iter().find(|d| d.0.day != today);
    let since = last.map_or(s.created_at, |d| d.1);
    if taken > now + MINUTE || taken < since || now - taken > DAY {
        return Err(Error::invalid("These copies are not from today.").recovery("Make new ones."));
    }
    let stale = match last {
        Some((d, _)) => c.read(|db| Ok(import::get(db, &d.import_id)?.files == imp.files))?,
        None => false,
    };
    let look = compare::Look {
        ws: &ws,
        old: &old,
        found: &imp.options.found_sent,
        zone: &zone,
        started: s.created_at,
        since,
        at: taken,
    };
    let mut lines = vec![compare::fresh(&look, stale)?, compare::held(c, &look).await?];
    lines.extend(c.read(|db| compare::records(db, &look))?);
    lines.extend(c.read(|db| Ok(vec![lists::jobs(db, &look)?, lists::shortlists(db, &look)?]))?);
    lines.push(compare::kinds(c, &look, &imp.folder).await?);
    lines.push(compare::refusals(c, &look).await?);
    lines.extend(compare::left_to_people());
    let clean = !lines.iter().any(|l| l.must && l.verdict == Verdict::Different);
    let kept = serde_json::to_string(&Kept { lines, import_id: imp.id.clone(), taken_at: taken })?;
    c.write(|tx| {
        if opt(tx, "SELECT 1 FROM careers_shadows WHERE workspace_id=? AND id=? AND state='running'", [&ws, &s.id], |_| Ok(()))?.is_none() {
            return Err(Error::conflict("This comparison is over."));
        }
        // A day that went wrong stays a day that went wrong, however often it is looked at.
        tx.execute(
            "INSERT INTO careers_shadow_days(shadow_id,day,workspace_id,clean,report,at) VALUES(?,?,?,?,?,?) ON CONFLICT DO UPDATE SET clean=min(clean,excluded.clean), report=excluded.report, at=excluded.at",
            params![s.id, today, ws, clean, kept, tx.now],
        )?;
        tx.emit(NewEvent::new(&ws, "careers_shadows", "compared", &s.id, json!({"day": today, "clean": clean})))?;
        Ok(())
    })?;
    c.read(|db| {
        days(db, &ws, &s.id)?
            .into_iter()
            .map(|d| d.0)
            .find(|d| d.day == today)
            .ok_or_else(|| Error::internal("the report was not kept"))
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Stop {
    pub id: String,
    pub why: String,
}
pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.shadow_start", "Run beside the old service")
            .describe("Compares both every day. Nothing can be sent, booked or applied for while this runs.")
            .ui_only(),
        |c: Ctx, _: Empty| async move {
            heard::owner_only(&c, "run Chausar beside the old service")?;
            start(&c).await
        },
    );
    s.ops.add(
        Op::write("careers.shadow_compare", "Compare today's records with the old service")
            .describe("Reads copies that were brought in today and says where the two would have differed. An inbound.jsonl next to them, one message a line with gmail_id, from, subject, headers and text, lets replies be read as well.")
            .ui_only()
            .timeout(600),
        |c: Ctx, i: Compare| async move {
            heard::owner_only(&c, "compare the two")?;
            compare(&c, i).await
        },
    );
    s.ops.add(
        Op::write("careers.shadow_stop", "Stop running beside the old service")
            .describe("Ends the comparison. Sending stays off until moving over is finished.")
            .ui_only(),
        |c: Ctx, i: Stop| async move {
            heard::owner_only(&c, "stop running side by side")?;
            let ws = c.workspace()?;
            c.write(|tx| {
                get(tx, ws, &i.id)?;
                tx.advance::<ShadowMachine>(&i.id, ShadowEvent::Stop, Some(&i.why))?;
                tx.execute(
                    "UPDATE careers_shadows SET stopped_why=? WHERE workspace_id=? AND id=?",
                    params![i.why, ws, i.id],
                )?;
                get(tx, ws, &i.id)
            })
        },
    );
    s.ops.add(Op::read("careers.shadow", "See how the two compare"), |c: Ctx, i: ById| async move {
        c.read(|db| get(db, c.workspace()?, &i.id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_gap_or_a_bad_day_starts_the_count_again() {
        let d = |day: &str, clean| Day {
            day: day.into(),
            clean,
            not_compared: vec![],
            lines: vec![],
            import_id: String::new(),
            at: 0,
        };
        assert_eq!(in_a_row(&[]), 0);
        assert_eq!(in_a_row(&[d("2026-03-01", true), d("2026-02-28", true), d("2026-02-27", false)]), 2);
        assert_eq!(in_a_row(&[d("2026-03-03", true), d("2026-03-01", true)]), 1);
        assert_eq!(in_a_row(&[d("2026-03-03", false), d("2026-03-02", true)]), 0);
    }
}
