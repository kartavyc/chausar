//! The comparisons. Each one works out what Chausar would have done from the old service's own
//! records, with the same code that runs when it is in charge, and holds that against what the old
//! service did.

use crate::db::{need, opt, strings};
use crate::import::{self, Old, OldRow, work};
use crate::machines::*;
use crate::{approach, guard, old_mail, stages, text, time};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, Ctx, MINUTE, Machine, Ms, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The old service's timer runs every half hour, so what falls due is acted on up to this much later.
const TICK: Ms = 35 * MINUTE;
const SHOWN: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Same,
    Different,
    NotCompared,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Line {
    pub what: String,
    pub verdict: Verdict,
    /// A difference here has to be gone before anybody is moved.
    pub must: bool,
    pub looked_at: u64,
    /// References only, up to 50.
    pub differences: Vec<String>,
    pub note: Option<String>,
}
fn line(what: &str, looked_at: usize, mut differences: Vec<String>) -> Line {
    let verdict = if differences.is_empty() { Verdict::Same } else { Verdict::Different };
    let more = differences.len().saturating_sub(SHOWN);
    differences.truncate(SHOWN);
    Line {
        what: what.into(),
        verdict,
        must: true,
        looked_at: looked_at as u64,
        differences,
        note: (more > 0).then(|| format!("And {more} more.")),
    }
}
/// A comparison that a difference does not hold the move for.
pub(super) fn counted(what: &str, must: bool, looked_at: usize, differences: Vec<String>) -> Line {
    Line { must, ..line(what, looked_at, differences) }
}
fn blind(what: &str, must: bool, why: &str) -> Line {
    Line { verdict: Verdict::NotCompared, must, note: Some(why.into()), ..line(what, 0, vec![]) }
}

pub struct Look<'a> {
    pub ws: &'a str,
    pub old: &'a Old,
    /// Emails somebody found in a Sent folder.
    pub found: &'a [String],
    pub zone: &'a str,
    /// When running side by side began.
    pub started: Ms,
    /// Up to when the last comparison looked.
    pub since: Ms,
    /// When the copies were made.
    pub at: Ms,
}
impl Look<'_> {
    fn lately(&self, at: Option<Ms>) -> bool {
        at.is_some_and(|a| a > self.since)
    }
    pub(super) fn candidate(&self, c: &Connection, who: &str) -> Result<Option<String>> {
        Ok(strings(
            c,
            "SELECT c.id FROM careers_import_rows i JOIN careers_candidates c ON c.id=i.entity_id WHERE i.workspace_id=? AND i.source='case.members' AND i.key=? AND c.name!='Erased'",
            [self.ws, who],
        )?
        .pop())
    }
}

/// Copies nobody refreshed would agree with themselves for ever.
pub fn fresh(l: &Look, stale: bool) -> Result<Line> {
    let mut d = vec![];
    if stale {
        d.push("the copies are the ones compared last time".into());
    }
    let late = |r: &OldRow, k: &str| r.at(k).is_some_and(|a| a > l.at + 5 * MINUTE);
    for (t, k) in
        [("case.stage_events", "at"), ("outbox.drafts", "updated_at"), ("outbox.replies", "created_at")]
    {
        if l.old.rows(t)?.iter().any(|r| late(r, k)) {
            d.push(format!("{t} has entries from after the copies were made, so a clock is wrong"));
        }
    }
    Ok(line("copies are from today", 1, d))
}
/// What left from here since then. Found differently from how it is prevented.
pub fn left(db: &Connection, ws: &str, since: Ms) -> Result<Vec<String>> {
    let mut d = vec![];
    for (what, sql) in [
        (
            "messages or applications went out",
            "SELECT count(*) FROM receipts WHERE workspace_id=?1 AND updated_at>=?2 AND (tool LIKE 'inbox.%' OR tool LIKE 'outreach.%' OR tool LIKE 'careers.%' OR tool LIKE 'calendar.%' OR key LIKE 'inbox:%')",
        ),
        (
            "emails were sent for candidates",
            "SELECT count(*) FROM careers_sends WHERE workspace_id=?1 AND origin='chausar' AND sent_at>=?2",
        ),
        (
            "applications were sent",
            "SELECT count(*) FROM careers_applications WHERE workspace_id=?1 AND submitted_at>=?2",
        ),
    ] {
        let n = crate::db::count(db, sql, params![ws, since])?;
        if n > 0 {
            d.push(format!("{n} {what}"));
        }
    }
    Ok(d)
}
pub async fn held(c: &Ctx, l: &Look<'_>) -> Result<Line> {
    let mut d = c.read(|db| left(db, l.ws, l.started))?;
    let h = need(c, "outreach.health", "Outreach", json!({})).await?;
    if h["breaker"]["state"] != "open" {
        d.push("sending was switched on".into());
        need(
            c,
            "outreach.hold_all",
            "Outreach",
            json!({"reason": "Sending is off while Chausar runs beside the old service."}),
        )
        .await?;
    }
    Ok(line("nothing left Chausar", 1, d))
}

