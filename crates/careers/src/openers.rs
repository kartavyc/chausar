//! Ways of opening an email to an employer, and which of them gets answers. The owner names the ways
//! and is the only one who changes them. The comparison counts emails and replies and says plainly
//! when there are too few to tell.

use crate::db::{all, setting};
use crate::{heard, report, text, time};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Code, Ctx, Empty, Error, Ms, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const KEY: &str = "openers";
/// Fewer first emails than this per way say nothing about it.
pub const ENOUGH: i64 = 30;
/// How far apart two rates have to be, in standard errors, before chance stops being the likely
/// reason: 1.96 leaves one case in twenty.
const SURE: f64 = 1.96;

/// A way to open the first email.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Opener {
    /// Short, such as `question`.
    pub name: String,
    /// What it is, for whoever writes the email.
    pub how: String,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenersSave {
    /// All of them. One left out is no longer used, and what it earned stays in the report.
    pub openers: Vec<Opener>,
}
/// What to use now.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Openers {
    pub openers: Vec<Opener>,
    /// The one to use for the next first email, so each gets its share.
    pub next: Option<String>,
}
/// How one way did.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Opened {
    pub name: String,
    /// First emails that went out.
    pub sent: i64,
    /// Of those, the ones a person answered.
    pub replied: i64,
    /// Out of a hundred, rounded.
    pub percent: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Comparison {
    pub openers: Vec<Opened>,
    /// Every way has been used often enough for a comparison to mean something.
    pub enough: bool,
    /// Whether the difference is more than chance explains.
    pub sure: bool,
    /// What can be said, in words.
    pub says: String,
}

