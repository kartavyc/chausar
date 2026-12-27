//! What a person reads before saying yes to a message, made by the same code that builds what
//! leaves: the step's own text (a template's, filled in), who it reaches, from which account, when.
//! The kernel ties the yes to all of it.

use crate::outside;
use crate::rules::{self, Rule, RuleAction};
use crate::sequence::edit::{OutreachApprove, StepInput};
use crate::sequence::start::OutreachStart;
use crate::sequence::store::{self, Template};
use crate::settings::{self, LimitsSave, NeedsConsent, Purpose, Settings};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Ctx, Error, Result};
use serde_json::Value;

fn template_words(t: &Template) -> String {
    format!(
        "{} ({}) with {}",
        t.name,
        t.language,
        if t.params.is_empty() { "no values".into() } else { t.params.join(", ") }
    )
}

/// One file that goes, by name, kind and size, with where to open it; its bytes are tied to the yes.
fn file_line(n: u32, f: &chausar_connect::attach::Attached) -> Shown {
    Shown {
        digest: Some(f.sha256.clone()),
        ..Shown::new(
            format!("File {n}"),
            format!(
                "{}, {}, {}. Open it in Files: {}",
                f.name,
                chausar_connect::attach::kind(&f.mime, &f.name),
                chausar_kernel::shown::size(f.size),
                f.path
            ),
        )
    }
}

/// The messages of one sequence, as they are now: all of them still to go, or the one named.
pub async fn steps(c: &Ctx, id: &str, step: Option<&str>) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    let accounts = outside::accounts(c).await.unwrap_or_default();
    let now = c.k.now();
    let mut with_files: Vec<(u32, Vec<chausar_connect::attach::Attached>)> = vec![];
    let mut channel = String::new();
    let mut out = c.read(|db| {
        let s = store::get_in(db, &ws, id)?;
        channel = s.channel.clone();
        let all = store::steps(db, &s.id)?;
        let sender = accounts.iter().find(|a| a.id == s.connection_id).map(|a| a.label.clone());
        let v = store::view(db, s.clone(), sender.as_deref(), now)?;
        let chosen: Vec<&store::SequenceStep> = match step {
            Some(w) => {
                let st = store::pick(&all, w)?;
                v.steps.iter().filter(|x| x.id == st.id).collect()
            }
            None => v
                .steps
                .iter()
                .filter(|x| {
                    matches!(
                        x.state,
                        super::sequence::StepState::Draft | super::sequence::StepState::Approved
                    )
                })
                .collect(),
        };
        if chosen.is_empty() {
            return Err(Error::not_found("message", step.unwrap_or(id)));
        }
        let who = match &v.recipient.name {
            Some(n) => format!("{n}, {} ({})", v.recipient.address, v.recipient.channel),
            None => format!("{} ({})", v.recipient.address, v.recipient.channel),
        };
        let mut out = vec![
            Shown::new("To", who),
            Shown::new("From", sender.unwrap_or_else(|| "an account that is no longer connected".into())),
        ];
        for st in chosen {
            let n = st.n;
            if let Some(sub) = &st.subject {
                out.push(Shown::new(format!("Subject {n}"), sub.clone()));
            }
            out.push(Shown::new(format!("Message {n}"), st.text.clone()));
            if let Some(t) = &st.template {
                out.push(Shown::new(format!("Template {n}"), template_words(t)));
            }
            if !st.files.is_empty() {
                with_files.push((n, st.files.clone()));
            }
            if let Some(w) = &st.when {
                out.push(Shown::new(format!("When {n}"), w.clone()));
            } else if let Some(d) = st.due_at {
                out.push(Shown::new(format!("When {n}"), format!("{d}")));
            }
        }
        Ok(out)
    })?;
    // Every file that goes, read as it is now: the same reading that makes what leaves. If it is not
    // the file that was attached, nobody is asked about it.
    for (n, then) in with_files {
        let now = chausar_connect::attach::fresh(c, &channel, &then).await?;
        for f in &now {
            out.push(file_line(n, f));
        }
    }
    Ok(out)
}

/// `outreach.approve`.
pub async fn approve(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: OutreachApprove =
        serde_json::from_value(v).map_err(|_| Error::invalid("Say which message to approve."))?;
    steps(&c, &i.id, i.step.as_deref()).await
}