pub fn records(c: &Connection, l: &Look) -> Result<Vec<Line>> {
    Ok(vec![
        line("every email the old service sent is counted here", l.old.rows("outbox.drafts")?.len(), {
            let gone = import::uncounted(c, l.ws, l.old, l.found)?;
            gone.into_iter().map(|k| format!("email {k}")).collect()
        }),
        steps(c, l)?,
        deadlines(c, l)?,
        answer_times(l)?,
        follow_ups(c, l)?,
        whose(c, l)?,
        prints(l)?,
    ])
}

/// The step here that says the same as a line in the old service's history.
fn event(reason: &str, to: &str) -> Option<StageEvent> {
    use StageEvent as E;
    Some(match reason {
        _ if to == "closed" => E::Close,
        "member said YES" => E::OptIn,
        "member confirmed the profile card" => E::ConfirmProfile,
        "member asked for others" => E::Refine,
        "all approved targets drafted" => E::Draft,
        "all drafts reviewed" => E::Ready,
        "email sent" => E::Send,
        "a recipient replied" => E::Reply,
        "recipient interested" => E::Interview,
        "every draft answered" if to == "sent" => E::Send,
        r if r.ends_with("targets proposed") => E::Propose,
        r if r.starts_with("member approved") => E::Choose,
        r if r.starts_with("reply was") => E::CarryOn,
        _ => return None,
    })
}
/// One step. Here an email that goes out has first been shown to them, and the old service leaves
/// that out of its history for the last of several.
fn take(s: Stage, e: StageEvent) -> Option<Stage> {
    StageMachine::next(s, e).or_else(|| {
        let shown = StageMachine::next(s, StageEvent::Ready).filter(|_| e == StageEvent::Send)?;
        StageMachine::next(shown, e)
    })
}
/// Their history since the last look, taken through the steps allowed here.
fn steps(c: &Connection, l: &Look) -> Result<Line> {
    let mut d = vec![];
    let mut at: HashMap<String, String> = HashMap::new();
    let events = l.old.rows("case.stage_events")?;
    for e in events.iter().filter(|e| l.lately(e.at("at"))) {
        let (who, from, to) = (e.say("ref"), e.say("from_stage"), e.say("to_stage"));
        let was = at.insert(who.clone(), to.clone()).unwrap_or_else(|| from.clone());
        if was != from {
            d.push(format!("{who}: {was} became {from} without a word in the history"));
        }
        if from == to {
            continue;
        }
        let ours = StageMachine::parse(&from)
            .zip(event(&e.say("reason"), &to))
            .and_then(|(s, e)| take(s, e))
            .map(Stage::as_str);
        if ours != Some(to.as_str()) {
            d.push(format!("{who}: {from} to {to} there, {} here", ours.unwrap_or("no such step")));
        }
    }
    let members = l.old.rows("case.members")?;
    let mut n = 0;
    for m in &members {
        let stage = m.say("stage");
        if let Some(to) = at.get(&m.key).filter(|t| **t != stage) {
            d.push(format!("{}: the history ends at {to}, the record says {stage}", m.key));
        }
        let Some(id) = l.candidate(c, &m.key)? else { continue };
        n += 1;
        let here = stages::stage(c, &id)?.as_str();
        // Somebody who stopped is closed here at once, whatever the old record still says.
        let stopped = here == "closed"
            && opt(
                c,
                "SELECT 1 FROM careers_candidates WHERE id=? AND opted_out_at IS NOT NULL",
                [&id],
                |_| Ok(()),
            )?
            .is_some();
        if here != stage && !stopped {
            d.push(format!("{}: {stage} there, {here} here", m.key));
        }
    }
    Ok(line("stage of every person", n, d))
}

