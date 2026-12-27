//! The weekly report for a candidate, and the owner's numbers. Each figure is the length of a list
//! of records that can be opened, so none can be typed in.

use crate::db::all;
use crate::machines::*;
use crate::{access, interviews, lint, sources, time};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Ctx, Empty, Error, Ms, Op, Result, Setup, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Item {
    /// The record behind it.
    pub id: String,
    pub at: Ms,
    pub text: String,
    /// The receipt, message or reference that proves it. Empty when it is the candidate's word.
    pub proof: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Section {
    pub title: String,
    /// Always the number of items.
    pub count: u32,
    pub items: Vec<Item>,
    /// Said under the title, such as "As you told us. We have not checked these."
    pub note: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Report {
    pub id: String,
    pub candidate_id: String,
    /// Such as `2026-W51`.
    pub week: String,
    pub from: Ms,
    pub to: Ms,
    pub sections: Vec<Section>,
    /// The same thing in words.
    pub text: String,
    /// Saved reports keep the text originally written. These bookings have
    /// since entered or left review, or stopped counting.
    #[serde(default)]
    pub changed_interviews: Vec<String>,
}
fn section(title: &str, note: Option<&str>, items: Vec<Item>) -> Section {
    Section { title: title.into(), count: items.len() as u32, items, note: note.map(Into::into) }
}

fn items(c: &Connection, sql: &str, p: impl chausar_kernel::rusqlite::Params) -> Result<Vec<Item>> {
    all(c, sql, p, |r| Ok(Item { id: r.get(0)?, at: r.get(1)?, text: r.get(2)?, proof: r.get(3)? }))
}
fn build(c: &Connection, candidate: &str, from: Ms, to: Ms) -> Result<Vec<Section>> {
    let span = params![candidate, from, to];
    let sent = items(
        c,
        "SELECT s.id, s.sent_at, CASE WHEN s.step<=1 THEN 'Email to ' ELSE 'Follow-up to ' END||coalesce(o.company,'an employer')||coalesce(' about '||o.title,''), s.provider_id FROM careers_sends s LEFT JOIN careers_opportunities o ON o.id=s.opportunity_id WHERE s.candidate_id=? AND s.sent_at>=? AND s.sent_at<? AND s.provider_id IS NOT NULL ORDER BY s.sent_at",
        span,
    )?;
    let applied = items(
        c,
        "SELECT a.id, a.submitted_at, o.title||' at '||o.company, a.reference FROM careers_applications a JOIN careers_opportunities o ON o.id=a.opportunity_id WHERE a.candidate_id=? AND a.submitted_at>=? AND a.submitted_at<? AND a.reference IS NOT NULL ORDER BY a.submitted_at",
        span,
    )?;
    let reported = items(
        c,
        "SELECT a.id, a.reported_at, o.title||' at '||o.company, NULL FROM careers_applications a JOIN careers_opportunities o ON o.id=a.opportunity_id WHERE a.candidate_id=? AND a.reported_at>=? AND a.reported_at<? AND a.submitted_at IS NULL ORDER BY a.reported_at",
        span,
    )?;
    let replies = items(
        c,
        "SELECT r.id, r.received_at, 'Reply from '||coalesce(o.company,'an employer'), r.provider_id FROM careers_replies r LEFT JOIN careers_opportunities o ON o.id=r.opportunity_id WHERE r.candidate_id=? AND r.received_at>=? AND r.received_at<? AND r.kind NOT IN ('auto','bounce') ORDER BY r.received_at",
        span,
    )?;
    let shown = items(
        c,
        "SELECT id, shown_at, title||' at '||company, url FROM careers_opportunities WHERE candidate_id=? AND shown_at>=? AND shown_at<? ORDER BY shown_at, shortlist_no",
        span,
    )?;
    let zone = crate::candidates::get(c, candidate)?.timezone;
    let (counted, review) = interviews::totals(c, candidate)?;
    let met = counted
        .into_iter()
        .filter(|i| {
            i.starts_at.is_some_and(|t| t >= from && t < to)
                || i.reference.as_ref().is_some_and(|r| r.dated >= from && r.dated < to)
        })
        .map(|i| {
            let when = i.starts_at.map(|t| time::say(t, &zone)).unwrap_or_default();
            let what = match i.state {
                InterviewState::Attended | InterviewState::Finished => "took place",
                InterviewState::Confirmed => "confirmed",
                _ => "scheduled",
            };
            Item {
                id: i.id,
                at: i.starts_at.unwrap_or(0),
                text: format!("{} at {}, {what} for {when}", i.title, i.company),
                proof: i.reference.map(|r| format!("{} {}", r.source, r.id)),
            }
        })
        .collect();
    let review = review
        .into_iter()
        .filter(|i| {
            i.starts_at.is_some_and(|t| t >= from && t < to)
                || i.reference.as_ref().is_some_and(|r| r.dated >= from && r.dated < to)
        })
        .map(interview_item)
        .collect();
    let mut sections = vec![
        section("Emails sent", None, sent),
        section("Applications sent", None, applied),
        section(
            "Applications you told us about",
            Some("As you told us. We have not checked these."),
            reported,
        ),
        section("Replies", None, replies),
        section("Interviews", None, met),
        section("Roles shown to you", None, shown),
    ];
    add_reviews(&mut sections, review);
    Ok(sections)
}

fn interview_item(i: interviews::Interview) -> Item {
    Item {
        id: i.id,
        at: i.starts_at.unwrap_or_default(),
        text: format!("{} at {}", i.title, i.company),
        proof: i.reference.map(|r| r.id),
    }
}

fn add_reviews(sections: &mut Vec<Section>, mut items: Vec<Item>) {
    if !items.is_empty() {
        items.sort_by_key(|i| i.at);
        sections.push(section(
            "Interviews to check",
            Some("Left out of the total until the booking is verified."),
            items,
        ));
    }
}
/// The same week for everybody together, for the owner. Nobody is named: their records are linked.
pub fn whole(c: &Connection, ws: &str, from: Ms, to: Ms) -> Result<Vec<Section>> {
    let list = |sql: &str| {
        let sql = sql.replace(
            "{real}",
            "candidate_id IN (SELECT id FROM careers_candidates WHERE workspace_id=?1 AND is_test=0)",
        );
        items(c, &sql, params![ws, from, to])
    };
    let (mut interviews, mut review) = (vec![], vec![]);
    let in_week = |i: &interviews::Interview| i.starts_at.is_some_and(|t| t >= from && t < to);
    for id in crate::db::strings(
        c,
        "SELECT DISTINCT i.candidate_id FROM careers_interviews i JOIN careers_candidates p ON i.candidate_id=p.id WHERE i.workspace_id=? AND p.is_test=0 AND i.starts_at>=? AND i.starts_at<?",
        params![ws, from, to],
    )? {
        let (counted, pending) = interviews::totals(c, &id)?;
        interviews.extend(counted.into_iter().filter(in_week).map(interview_item));
        review.extend(pending.into_iter().filter(in_week).map(interview_item));
    }
    interviews.sort_by_key(|i| i.at);
    let mut sections = vec![
        section(
            "First emails and follow-ups sent",
            None,
            list(
                "SELECT s.id, s.sent_at, CASE WHEN s.step<=1 THEN 'Email to ' ELSE 'Follow-up to ' END||coalesce(o.company,'an employer'), s.provider_id FROM careers_sends s LEFT JOIN careers_opportunities o ON o.id=s.opportunity_id WHERE s.workspace_id=?1 AND s.sent_at>=?2 AND s.sent_at<?3 AND s.provider_id IS NOT NULL AND s.{real} ORDER BY s.sent_at",
            )?,
        ),
        section(
            "Replies",
            None,
            list(
                "SELECT r.id, r.received_at, 'Reply from '||coalesce(o.company,'an employer'), r.provider_id FROM careers_replies r LEFT JOIN careers_opportunities o ON o.id=r.opportunity_id WHERE r.workspace_id=?1 AND r.received_at>=?2 AND r.received_at<?3 AND r.kind='reply' AND r.{real} ORDER BY r.received_at",
            )?,
        ),
        section(
            "Applications sent",
            None,
            list(
                "SELECT a.id, a.submitted_at, o.title||' at '||o.company, a.reference FROM careers_applications a JOIN careers_opportunities o ON o.id=a.opportunity_id WHERE a.workspace_id=?1 AND a.submitted_at>=?2 AND a.submitted_at<?3 AND a.reference IS NOT NULL AND a.{real} ORDER BY a.submitted_at",
            )?,
        ),
        section(
            "Applications candidates told us about",
            Some("As they told us. Not checked."),
            list(
                "SELECT a.id, a.reported_at, o.title||' at '||o.company, NULL FROM careers_applications a JOIN careers_opportunities o ON o.id=a.opportunity_id WHERE a.workspace_id=?1 AND a.reported_at>=?2 AND a.reported_at<?3 AND a.submitted_at IS NULL AND a.{real} ORDER BY a.reported_at",
            )?,
        ),
        section("Interviews", None, interviews),
        section(
            "Cases that closed",
            None,
            list(
                "SELECT l.id, l.at, coalesce(l.reason,'closed'), NULL FROM careers_stage_log l WHERE l.workspace_id=?1 AND l.at>=?2 AND l.at<?3 AND l.to_stage='closed' AND l.{real} ORDER BY l.at",
            )?,
        ),
        section(
            "Waiting for your decision",
            None,
            list(
                "SELECT id, created_at, summary, NULL FROM careers_flags WHERE workspace_id=?1 AND ?2<=?3 AND state='open' ORDER BY deadline_at",
            )?,
        ),
    ];
    add_reviews(&mut sections, review);
    Ok(sections)
}
pub fn words(title: &str, sections: &[Section], from: Ms, to: Ms, zone: &str) -> String {
    let mut out = format!("{title}, {} to {}\n", time::day(from, zone), time::day(to - 1, zone));
    for s in sections {
        out += &format!("\n{}: {}\n", s.title, s.count);
        if let Some(n) = s.note.as_ref().filter(|_| s.count > 0) {
            out += &format!("{n}\n");
        }
        s.items.iter().for_each(|i| out += &format!("- {}\n", i.text));
    }
    out
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Make {
    pub candidate_id: String,
    /// Any moment in the week. Defaults to the last full week.
    pub in_week_of: Option<Ms>,
}
/// The owner's numbers. Test people are left out.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Numbers {
    pub candidates: i64,
    pub waiting_on_candidate: i64,
    pub waiting_on_us: i64,
    pub waiting_on_others: i64,
    pub paused: i64,
    pub open_flags: i64,
    pub emails_sent: i64,
    pub applications_confirmed: i64,
    /// The candidates' word only.
    pub applications_reported: i64,
    pub replies: i64,
    pub interviews: i64,
    /// Confirmed bookings left out of the total until reviewed.
    pub interviews_to_check: i64,
    /// Offers with dated proof.
    pub offers_proven: i64,
    /// Offers on the candidate's word.
    pub offers_reported: i64,
    pub coverage: sources::Coverage,
}

pub fn register(s: &mut Setup) {
    s.ops.add(Op::write("careers.report", "Write a candidate's weekly report").describe("Built only from records. Every number lists the records behind it, and anything the candidate told us is marked as their word."), |c: Ctx, i: Make| async move {
        access::check(&c, &i.candidate_id, "careers.report")?;
        let ws = c.workspace()?.to_string();
        c.write(|tx| {
            let zone = crate::candidates::get(tx, &i.candidate_id)?.timezone;
            let (from, to) = match i.in_week_of {
                Some(t) => time::week_bounds(t, &zone),
                None => time::week_bounds(time::week_bounds(tx.now, &zone).0 - 1, &zone),
            };
            let sections = build(tx, &i.candidate_id, from, to)?;
            let text = words("Your week", &sections, from, to, &zone);
            let found: Vec<lint::Finding> = lint::promises(&text).into_iter().chain(lint::unset_terms(tx, &ws, Some(&i.candidate_id), &text)?).chain(lint::personal_numbers(&text)).collect();
            if lint::blocked(&found) {
                return Err(Error::invalid(format!("The report cannot be used. {}", lint::say(&found))));
            }
            let r = Report { id: new_id("rpt"), candidate_id: i.candidate_id.clone(), week: time::week(from, &zone), from, to, sections, text, changed_interviews: vec![] };
            tx.execute("INSERT INTO careers_reports(id,workspace_id,candidate_id,week,body,created_at) VALUES(?,?,?,?,?,?)", params![r.id, ws, r.candidate_id, r.week, serde_json::to_string(&r)?, tx.now])?;
            Ok(r)
        })
    });
    s.ops.add(
        Op::read("careers.reports", "List a candidate's weekly reports"),
        |c: Ctx, i: interviews::ForCandidate| async move {
            access::check(&c, &i.candidate_id, "careers.reports")?;
            let out: Vec<Report> = c.read(|db| {
                let mut reports: Vec<Report> = all(
                    db,
                    "SELECT body FROM careers_reports WHERE candidate_id=? ORDER BY created_at DESC, rowid DESC LIMIT 60",
                    [&i.candidate_id],
                    |r| chausar_kernel::json_col(r, "body"),
                )?;
                let (counted, review) = interviews::totals(db,&i.candidate_id)?;
                for report in &mut reports {
                    report.changed_interviews.clear();
                    for part in &report.sections {
                        let now = match part.title.as_str() {
                            "Interviews" => &counted,
                            "Interviews to check" => &review,
                            _ => continue,
                        };
                        for item in &part.items {
                            if !now.iter().any(|i|i.id==item.id) {
                                report.changed_interviews.push(item.id.clone());
                            }
                        }
                    }
                }
                Ok(reports)
            })?;
            Ok(out)
        },
    );
    s.ops.add(Op::read("careers.numbers", "See how the job-search service is doing").describe("Counted from records, with test people left out."), |c: Ctx, _: Empty| async move {
        let ws = c.workspace()?.to_string();
        let now = c.k.now();
        c.read(|db| {
            let real = "candidate_id IN (SELECT id FROM careers_candidates WHERE is_test=0)";
            let n = |sql: &str| crate::db::count(db, sql, [&ws]);
            let live = "SELECT count(*) FROM careers_candidates c WHERE c.workspace_id=? AND c.is_test=0 AND c.state!='closed'";
            let (mut met,mut interviews_to_check) = (0,0);
            for id in crate::db::strings(db, "SELECT id FROM careers_candidates WHERE workspace_id=? AND is_test=0", [&ws])? {
                let (counted,review) = interviews::totals(db,&id)?;
                met += counted.len() as i64;
                interviews_to_check += review.len() as i64;
            }
            Ok(Numbers {
                candidates: n(live)?,
                waiting_on_candidate: n(&format!("{live} AND c.waiting_on='candidate'"))?,
                waiting_on_us: n(&format!("{live} AND c.waiting_on='us'"))?,
                waiting_on_others: n(&format!("{live} AND c.waiting_on='third_party'"))?,
                paused: n(&format!("{live} AND c.id IN (SELECT id FROM careers_clocks WHERE state='paused')"))?,
                open_flags: n("SELECT count(*) FROM careers_flags WHERE workspace_id=? AND state='open'")?,
                emails_sent: n(&format!("SELECT count(*) FROM careers_sends WHERE workspace_id=? AND provider_id IS NOT NULL AND {real}"))?,
                applications_confirmed: n(&format!("SELECT count(*) FROM careers_applications WHERE workspace_id=? AND submitted_at IS NOT NULL AND reference IS NOT NULL AND {real}"))?,
                applications_reported: n(&format!("SELECT count(*) FROM careers_applications WHERE workspace_id=? AND state='reported' AND {real}"))?,
                replies: n(&format!("SELECT count(*) FROM careers_replies WHERE workspace_id=? AND kind NOT IN ('auto','bounce') AND {real}"))?,
                interviews: met,
                interviews_to_check,
                offers_proven: n(&format!("SELECT count(*) FROM careers_interviews WHERE workspace_id=? AND outcome='offer' AND outcome_evidence IS NOT NULL AND {real}"))?,
                offers_reported: n(&format!("SELECT count(*) FROM careers_interviews WHERE workspace_id=? AND outcome='offer' AND outcome_evidence IS NULL AND {real}"))?,
                coverage: sources::coverage(db, &ws, now)?,
            })
        })
    });
}