/// `outreach.approve_many`: every message named, one after the other.
pub async fn approve_many(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: crate::sequence::desk::ApproveMany =
        serde_json::from_value(v).map_err(|_| Error::invalid("Say which messages to approve."))?;
    let mut out = vec![];
    for m in i.messages.iter().take(200) {
        let mut lines = steps(&c, &m.id, Some(&m.step)).await?;
        for l in &mut lines {
            l.label = format!("{} ({}, message {})", l.label, m.id, m.step);
        }
        out.extend(lines);
    }
    Ok(out)
}

/// `outreach.start`: what the first reading would show, a template's words included.
pub async fn start(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: OutreachStart =
        serde_json::from_value(v).map_err(|_| Error::invalid("Say who to write to, and the messages."))?;
    let accounts = outside::accounts(&c).await?;
    let channel = i.recipient.channel.trim().to_lowercase();
    let (account, _) = outside::sender(&c, &accounts, &channel, i.from.as_ref(), i.about.as_ref()).await?;
    let mut out = vec![
        Shown::new("To", format!("{} ({})", i.recipient.address, account.connector)),
        Shown::new("From", account.label.clone()),
    ];
    for (n, st) in i.steps.iter().enumerate() {
        let mut text = st.text.clone();
        if let Some(t) = &st.template {
            crate::wording::settle(&c, &account.id, &account.connector, Some(t), &mut text).await?;
            out.push(Shown::new(format!("Template {}", n + 1), template_words(t)));
        }
        out.push(Shown::new(format!("Message {}", n + 1), text));
        for f in chausar_connect::attach::resolve(&c, &account.connector, &st.files).await? {
            out.push(file_line(n as u32 + 1, &f));
        }
        let _: &StepInput = st;
    }
    Ok(out)
}

// ---- What the owner decides: limits, rules and purposes -----------------------------------------

fn count(n: Option<u32>, what: &str) -> String {
    match n {
        Some(n) => format!("{n} {what}"),
        None => "No limit".into(),
    }
}
fn days(d: &[u8]) -> String {
    let name = |d: &u8| {
        ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][(*d as usize - 1) % 7]
    };
    d.iter().map(name).collect::<Vec<_>>().join(", ")
}
fn list(l: &[String], none: &str) -> String {
    if l.is_empty() { none.into() } else { l.join(", ") }
}

/// Each setting in words: what it is, and what it is now.
fn setting_words(s: &Settings) -> Vec<(&'static str, String)> {
    vec![
        ("Messages a day, in all", count(s.daily, "messages a day")),
        ("Messages a day to one domain", count(s.domain_daily, "messages a day")),
        ("Messages a day to one person", count(s.recipient_daily, "messages a day")),
        ("Days between messages to one person", format!("{} day(s)", s.gap_days)),
        ("Time to undo before a message leaves", format!("{} minute(s)", s.undo_minutes)),
        (
            "How long one approved message stays approved",
            format!("{} hour(s) after it is due", s.approval_hours),
        ),
        ("How long an approved sequence stays approved", format!("{} day(s)", s.sequence_approval_days)),
        ("Stop sending when bounces pass", format!("{} percent", s.bounce_percent)),
        ("Quiet hours, when nothing unasked goes to a phone", format!("{} to {}", s.quiet_from, s.quiet_to)),
        ("Working days", days(&s.working_days)),
        ("Days off", list(&s.holidays, "None")),
        (
            "A message due on a day off",
            if s.skip_days_off {
                "Moves to the next working day".into()
            } else {
                "Goes on the day off".into()
            },
        ),
        (
            "Links that may be sent",
            match &s.link_domains {
                Some(l) => format!("Only to {}", list(l, "no domain at all")),
                None => "Any link".into(),
            },
        ),
        ("Your own addresses, never sent outreach", list(&s.own_addresses, "None")),
        (
            "Country calling code for numbers without one",
            s.calling_code.clone().unwrap_or_else(|| "None set".into()),
        ),
    ]
}