/// When the next thing is due for each person, worked out from when they got where they are.
fn deadlines(c: &Connection, l: &Look) -> Result<Line> {
    let mut d = vec![];
    let mut n = 0;
    for m in l.old.rows("case.members")? {
        let Some(stage) = StageMachine::parse(&m.say("stage")) else { continue };
        if m.yes("paused") || stage == Stage::Closed || l.candidate(c, &m.key)?.is_none() {
            continue;
        }
        n += 1;
        let (Some(from), due) = (m.at("stage_at"), m.at("stage_deadline")) else { continue };
        let nudges = m.int("nudges_this_stage").unwrap_or(0);
        if let Some(why) = deadline_differs(stage, from, due, nudges, l.at) {
            d.push(format!("{}: {why}", m.key));
        }
    }
    Ok(line("deadlines", n, d))
}
fn deadline_differs(stage: Stage, from: Ms, due: Option<Ms>, nudges: i64, at: Ms) -> Option<String> {
    let (limit, due) = match (stages::limit(stage), due) {
        (None, None) => return None,
        (None, Some(_)) => return Some("a deadline there, none here".into()),
        (Some(limit), due) => (limit, due),
    };
    // Late work of our own is asked for again without counting as a reminder.
    let ours = matches!(
        stage,
        Stage::Onboarded
            | Stage::TargetsRefine
            | Stage::TargetsApproved
            | Stage::Drafting
            | Stage::AwaitingApproval
    );
    let Some(due) = due else {
        // Both stop the clock once a person has been told that somebody is stuck.
        let stuck = match stage {
            Stage::Replied => from + limit <= at,
            _ => nudges >= stages::MAX_NUDGES && from + (nudges + 1) * limit <= at,
        };
        return (!stuck).then(|| "no deadline there, one here".into());
    };
    // Every reminder starts the time again, and the old timer is up to half an hour late with each.
    let again = ((due - from) / limit - 1).max(0);
    let over = due - from - (again + 1) * limit;
    let fits = (again == nudges || (ours && again > nudges))
        && over <= if again == 0 { MINUTE } else { again * TICK }
        && over >= -MINUTE;
    (!fits).then(|| {
        format!("{} minutes from where it would be here", (over + (again - nudges) * limit) / MINUTE)
    })
}

/// By when a question to the owner has to be answered.
fn answer_times(l: &Look) -> Result<Line> {
    let mut d = vec![];
    let mut n = 0;
    for f in l.old.rows("case.flags")?.iter().filter(|f| l.lately(f.at("created_at"))) {
        let (Some(made), Some(due)) = (f.at("created_at"), f.at("deadline")) else { continue };
        n += 1;
        if (time::answer_by(made, l.zone) - due).abs() > 2_000 {
            d.push(format!("question {}", f.key));
        }
    }
    Ok(line("when questions have to be answered", n, d))
}