fn chosen(c: &Connection, ws: &str) -> Result<Vec<Opener>> {
    Ok(setting(c, ws, KEY)?.unwrap_or_default())
}
/// Only ways the owner approved may be used.
pub fn allowed(c: &Connection, ws: &str, style: Option<&str>) -> Result<()> {
    let Some(s) = style else { return Ok(()) };
    if chosen(c, ws)?.iter().any(|o| o.name == s) {
        return Ok(());
    }
    Err(Error::new(
        Code::NotAllowedNow,
        format!("\"{s}\" is not one of the ways to open an email you may use."),
    )
    .recovery("Use the one careers.openers gives. Only the owner adds a new one."))
}
/// Counted from the emails themselves and the replies to them.
pub fn counted(c: &Connection, ws: &str) -> Result<Vec<Opened>> {
    let mut out: Vec<Opened> = all(
        c,
        "SELECT x.style, count(*), sum(EXISTS(SELECT 1 FROM careers_replies r WHERE r.workspace_id=x.workspace_id AND r.provider_id='outreach:'||x.sequence_id AND r.kind='reply'))
         FROM careers_outreach x WHERE x.workspace_id=? AND x.style IS NOT NULL AND x.candidate_id IN (SELECT id FROM careers_candidates WHERE is_test=0)
         AND EXISTS(SELECT 1 FROM careers_sends s WHERE s.sequence_id=x.sequence_id AND s.step<=1) GROUP BY x.style ORDER BY x.style",
        [ws],
        |r| {
            let (sent, replied): (i64, i64) = (r.get(1)?, r.get(2)?);
            Ok(Opened { name: r.get(0)?, sent, replied, percent: rate(replied, sent) })
        },
    )?;
    for o in chosen(c, ws)? {
        if out.iter().all(|x| x.name != o.name) {
            out.push(Opened { name: o.name, sent: 0, replied: 0, percent: 0 });
        }
    }
    Ok(out)
}
fn rate(replied: i64, sent: i64) -> i64 {
    if sent == 0 { 0 } else { (replied * 200 + sent) / (sent * 2) }
}
/// How many standard errors apart two reply rates are.
fn apart(a: &Opened, b: &Opened) -> f64 {
    let (x, n, y, m) = (a.replied as f64, a.sent as f64, b.replied as f64, b.sent as f64);
    let p = (x + y) / (n + m);
    let e = (p * (1.0 - p) * (1.0 / n + 1.0 / m)).sqrt();
    if e > 0.0 { ((x / n - y / m) / e).abs() } else { 0.0 }
}
pub fn compare(mut openers: Vec<Opened>) -> Comparison {
    openers.sort_by(|a, b| {
        (b.replied * a.sent.max(1)).cmp(&(a.replied * b.sent.max(1))).then(a.name.cmp(&b.name))
    });
    let each = |o: &Opened| format!("\"{}\": {} of {} answered ({}%)", o.name, o.replied, o.sent, o.percent);
    let list = openers.iter().map(each).collect::<Vec<_>>().join(", ");
    let enough = openers.len() > 1 && openers.iter().all(|o| o.sent >= ENOUGH);
    let (sure, says) = match &openers[..] {
        [] => (false, "No ways of opening an email are being compared.".to_string()),
        [_] => (false, format!("{list}. There is nothing to compare it with.")),
        [best, rest @ ..] => {
            let short: Vec<String> = openers
                .iter()
                .filter(|o| o.sent < ENOUGH)
                .map(|o| format!("\"{}\" needs {} more", o.name, ENOUGH - o.sent))
                .collect();
            if !short.is_empty() {
                (
                    false,
                    format!(
                        "{list}. That is too few to tell: {} before this says anything.",
                        short.join(", ")
                    ),
                )
            } else if rest.iter().all(|o| apart(best, o) >= SURE) {
                (
                    true,
                    format!(
                        "{list}. \"{}\" does better, by more than chance explains. Nothing changes by itself: you decide which ones stay.",
                        best.name
                    ),
                )
            } else {
                (
                    false,
                    format!(
                        "{list}. The difference is small enough to be chance, so this does not show that one is better."
                    ),
                )
            }
        }
    };
    Comparison { openers, enough, sure, says }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Week {
    /// Any moment in the week. Defaults to the last full week.
    pub in_week_of: Option<Ms>,
}
/// One week of the whole service, for the owner.
#[derive(Debug, Serialize, JsonSchema)]
pub struct OwnerWeek {
    /// Such as `2026-W51`.
    pub week: String,
    pub from: Ms,
    pub to: Ms,
    pub sections: Vec<report::Section>,
    /// Over all weeks: one week is never enough to compare.
    pub openers: Comparison,
    /// The same thing in words.
    pub text: String,
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("careers.openers", "See the ways to open a first email")
            .describe("Write the first email in the way named in `next`, and pass that name as `style` to careers.approach_start."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let (openers, seen) = (chosen(db, ws)?, counted(db, ws)?);
                let sent = |n: &str| seen.iter().find(|o| o.name == n).map_or(0, |o| o.sent);
                let next = openers.iter().min_by_key(|o| sent(&o.name)).map(|o| o.name.clone());
                Ok(Openers { openers, next })
            })
        },
    );
    s.ops.add(
        Op::write("careers.openers_save", "Choose the ways to open a first email")
            .describe("Nobody else changes them, whatever the comparison says.")
            .ui_only(),
        |c: Ctx, i: OpenersSave| async move {
            heard::owner_only(&c, "choose how emails are opened")?;
            let ws = c.workspace()?.to_string();
            let mut openers: Vec<Opener> = vec![];
            for o in i.openers {
                let o = Opener { name: text::squash(&o.name), how: o.how.trim().into() };
                if o.name.is_empty() || o.how.is_empty() || openers.iter().any(|x| x.name == o.name) {
                    return Err(Error::invalid("Give each way a name of its own and say what it is."));
                }
                openers.push(o);
            }
            c.write(|tx| crate::db::set(tx, &ws, KEY, &serde_json::to_value(&openers)?))?;
            Ok(openers)
        },
    );
    s.ops.add(
        Op::read("careers.owner_report", "Read the week of the whole service")
            .describe("Counted from records, with test people left out, and with how each way of opening an email did. Changes nothing."),
        |c: Ctx, i: Week| async move {
            if crate::access::scope(&c)? != crate::access::Scope::Everyone {
                return Err(Error::new(Code::Denied, "This is about every candidate, so it is only for agents that work across them."));
            }
            let (ws, now) = (c.workspace()?.to_string(), c.k.now());
            c.read(|db| {
                let zone = crate::flags::zone(db, &ws)?;
                let (from, to) = match i.in_week_of {
                    Some(t) => time::week_bounds(t, &zone),
                    None => time::week_bounds(time::week_bounds(now, &zone).0 - 1, &zone),
                };
                let sections = report::whole(db, &ws, from, to)?;
                let openers = compare(counted(db, &ws)?);
                let mut words = report::words("The week", &sections, from, to, &zone);
                if !openers.openers.is_empty() {
                    words += &format!("\nWays of opening an email\n{}\n", openers.says);
                }
                Ok(OwnerWeek { week: time::week(from, &zone), from, to, sections, openers, text: words })
            })
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    fn o(name: &str, sent: i64, replied: i64) -> Opened {
        Opened { name: name.into(), sent, replied, percent: rate(replied, sent) }
    }
    #[test]
    fn a_small_difference_or_a_small_sample_concludes_nothing() {
        let c = compare(vec![o("story", 30, 4), o("question", 30, 6)]);
        assert!(
            !c.sure && c.enough && c.says.contains("6 of 30 answered (20%)") && c.says.contains("chance"),
            "{}",
            c.says
        );
        let c = compare(vec![o("story", 12, 0), o("question", 30, 15)]);
        assert!(!c.sure && !c.enough && c.says.contains("needs 18 more"), "{}", c.says);
        let c = compare(vec![o("story", 30, 2), o("question", 30, 14)]);
        assert!(c.sure && c.says.contains("\"question\" does better"), "{}", c.says);
        assert!(!compare(vec![o("story", 30, 0), o("question", 30, 0)]).sure);
    }
}