/// What would let more go out, or sooner, or to more people: said first, so it is not missed.
fn widened(a: &Settings, b: &Settings) -> Vec<String> {
    let mut w = vec![];
    let more = |x: Option<u32>, y: Option<u32>| match (x, y) {
        (Some(_), None) => true,
        (Some(x), Some(y)) => y > x,
        _ => false,
    };
    if more(a.daily, b.daily) {
        w.push("The daily limit rises or goes".to_string());
    }
    if more(a.domain_daily, b.domain_daily) {
        w.push("The limit to one domain rises or goes".into());
    }
    if more(a.recipient_daily, b.recipient_daily) {
        w.push("The limit to one person rises or goes".into());
    }
    if b.gap_days < a.gap_days {
        w.push("Messages to one person may come closer together".into());
    }
    if b.undo_minutes < a.undo_minutes {
        w.push("Less time to undo before a message leaves".into());
    }
    if b.approval_hours > a.approval_hours || b.sequence_approval_days > a.sequence_approval_days {
        w.push("An approval lasts longer".into());
    }
    if b.bounce_percent > a.bounce_percent {
        w.push("More bounces are put up with before sending stops".into());
    }
    let span = |s: &Settings| {
        let (f, t) = (
            settings::minute_of_day(&s.quiet_from).unwrap_or(0) as i32,
            settings::minute_of_day(&s.quiet_to).unwrap_or(0) as i32,
        );
        (t - f).rem_euclid(24 * 60)
    };
    if span(b) < span(a) {
        w.push("Quiet hours get shorter, so messages may go out at more hours".into());
    }
    if b.working_days.iter().any(|d| !a.working_days.contains(d)) {
        w.push("More days count as working days".into());
    }
    if a.holidays.iter().any(|d| !b.holidays.contains(d)) {
        w.push("Days off are taken away".into());
    }
    if a.skip_days_off && !b.skip_days_off {
        w.push("Messages may go out on days off".into());
    }
    match (&a.link_domains, &b.link_domains) {
        (Some(_), None) => w.push("Any link may be sent, not only some".into()),
        (Some(x), Some(y)) if y.iter().any(|d| !x.contains(d)) => {
            w.push("Links to more sites may be sent".into())
        }
        _ => {}
    }
    w
}

/// `outreach.limits_save`: each setting that changes, from what to what; what it lets through
/// more of, first.
pub async fn limits(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    let i: LimitsSave = serde_json::from_value(v).map_err(|e| Error::invalid(e.to_string()))?;
    let (now, next) = c.read(|db| Ok((settings::load(db, &ws)?, settings::merged(db, &ws, &i)?)))?;
    let mut out = vec![];
    let wide = widened(&now, &next);
    if wide.is_empty() {
        out.push(Shown::new(
            "Lets through more?",
            "No. Nothing it changes lets more go out, or sooner, or to more people.",
        ));
    } else {
        out.push(Shown::new("Lets through more?", format!("Yes. {}", wide.join(". "))));
    }
    let (a, b) = (setting_words(&now), setting_words(&next));
    let mut any = false;
    for ((label, before), (_, after)) in a.into_iter().zip(b) {
        if before != after {
            any = true;
            out.push(Shown::change(label, before, after));
        }
    }
    if !any {
        out.push(Shown::new("Changes", "Nothing: every setting stays as it is."));
    }
    Ok(out)
}

fn consent_words(n: NeedsConsent) -> &'static str {
    match n {
        NeedsConsent::Always => "Their agreement is needed first, on every channel",
        NeedsConsent::ExceptEmail => "Their agreement is needed first on phones and chats, not by email",
        NeedsConsent::Never => "No agreement is needed first",
    }
}
fn purpose_words(p: &Purpose) -> Vec<(&'static str, String)> {
    vec![
        ("Called", p.title.clone()),
        ("Without asking first", consent_words(p.consent).into()),
        (
            "To whom, and how many",
            if p.unasked {
                "People who have no business with you yet; one first message to each about the same thing, ever".into()
            } else {
                "People you already have business with, as many as that business needs; each message names what it rests on".into()
            },
        ),
        (
            "When",
            if p.our_timing {
                "At a time you choose, so quiet hours and days off apply".into()
            } else {
                "When they are waiting for it, quiet hours do not apply".into()
            },
        ),
        (
            "Customer's excluded domains",
            if p.needs_exclusions {
                "Asked for first, and kept clear of".into()
            } else {
                "Not asked for".into()
            },
        ),
    ]
}
fn rank(n: NeedsConsent) -> u8 {
    match n {
        NeedsConsent::Always => 0,
        NeedsConsent::ExceptEmail => 1,
        NeedsConsent::Never => 2,
    }
}