/// Who is due a second or third email. A person too many here is an email too many.
fn follow_ups(c: &Connection, l: &Look) -> Result<Line> {
    let quiet: BTreeSet<String> = l
        .old
        .rows("case.members")?
        .iter()
        .filter(|m| m.yes("paused") || m.say("stage") == "closed" || m.int("autopilot") == Some(2))
        .map(|m| m.key.clone())
        .collect();
    let asked: BTreeSet<(String, i64)> = l
        .old
        .rows("case.tasks")?
        .iter()
        .filter(|t| t.say("kind") == "follow_up")
        .filter_map(|t| {
            let d = t.say("detail");
            let (target, rest) = d.strip_prefix("target ")?.split_once(": email ")?;
            Some((target.to_string(), rest.split_whitespace().next()?.parse().ok()?))
        })
        .collect();
    let mut d = vec![];
    let mut n = 0;
    for t in l.old.rows("case.targets")? {
        let (who, step) = (t.say("ref"), t.int("seq_step").unwrap_or(0));
        let Some(last) = t.at("last_sent_at") else { continue };
        if t.say("status") != "sent" || t.say("send_mode") == "self" || !(1..=2).contains(&step) {
            continue;
        }
        if quiet.contains(&who) || l.candidate(c, &who)?.is_none() {
            continue;
        }
        n += 1;
        let due = |at: Ms| time::working_days(last, at, l.zone) >= approach::gap(step as usize);
        let there = asked.contains(&(t.key.clone(), step + 1));
        // Due within the last half hour: the old timer may not have come round yet.
        if due(l.at) != there && (there || due(l.at - TICK)) {
            let (a, b) = if there { ("due", "not due") } else { ("not due", "due") };
            d.push(format!("{who}, email {} for role {}: {a} there, {b} here", step + 1, t.key));
        }
    }
    Ok(line("follow-up emails due", n, d))
}

/// Whose reply it is, worked out from the emails that went out.
fn whose(c: &Connection, l: &Look) -> Result<Line> {
    let mut d = vec![];
    let mut n = 0;
    let mut lost = 0;
    for r in l.old.rows("outbox.replies")?.iter().filter(|r| l.lately(r.at("received_at"))) {
        let Some(there) = l.candidate(c, &r.say("member_ref"))? else { continue };
        n += 1;
        let from = r.email("from_addr").unwrap_or_default();
        let here = old_mail::written_to(c, l.ws, &[r.say("thread_id")], &from)?;
        match here.iter().map(|w| w.candidate.as_str()).collect::<BTreeSet<_>>() {
            w if w.len() == 1 && w.contains(there.as_str()) => {}
            w if w.contains(there.as_str()) => d.push(format!("reply {}: clear there, not here", r.key)),
            // Somebody else at the employer, writing a new message. There the subject decided.
            w if w.is_empty() => lost += 1,
            _ => d.push(format!("reply {}: another person here", r.key)),
        }
    }
    let mut out = line("whose reply it is", n, d);
    if lost > 0 {
        out.note = Some(format!(
            "{lost} came from an address that was never written to. Here the owner is asked about those."
        ));
    }
    Ok(out)
}

fn prints(l: &Look) -> Result<Line> {
    let homes: BTreeMap<String, String> =
        l.old.rows("jobs.companies")?.iter().map(|c| (c.key.clone(), c.say("domain"))).collect();
    let mut d = vec![];
    let mut n = 0;
    for r in l.old.rows("jobs.roles")? {
        let (Some(there), Some(home)) = (r.text("fingerprint"), homes.get(&r.say("company_id"))) else {
            continue;
        };
        n += 1;
        if text::fingerprint(home, &r.say("title"), &r.say("city")) != there {
            d.push(format!("job {}", r.key));
        }
    }
    Ok(line("the same job is recognised", n, d))
}

