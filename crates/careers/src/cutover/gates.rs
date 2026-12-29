//! What each step of the move rests on. Everything here is worked out again when the owner decides.

use super::{ALERT, Cutover, Decide, agreed, back};
use crate::db::{all, count, need, opt, strings};
use crate::import::{self, Old, OldFile};
use crate::machines::*;
use crate::{messages, out, shadow, text, time};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Ctx, DAY, Error, Ms, Result, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;

/// Days side by side without a difference before anybody is moved.
const DAYS: u32 = 7;
/// How long the old service is kept, and going back stays possible.
const KEEP: Ms = 30 * DAY;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Check {
    pub what: String,
    pub ok: bool,
    pub detail: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Ask {
    pub code: String,
    /// A sentence only a person can stand behind.
    pub text: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Gate {
    pub checks: Vec<Check>,
    pub confirm: Vec<Ask>,
    /// Fingerprints of the copies this step was shown.
    #[serde(skip)]
    pub(super) files: Vec<OldFile>,
}
impl Gate {
    pub(super) fn check(&mut self, what: &str, ok: bool, detail: impl Into<Option<String>>) {
        self.checks.push(Check { what: what.into(), ok, detail: detail.into() });
    }
    /// Nothing may be on the list.
    pub(super) fn none(&mut self, what: &str, found: &[String]) {
        let shown = found.iter().take(20).cloned().collect::<Vec<_>>().join(", ");
        self.check(what, found.is_empty(), (!found.is_empty()).then_some(shown));
    }
    pub(super) fn ask(&mut self, code: impl Into<String>, text: impl Into<String>) {
        self.confirm.push(Ask { code: code.into(), text: text.into() });
    }
    pub(super) fn open(&mut self, what: &str, folder: Option<&str>) -> Option<Old> {
        let Some(f) = folder else {
            self.check(what, false, "Name the folder.".to_string());
            return None;
        };
        match Old::open(f) {
            Ok(o) => Some(o),
            Err(e) => {
                self.check(
                    what,
                    false,
                    [Some(e.message), e.recovery].into_iter().flatten().collect::<Vec<_>>().join(" "),
                );
                None
            }
        }
    }
}

/// The order in which the old service is stopped. Whatever decides goes first, whatever only
/// listens goes last, so nothing is half done when the next part stops.
const PARTS: &[(&str, &str)] = &[
    ("stopped:bots", "I stopped the old service's bots."),
    ("stopped:flow", "Then I stopped its timer."),
    ("stopped:sender", "Then I stopped its email sender."),
    ("stopped:whatsapp", "Then I stopped its WhatsApp part."),
    ("stopped:pages", "Then I made its candidate pages read-only."),
];

pub async fn look(c: &Ctx, x: &Cutover, i: &Decide) -> Result<Gate> {
    let ws = c.workspace()?.to_string();
    let mut g = Gate::default();
    // After a copy was put back, no step is taken on what the copy says until the owner has answered.
    if c.read(|db| super::copy::unsettled(db, &ws))? {
        g.check(
            "the data was not put back from a copy since the last step, or you said which service is at work",
            false,
            Some(super::copy::ASK.to_string()),
        );
        return Ok(g);
    }
    match x.state {
        CutoverState::Planned => side_by_side(c, x, &ws, &mut g)?,
        CutoverState::Frozen => copies(x, i, &mut g)?,
        CutoverState::BackedUp => brought_in(c, x, i, &ws, &mut g)?,
        CutoverState::Imported => safe(c, x, &ws, &mut g).await?,
        CutoverState::Verified => {
            g.ask("keys", "New keys are in place here, and the old service's keys no longer work.");
            g.ask("links", "The old service's candidate page links no longer open.");
            g.ask("receivers", "Incoming messages and emails no longer go to the old service, and reach Chausar. There was never a moment with two receivers.");
        }
        CutoverState::Rotated => {
            g.ask("templates", "Every WhatsApp message template is approved, with the right category.")
        }
        CutoverState::TemplatesChecked => {
            let ok = c.read(|db| {
                opt(db, "SELECT 1 FROM careers_flags WHERE workspace_id=? AND kind=? AND key LIKE ? AND decision IS NOT NULL AND (decided_by='owner' OR decided_by LIKE 'person:%')", [&ws, ALERT, &format!("%{}:%", x.id)], |_| Ok(()))
            })?;
            g.check("a test question reached you and was answered", ok.is_some(), None);
        }
        CutoverState::AlertsTested => {
            let terms = need(c, "careers.terms", "Commercial terms", json!({})).await?;
            let said: Vec<String> = terms
                .as_array()
                .into_iter()
                .flatten()
                .map(|t| {
                    let name = t["term"].as_str().unwrap_or_default().replace('_', " ");
                    match t["sentence"].as_str().filter(|_| t["is_set"] == true) {
                        Some(s) => format!("{name}: \"{s}\""),
                        None => format!("{name}: not decided, so it is never stated"),
                    }
                })
                .collect();
            g.ask(
                format!("terms:{}", &text::sha(&terms.to_string())[..16]),
                format!("These are the terms. {}.", said.join(". ")),
            );
        }
        CutoverState::TermsConfirmed => still_stopped(c, x, i, &ws, &mut g).await?,
        CutoverState::Enabling => {
            g.none("everybody who takes part is turned on here", &x.still_to_enable);
            let h = need(c, "outreach.health", "Outreach", json!({})).await?;
            g.check(
                "sending is switched on",
                h["breaker"]["state"] == "closed",
                h["breaker"]["reason"].as_str().map(String::from),
            );
        }
        CutoverState::Live => {
            let since = agreed(x, CutoverState::Enabling).unwrap_or(x.updated_at);
            g.check("the old service was kept for 30 days", c.k.now() >= since + KEEP, None);
            g.ask("archive", "The old service's data can be archived. There is no going back after this.");
        }
        CutoverState::RollingBack => back::loaded(c, x, i, &ws, &mut g).await?,
        CutoverState::RolledBack | CutoverState::Finished => {
            return Err(Error::conflict("This move is over."));
        }
    }
    Ok(g)
}

fn side_by_side(c: &Ctx, x: &Cutover, ws: &str, g: &mut Gate) -> Result<()> {
    let (s, zone) = c.read(|db| {
        Ok((shadow::get(db, ws, x.shadow_id.as_deref().unwrap_or_default())?, crate::flags::zone(db, ws)?))
    })?;
    let now = c.k.now();
    let last = s.days.first().map(|d| d.day.clone()).unwrap_or_default();
    g.check("Chausar runs beside the old service", s.state == ShadowState::Running, None);
    g.check("seven good days in a row", s.clean_in_a_row >= DAYS, format!("{} so far", s.clean_in_a_row));
    g.check(
        "the last of them is today or yesterday",
        [now, now - DAY].iter().any(|d| time::day(*d, &zone) == last),
        (!last.is_empty()).then_some(last),
    );
    let open: BTreeSet<&String> = s.days.iter().take(DAYS as usize).flat_map(|d| &d.not_compared).collect();
    for what in open {
        g.ask(
            format!("accept:{what}"),
            format!("Nobody compared this: {what}. I looked at it myself and go ahead."),
        );
    }
    for (code, says) in PARTS {
        g.ask(*code, *says);
    }
    Ok(())
}

/// Anything the old service wrote down carries its time in one of these.
const TIMES: &[(&str, &str)] = &[
    ("case.stage_events", "at"),
    ("case.members", "updated_at"),
    ("case.flags", "created_at"),
    ("case.tasks", "created_at"),
    ("outbox.drafts", "updated_at"),
    ("outbox.drafts", "sent_at"),
    ("outbox.events", "at"),
    ("outbox.replies", "created_at"),
    ("wa.messages", "at"),
    ("pages.actions", "at"),
];
fn copies(x: &Cutover, i: &Decide, g: &mut Gate) -> Result<()> {
    let Some(old) = g.open("copies of all seven databases", i.folder.as_deref()) else { return Ok(()) };
    g.check("copies of all seven databases", true, None);
    let stop = agreed(x, CutoverState::Planned).unwrap_or(x.created_at);
    let mut late = vec![];
    for (t, k) in TIMES {
        if old.has(t) && old.rows(t)?.iter().any(|r| r.at(k).is_some_and(|a| a > stop)) {
            late.push(t.to_string());
        }
    }
    g.none("the old service did nothing after it was stopped", &late);
    g.files = old.files;
    Ok(())
}

fn brought_in(c: &Ctx, x: &Cutover, i: &Decide, ws: &str, g: &mut Gate) -> Result<()> {
    let Some(old) = g.open("the copies are still there", x.folder.as_deref()) else { return Ok(()) };
    g.check("the copies are the ones you made", old.files == x.files, None);
    let id = match &i.import_id {
        Some(id) => Some(id.clone()),
        None => c.read(|db| newest(db, ws))?,
    };
    let imp = id.map(|id| c.read(|db| import::get(db, ws, &id))).transpose()?;
    let found = imp.as_ref().map(|m| m.options.found_sent.clone()).unwrap_or_default();
    let done = imp.as_ref().filter(|m| m.state == ImportState::Done && m.files == x.files);
    let newest = c.read(|db| newest(db, ws))?;
    g.check(
        "exactly these copies were brought in, and nothing after them",
        done.is_some_and(|m| newest.as_ref() == Some(&m.id)),
        None,
    );
    let Some(r) = done.and_then(|m| m.report.as_ref()) else { return Ok(()) };
    g.none(
        "every row is accounted for",
        &r.tables.iter().filter(|t| !t.matches).map(|t| t.table.clone()).collect::<Vec<_>>(),
    );
    g.check(
        "everybody on the do-not-contact list is blocked here",
        r.safety.blocks == r.safety.blocks_checked,
        format!("{} of {}", r.safety.blocks_checked, r.safety.blocks),
    );
    g.none(
        "every email the old service sent is counted here",
        &c.read(|db| import::uncounted(db, ws, &old, &found))?,
    );
    // It writes an email down as sent only after it has gone, so one it was busy with looks unsent.
    let waiting: Vec<String> = old
        .rows("outbox.drafts")?
        .iter()
        .filter(|o| o.say("status") == "approved")
        .map(|o| o.key.clone())
        .collect();
    if !waiting.is_empty() {
        let hit: Vec<&str> = waiting.iter().filter(|w| found.contains(w)).map(String::as_str).collect();
        let hit = if hit.is_empty() { "none of them".into() } else { format!("only {}", hit.join(", ")) };
        g.ask(format!("waiting:{}", &text::sha(&format!("{waiting:?}{hit}"))[..16]), format!("These emails were approved and waiting when the old service stopped: {}. I looked for each in the Sent folder it goes out from, and found {hit}.", waiting.join(", ")));
    }
    Ok(())
}
pub(super) fn newest(db: &chausar_kernel::rusqlite::Connection, ws: &str) -> Result<Option<String>> {
    opt(
        db,
        "SELECT id FROM careers_imports WHERE workspace_id=? AND state IN ('done','running') ORDER BY created_at DESC, id DESC LIMIT 1",
        [ws],
        |r| r.get(0),
    )
}

async fn safe(c: &Ctx, x: &Cutover, ws: &str, g: &mut Gate) -> Result<()> {
    let h = need(c, "outreach.health", "Outreach", json!({})).await?;
    g.check("sending is off", h["breaker"]["state"] == "open", None);
    g.none("nothing has left Chausar", &c.read(|db| shadow::left(db, ws, x.created_at))?);
    let waiting: Vec<String> = c.read(|db| out::waiting(db, ws))?.into_iter().map(|a| a.id).collect();
    g.none("no request from before waits for a yes", &waiting);
    let stopped = c.read(|db| all(db, "SELECT id, state FROM careers_candidates WHERE workspace_id=? AND opted_out_at IS NOT NULL AND name!='Erased'", [ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))))?;
    let mut open = vec![];
    let sys = c.clone().with_actor(Actor::system("careers"));
    for (id, state) in &stopped {
        let who = c.read(|db| crate::candidates::get(db, id))?;
        if state != "closed" || messages::consented(&sys, &who, "service").await?.0 {
            open.push(who.reference);
        }
    }
    g.none("nobody who asked to stop can be written to", &open);
    let unknown = c.read(|db| strings(db, &format!("SELECT ref FROM careers_candidates WHERE employer_none_at IS NULL AND id NOT IN (SELECT candidate_id FROM careers_employers) AND id IN ({})", super::ACTIVE), [ws]))?;
    g.check(
        "nobody is written for while we do not know where they work",
        true,
        (!unknown.is_empty()).then(|| format!("Held back until they answer: {}", unknown.join(", "))),
    );
    let stamp = c.read(|db| {
        count(
            db,
            "SELECT count(*) FROM careers_import_rows WHERE workspace_id=? AND source='case.policy'",
            [ws],
        )
    })?;
    g.check("the old service's rules came over with their version", stamp > 0, None);
    Ok(())
}

async fn still_stopped(c: &Ctx, x: &Cutover, i: &Decide, ws: &str, g: &mut Gate) -> Result<()> {
    let h = need(c, "outreach.health", "Outreach", json!({})).await?;
    g.check("sending is off", h["breaker"]["state"] == "open", None);
    g.none("nothing has left Chausar", &c.read(|db| shadow::left(db, ws, x.created_at))?);
    let Some(now) = g.open("a second set of copies, made just now", i.folder.as_deref()) else {
        return Ok(());
    };
    let Some(then) = g.open("the first copies are still there", x.folder.as_deref()) else { return Ok(()) };
    let real = |f: &Option<String>| f.as_ref().and_then(|f| std::fs::canonicalize(f).ok());
    g.check("a second set of copies, made just now", real(&i.folder) != real(&x.folder), None);
    g.check("the first copies are the ones you made", then.files == x.files, None);
    g.none("the old service has done nothing since it was copied", &now.differs(&then)?);
    g.ask(
        "copied_now",
        "I made the second copies just now, and the old service has been stopped the whole time.",
    );
    Ok(())
}

/// What taking the step writes down, together with the step itself.
pub fn settle(tx: &Tx, ws: &str, x: &Cutover, i: &Decide, g: &Gate) -> Result<()> {
    match x.state {
        CutoverState::Planned => {
            let s = x.shadow_id.as_deref().unwrap_or_default();
            tx.advance::<ShadowMachine>(s, ShadowEvent::Stop, Some("the old service was stopped"))?;
            tx.execute(
                "UPDATE careers_shadows SET stopped_why='the old service was stopped' WHERE id=?",
                [s],
            )?;
        }
        CutoverState::Frozen => {
            tx.execute(
                "UPDATE careers_cutovers SET folder=?, files=? WHERE id=?",
                params![i.folder, serde_json::to_string(&g.files)?, x.id],
            )?;
        }
        CutoverState::BackedUp => {
            tx.execute("UPDATE careers_cutovers SET import_id=? WHERE id=?", params![newest(tx, ws)?, x.id])?;
        }
        CutoverState::TermsConfirmed => {
            // From here old records are stale, so none may be on their way in.
            if newest(tx, ws)? != x.import_id {
                return Err(Error::conflict("Records were brought in since they were checked.")
                    .recovery("Go back and begin the move again."));
            }
            // Left from an earlier try, these would open the door for people nobody has named now.
            tx.execute("DELETE FROM careers_enabled WHERE workspace_id=?", [ws])?;
        }
        _ => {}
    }
    Ok(())
}