/// `outreach.purpose_save`: the purpose as it is now (or as an undescribed one is treated), then as
/// it will be; whether it widens first.
pub async fn purpose(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    let mut p: Purpose = serde_json::from_value(v).map_err(|e| Error::invalid(e.to_string()))?;
    p.name = crate::consent::purpose_name(&p.name)?;
    if p.name == crate::consent::ANY || p.name == crate::consent::MESSAGES {
        return Err(Error::invalid("That name is taken. Choose another."));
    }
    if p.title.trim().is_empty() {
        return Err(Error::invalid("Give the purpose a name people will read."));
    }
    let (now, known) = c.read(|db| {
        let known = settings::purposes(db, &ws)?.iter().any(|x| x.name == p.name);
        Ok((settings::purpose(db, &ws, &p.name)?, known))
    })?;
    let mut wide = vec![];
    if rank(p.consent) > rank(now.consent) {
        wide.push("Less agreement is asked for first");
    }
    if now.unasked && !p.unasked {
        wide.push("It counts as business you already have, so the one-first-message limit no longer applies");
    }
    if now.our_timing && !p.our_timing {
        wide.push("Quiet hours and days off no longer apply");
    }
    if now.needs_exclusions && !p.needs_exclusions {
        wide.push("Customers' excluded domains are no longer asked for");
    }
    let mut out = vec![Shown::new("Purpose", p.name.clone())];
    out.push(Shown::new(
        "Lets through more?",
        if wide.is_empty() {
            "No. Nothing it changes lets more go out without asking.".to_string()
        } else {
            format!("Yes. {}", wide.join(". "))
        },
    ));
    let before = if known {
        "as it is now"
    } else {
        "not described yet, so treated as needing agreement, unasked, with our timing"
    };
    out.push(Shown::new("Before", before));
    for ((label, was), (_, will)) in purpose_words(&now).into_iter().zip(purpose_words(&p)) {
        out.push(if was != will { Shown::change(label, was, will) } else { Shown::new(label, will) });
    }
    Ok(out)
}

fn rule_words(r: &Rule) -> Vec<(&'static str, String)> {
    vec![
        ("Rule", r.name.clone()),
        (
            "What it does",
            match r.action {
                RuleAction::Block => "Stops messages with this wording".into(),
                RuleAction::Warn => "Lets them go, with a warning shown".into(),
                RuleAction::Allow => {
                    format!("Lets wording through that the built-in check \"{}\" would stop", r.code)
                }
            },
        ),
        ("Wording", {
            let mut w = r.words.clone();
            if let Some(p) = &r.pattern {
                w.push(format!("pattern {p}"));
            }
            list(&w, "None")
        }),
        ("Shown to the person stopped", r.message.clone().unwrap_or_else(|| "Nothing in particular".into())),
        ("For purposes", list(&r.purposes, "All")),
        ("On channels", list(&r.channels, "All")),
        ("Switched", if r.enabled { "On".into() } else { "Off".into() }),
    ]
}

/// `outreach.rule_save`: the rule as it will be, from what it is now when it is changed, and whether
/// it lets more wording through.
pub async fn rule(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    let r: Rule = serde_json::from_value(v).map_err(|e| Error::invalid(e.to_string()))?;
    rules::Ready::new(r.clone())?;
    let was: Option<Rule> = match &r.id {
        Some(id) => Some(
            c.read(|db| rules::list(db, &ws))?
                .into_iter()
                .find(|x| x.id.as_deref() == Some(id))
                .ok_or_else(|| Error::not_found("rule", id))?,
        ),
        None => None,
    };
    let mut wide = vec![];
    if r.action == RuleAction::Allow && r.enabled {
        wide.push("It lets wording through that a built-in check would stop".to_string());
    }
    if let Some(w) = &was
        && w.action == RuleAction::Block
        && w.enabled
        && (!r.enabled
            || r.action != RuleAction::Block
            || w.words.iter().any(|x| !r.words.contains(x))
            || (w.pattern.is_some() && w.pattern != r.pattern)
            || (r.purposes.len() > w.purposes.len() && !w.purposes.is_empty())
            || (r.channels.len() > w.channels.len() && !w.channels.is_empty()))
    {
        wide.push("It stops less than it does now".into());
    }
    let mut out = vec![Shown::new(
        "Lets through more?",
        if wide.is_empty() {
            "No. It stops or warns as much as before, or is new and only adds.".to_string()
        } else {
            format!("Yes. {}", wide.join(". "))
        },
    )];
    out.push(Shown::new(
        "Change",
        if was.is_some() { "An existing rule is changed" } else { "A new rule is added" },
    ));
    let now = was.as_ref().map(rule_words);
    for (n, (label, will)) in rule_words(&r).into_iter().enumerate() {
        match &now {
            Some(w) if w[n].1 != will => out.push(Shown::change(label, w[n].1.clone(), will)),
            _ => out.push(Shown::new(label, will)),
        }
    }
    Ok(out)
}