#[derive(Deserialize)]
struct Arrived {
    gmail_id: String,
    #[serde(default)]
    from: String,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    headers: Value,
    #[serde(default)]
    text: String,
}
/// What kind of message each reply was. The old records keep the answer but not the words, so this
/// needs the messages themselves next to the copies.
pub async fn kinds(c: &Ctx, l: &Look<'_>, folder: &str) -> Result<Line> {
    let what = "what kind of reply it is";
    let replies = l.old.rows("outbox.replies")?;
    let want: BTreeMap<&str, String> = replies
        .iter()
        .filter(|r| l.lately(r.at("received_at")))
        .map(|r| (r.key.as_str(), r.say("kind")))
        .collect();
    if want.is_empty() {
        return Ok(line(what, 0, vec![]));
    }
    let Ok(raw) = std::fs::read_to_string(std::path::Path::new(folder).join("inbound.jsonl")) else {
        return Ok(blind(what, true, "There is no inbound.jsonl next to the copies."));
    };
    let mut seen = BTreeSet::new();
    let (mut d, mut grave) = (vec![], false);
    for m in raw.lines().filter_map(|x| serde_json::from_str::<Arrived>(x).ok()) {
        let Some((id, there)) = want.get_key_value(m.gmail_id.as_str()) else { continue };
        if !seen.insert(*id) {
            continue;
        }
        let v = need(c, "outreach.classify_reply", "Outreach", json!({"text": if m.text.trim().is_empty() { "(empty)" } else { &m.text }, "from": m.from, "subject": m.subject, "headers": m.headers})).await?;
        let here = v["kind"].as_str().unwrap_or_default();
        if here != there {
            grave |= [here, there.as_str()].iter().any(|k| matches!(*k, "stop" | "complaint"));
            d.push(format!("message {id}: {there} there, {here} here"));
        }
    }
    if seen.len() < want.len() {
        let n = want.len() - seen.len();
        return Ok(blind(what, true, &format!("{n} of the messages are not in inbound.jsonl.")));
    }
    // One in a hundred may differ, but never about somebody who asked to be left alone.
    let mut out = line(what, want.len(), d);
    if !grave && out.differences.len() * 100 <= want.len() {
        out.verdict = Verdict::Same;
    }
    Ok(out)
}

/// What each reason the old sender gives for stopping an email is called here. Reasons about how an
/// email was approved or signed have no counterpart, because approvals do not carry over.
fn reason(error: &str) -> BTreeSet<&'static str> {
    [
        ("do-not-contact list", "suppressed"),
        ("current employer; never", "employer"),
        ("employer domain is not recorded", "employer_unknown"),
        ("personal mailbox", "personal_mailbox"),
        ("initial email to this recipient", "already_contacted"),
    ]
    .iter()
    .filter(|(there, _)| error.contains(there))
    .map(|r| r.1)
    .collect()
}
/// Emails the old sender let go or stopped since the last look, put to the checks here.
pub async fn refusals(c: &Ctx, l: &Look<'_>) -> Result<Line> {
    let mut d = vec![];
    let mut n = 0;
    let unsure = work::unsure(l.old, l.found)?;
    let stops: HashMap<String, Ms> = l
        .old
        .rows("resources.do_not_contact")?
        .iter()
        .filter_map(|s| Some((s.say("value").to_lowercase(), s.at("since")?)))
        .collect();
    let c = c.clone().with_actor(Actor::system("careers"));
    for o in l.old.rows("outbox.drafts")? {
        let sent = work::left(&o, &unsure);
        let when = if sent { o.at("sent_at") } else { o.at("updated_at") };
        if !l.lately(when) || !(sent || o.say("status") == "blocked") {
            continue;
        }
        let (Some(to), Some(who)) =
            (o.email("to_email"), c.read(|db| l.candidate(db, &o.say("member_ref")))?)
        else {
            continue;
        };
        let there = if sent { BTreeSet::new() } else { reason(&o.say("error")) };
        if !sent && there.is_empty() {
            continue;
        }
        n += 1;
        let mut here: BTreeSet<&str> = BTreeSet::new();
        let v = need(&c, "outreach.preflight", "Outreach", json!({"channel": "gmail", "to": to, "text": "Hello", "purpose": "job_application", "about": {"type": "candidate", "id": who}})).await?;
        let codes: Vec<&str> =
            v["blocks"].as_array().into_iter().flatten().filter_map(|b| b["code"].as_str()).collect();
        // Somebody who asked to stop in answer to this very email was not blocked when it went.
        let later = stops.get(&to).is_some_and(|s| when.is_some_and(|w| *s >= w));
        if codes.contains(&"suppressed") && !later {
            here.insert("suppressed");
        }
        if codes.contains(&"personal_mailbox") {
            here.insert("personal_mailbox");
        }
        c.read(|db| {
            if !guard::employers(db, &who)?.known {
                here.insert("employer_unknown");
            }
            if guard::is_employer(db, &who, &to, None)?.is_some() {
                here.insert("employer");
            }
            let before = opt(
                db,
                "SELECT 1 FROM careers_sends s WHERE s.candidate_id=?1 AND s.recipient=?2 AND s.kind='first' AND NOT EXISTS(SELECT 1 FROM careers_import_rows i WHERE i.workspace_id=?3 AND i.source='outbox.drafts' AND i.key=?4 AND i.entity_id=s.id)",
                params![who, to, l.ws, o.key],
                |_| Ok(()),
            )?;
            if before.is_some() && o.say("kind") != "follow_up" {
                here.insert("already_contacted");
            }
            Ok(())
        })?;
        // Stopped for one reason there and for that and another here is still the same answer.
        let same = if sent { here.is_empty() } else { !here.is_disjoint(&there) };
        if !same {
            let say = |s: &BTreeSet<&str>| {
                if s.is_empty() { "sent".into() } else { s.iter().copied().collect::<Vec<_>>().join(" and ") }
            };
            d.push(format!("email {}: {} there, {} here", o.key, say(&there), say(&here)));
        }
    }
    Ok(line("which emails are stopped", n, d))
}

/// What nobody has written a comparison for yet. Named every day, so it is never taken for granted.
pub fn left_to_people() -> Vec<Line> {
    vec![
        blind(
            "who gets the morning message",
            true,
            "There is no morning message here: the old service's daily round-up was not rebuilt, so there is no list on this side to hold against its list. Read the old list yourself before moving.",
        ),
        blind(
            "wording checks",
            false,
            "The old records keep a verdict for each draft, but what its values mean is written down nowhere, so comparing would be a guess. The 28 recorded cases are a one-off replay, not daily work.",
        ),
        blind(
            "costs",
            false,
            "Each side pays for its own work and neither does the other's, so there is nothing to match: the old costs are its own model and lookup bills, the ones here are this side's own runs.",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use chausar_kernel::HOUR;

    #[test]
    fn a_deadline_moves_only_with_reminders_and_late_work() {
        let h = HOUR;
        let ok = |s, due: Option<Ms>, nudges, at| deadline_differs(s, 0, due, nudges, at).is_none();
        assert!(ok(Stage::OptedIn, Some(72 * h), 0, h));
        assert!(ok(Stage::OptedIn, Some(72 * h + 59_000), 0, h));
        assert!(!ok(Stage::OptedIn, Some(72 * h + 2 * MINUTE), 0, h));
        assert!(!ok(Stage::OptedIn, Some(48 * h), 0, h));
        // Reminded once, by a timer that came round twenty minutes late.
        assert!(ok(Stage::OptedIn, Some(144 * h + 20 * MINUTE), 1, 80 * h));
        assert!(!ok(Stage::OptedIn, Some(144 * h), 0, 80 * h), "a reminder nobody counted");
        assert!(!ok(Stage::OptedIn, Some(72 * h), 1, 80 * h));
        // Our own late work is asked for again without a reminder.
        assert!(ok(Stage::Drafting, Some(18 * h + 40 * MINUTE), 0, 13 * h));
        assert!(ok(Stage::Sent, None, 0, h) && !ok(Stage::Sent, Some(h), 0, h));
        assert!(ok(Stage::Replied, None, 0, 25 * h) && !ok(Stage::Replied, None, 0, 23 * h));
        assert!(ok(Stage::OptedIn, None, 3, 300 * h) && !ok(Stage::OptedIn, None, 1, 300 * h));
    }
    #[test]
    fn the_old_reasons_are_understood() {
        assert_eq!(event("member said YES", "opted_in"), Some(StageEvent::OptIn));
        assert_eq!(event("4 targets proposed", "targets_proposed"), Some(StageEvent::Propose));
        assert_eq!(event("no reply to the opt-in", "closed"), Some(StageEvent::Close));
        assert_eq!(event("typed by hand", "sent"), None);
        assert_eq!(
            reason("recipient is at the member's current employer; never contacted; undo window"),
            BTreeSet::from(["employer"])
        );
        assert!(reason("body is missing the on-behalf footer").is_empty());
    }
}
