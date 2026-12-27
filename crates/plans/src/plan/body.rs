//! What a plan says, section by section, and the checks every section passes before it is kept.

use crate::diff::Change;
use crate::figures::{Figures, Wants};
use crate::ground::{self, Claim};
use crate::profile::{self, Fact};
use crate::{playbook, switch};
use chausar_kernel::{Actor, Ctx, Result};
use chrono::NaiveDate;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The sections of a plan. Amounts of money belong in `figures` and `claims`; the sentences may repeat
/// them and may state no others.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(rename = "PlanBody")]
pub struct Body {
    /// A few plain words.
    pub title: String,
    /// Who has the problem, and what it costs them.
    pub problem: String,
    /// What is offered to them.
    pub offer: String,
    pub customers: Customers,
    /// How they are reached, the first way first.
    pub reach: Vec<String>,
    /// Why this person and not just anybody.
    pub why_you: String,
    /// The facts about them it rests on, by id from `profile.get`.
    pub facts: Vec<String>,
    /// From the first yes to the work handed over, step by step.
    pub delivery: Vec<String>,
    /// What is used for it.
    pub tools: Vec<String>,
    /// What a customer pays for, when and how, in words. The amount is in the figures.
    pub pricing: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub figures: Option<Figures>,
    pub milestones: Vec<Milestone>,
    pub duties: Vec<Duty>,
    /// What has to be there before something else can start.
    pub depends: Vec<String>,
    pub risks: Vec<Risk>,
    pub quality: Vec<Quality>,
    /// What to reach every week.
    pub week: Vec<Goal>,
    /// What is done on a working day.
    pub day: Vec<String>,
    /// The few numbers that tell whether it works.
    pub numbers: Vec<String>,
    /// What is said about the market, each with the page or file it stands on.
    pub claims: Vec<Claim>,
    /// What switching on creates.
    pub parts: Parts,
    /// The first piece of work, done as soon as the plan is switched on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_task: Option<FirstTask>,
    /// A ready-made way of working it starts from, by id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playbook: Option<String>,
    /// Answers to the playbook's questions, by the question's name.
    pub answers: BTreeMap<String, serde_json::Value>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "PlanCustomers")]
pub struct Customers {
    /// Who they are, narrow enough to make a list of.
    pub who: String,
    /// Where they are and where they can be found.
    pub found: String,
    /// One of them, described so that the person recognises somebody.
    pub example: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanMilestone")]
pub struct Milestone {
    pub what: String,
    /// The day, as `2026-03-31`.
    pub by: String,
    /// How we see that it is reached.
    #[serde(default)]
    pub sign: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanDuty")]
pub struct Duty {
    /// `you` for the person, `Chausar` for the lead agent, or the name of an agent in `parts`.
    pub who: String,
    pub does: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanRisk")]
pub struct Risk {
    pub what: String,
    /// What we would see first.
    pub sign: String,
    /// What to do then.
    pub then: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanQuality")]
pub struct Quality {
    /// What has to be right before it goes to a customer.
    pub what: String,
    /// What shows it.
    pub evidence: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanGoal")]
pub struct Goal {
    /// Such as "Families spoken to".
    pub what: String,
    pub target: u32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanFirstTask")]
pub struct FirstTask {
    pub title: String,
    /// Everything needed to do it, without any connection.
    pub brief: String,
    /// What there is to look at afterwards.
    pub outcome: String,
    /// An agent in `parts`, or the lead agent when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// What switching on creates, besides the playbook.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(rename = "PlanParts")]
pub struct Parts {
    pub agents: Vec<AgentPart>,
    pub workflows: Vec<WorkflowPart>,
    pub routines: Vec<RoutinePart>,
    pub dashboards: Vec<DashboardPart>,
    pub tasks: Vec<TaskPart>,
    pub connections: Vec<ConnectionPart>,
}
/// An agent. It works inside Chausar and asks before anything leaves it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanAgentPart")]
pub struct AgentPart {
    pub name: String,
    /// Job title, such as "Finds customers".
    pub role: String,
    /// What it is told every time it works. The person reads all of it before switching on.
    pub instructions: String,
}
/// A workflow, created as a draft. It runs only after the person has published it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanWorkflowPart")]
pub struct WorkflowPart {
    pub title: String,
    /// What it does, in one sentence.
    pub does: String,
    /// As `workflows.save` takes it. Where it needs an agent of this plan, write `agent:<name>`.
    pub definition: serde_json::Map<String, serde_json::Value>,
}
/// An agent asked the same thing again and again, at a time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanRoutinePart")]
pub struct RoutinePart {
    pub title: String,
    /// Five fields: minute, hour, day of month, month, day of week. `0 9 * * 1` is Monday at nine.
    pub cron: String,
    /// What the agent is asked each time. The person reads all of it before switching on.
    pub asks: String,
    /// An agent in `parts`, or the lead agent when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanDashboardPart")]
pub struct DashboardPart {
    pub title: String,
    /// One of `dashboards.templates`, such as `customers`.
    pub template: String,
}
/// A piece of work on the board, after the first one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanTaskPart")]
pub struct TaskPart {
    pub title: String,
    pub brief: String,
    /// `you`, or who does it as in `duties`. An agent starts when the first piece of work is done.
    pub who: String,
    /// The day, as `2026-03-31`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanConnectionPart")]
pub struct ConnectionPart {
    /// The id from `connectors.list`, such as `gmail`.
    pub connector: String,
    /// What it is needed for.
    pub why: String,
}

/// A section that is still empty. The screen has the words for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "PlanSection")]
pub enum Section {
    Title,
    Problem,
    Offer,
    Customers,
    Reach,
    WhyYou,
    Delivery,
    Pricing,
    Figures,
    Milestones,
    Duties,
    Risks,
    Quality,
    Week,
    Day,
    Numbers,
    FirstTask,
}

impl Body {
    /// What has to be written before it can be switched on.
    pub fn missing(&self) -> Vec<Section> {
        use Section::*;
        let t = |s: &str| !s.trim().is_empty();
        let have = [
            (Title, t(&self.title)),
            (Problem, t(&self.problem)),
            (Offer, t(&self.offer)),
            (Customers, t(&self.customers.who) && t(&self.customers.found)),
            (Reach, !self.reach.is_empty()),
            (WhyYou, t(&self.why_you)),
            (Delivery, !self.delivery.is_empty()),
            (Pricing, t(&self.pricing)),
            (Figures, self.figures.is_some()),
            (Milestones, !self.milestones.is_empty()),
            (Duties, !self.duties.is_empty()),
            (Risks, !self.risks.is_empty()),
            (Quality, !self.quality.is_empty()),
            (Week, !self.week.is_empty()),
            (Day, !self.day.is_empty()),
            (Numbers, !self.numbers.is_empty()),
            (FirstTask, self.first_task.is_some()),
        ];
        have.into_iter().filter(|(_, ok)| !ok).map(|(s, _)| s).collect()
    }
    /// Every sentence in it, by the section it stands in.
    pub fn sentences<'a>(&'a self) -> ground::Sentences<'a> {
        let mut out: ground::Sentences<'a> = vec![];
        let mut one = |part: &str, texts: Vec<&'a str>| {
            for t in texts.into_iter().filter(|t| !t.trim().is_empty()) {
                out.push((part.to_string(), t));
            }
        };
        fn all(l: &[String]) -> Vec<&str> {
            l.iter().map(String::as_str).collect()
        }
        one("The title", vec![&self.title]);
        one("The problem", vec![&self.problem]);
        one("The offer", vec![&self.offer]);
        one("Customers", vec![&self.customers.who, &self.customers.found, &self.customers.example]);
        one("How they are reached", all(&self.reach));
        one("Why this person", vec![&self.why_you]);
        one("Delivery", all(&self.delivery));
        one("Tools", all(&self.tools));
        one("Pricing", vec![&self.pricing]);
        one("The figures", self.figures.as_ref().map(ground::beside).unwrap_or_default());
        one("Milestones", self.milestones.iter().flat_map(|m| [m.what.as_str(), &m.sign]).collect());
        one("Who does what", self.duties.iter().map(|d| d.does.as_str()).collect());
        one("What depends on what", all(&self.depends));
        one("Risks", self.risks.iter().flat_map(|r| [r.what.as_str(), &r.sign, &r.then]).collect());
        one("Quality", self.quality.iter().flat_map(|q| [q.what.as_str(), &q.evidence]).collect());
        one("The week", self.week.iter().map(|g| g.what.as_str()).collect());
        one("The day", all(&self.day));
        one("Numbers to watch", all(&self.numbers));
        for a in &self.parts.agents {
            one(&format!("The agent {}", a.name), vec![&a.role, &a.instructions]);
        }
        one("Workflows", self.parts.workflows.iter().flat_map(|w| [w.title.as_str(), &w.does]).collect());
        one("Routines", self.parts.routines.iter().flat_map(|r| [r.title.as_str(), &r.asks]).collect());
        one("Tasks", self.parts.tasks.iter().flat_map(|t| [t.title.as_str(), &t.brief]).collect());
        one("Connections", self.parts.connections.iter().map(|c| c.why.as_str()).collect());
        if let Some(t) = &self.first_task {
            one("The first task", vec![&t.title, &t.brief, &t.outcome]);
        }
        out
    }
    /// The names `who` may have.
    fn team(&self) -> Vec<&str> {
        ["you", "Chausar"].into_iter().chain(self.parts.agents.iter().map(|a| a.name.as_str())).collect()
    }
    /// A name as it is written in the team, whatever its capitals.
    fn member(&self, who: &str) -> Option<String> {
        self.team().into_iter().find(|n| n.eq_ignore_ascii_case(who.trim())).map(str::to_string)
    }
}

pub fn day(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok()
}

/// What may be kept, with notes; or everything that is wrong with it, at once. What stood there
/// before is not questioned again, and the person may write into their own plan what they like: only
/// what does not fit together, and claims without a source, are refused to them too.
pub async fn check(
    c: &Ctx,
    conv: Option<&str>,
    mut b: Body,
    before: &Body,
    facts: &[Fact],
) -> Result<std::result::Result<(Body, Vec<String>), Vec<String>>> {
    let owner = matches!(c.actor, Actor::Owner);
    let mut wrong = vec![];
    let mut notes = vec![];
    b.title = b.title.trim().to_string();
    b.claims = ground::claims(c, conv, &b.claims, &before.claims, &mut wrong).await?;
    if !owner && b.facts != before.facts {
        b.facts = ground::reasons(&b.facts, facts, &mut wrong);
    }
    let wants = profile::wants(facts);
    let mut sums = None;
    if let Some(f) = &mut b.figures {
        match ground::figures(f, &b.claims, facts, before.figures.as_ref(), owner) {
            Ok(n) => notes.extend(n),
            Err(e) => wrong.push(format!("Figures: {}", e.message)),
        }
        sums = ground::sums(f, &wants, &mut wrong);
    }
    shape(&mut b, before, &mut wrong, c.k.now());
    if let Some(p) = b.playbook.as_ref().filter(|p| Some(*p) != before.playbook.as_ref())
        && playbook::fit(c, p).await?.is_none()
    {
        wrong.push(format!(
            "The playbook: there is none called {p}. Take the id from market.search, or leave it out."
        ));
    }
    if b.parts != before.parts {
        switch::parts::check(c, &b.parts, &before.parts, &mut wrong).await?;
    }
    if !owner {
        let traced = ground::traced(&b.claims, facts, b.figures.as_ref(), sums.as_ref()).unwrap_or_default();
        let was: BTreeSet<&str> = before.sentences().into_iter().map(|(_, t)| t).collect();
        let fresh: ground::Sentences = b.sentences().into_iter().filter(|(_, t)| !was.contains(t)).collect();
        ground::sentences(&fresh, &b.claims, &traced, &mut wrong);
    }
    Ok(if wrong.is_empty() { Ok((b, notes)) } else { Err(wrong) })
}

/// Everything in it that has to fit: names, dates, how much of each.
fn shape(b: &mut Body, before: &Body, wrong: &mut Vec<String>, now: chausar_kernel::Ms) {
    if b.title.is_empty() {
        wrong.push("The title: give the plan a name.".into());
    }
    if b.title.chars().count() > 80 {
        wrong.push("The title: keep it to a few words.".into());
    }
    let lists = [
        ("How they are reached", b.reach.len(), 10),
        ("Delivery", b.delivery.len(), 15),
        ("Tools", b.tools.len(), 15),
        ("Milestones", b.milestones.len(), 12),
        ("Who does what", b.duties.len(), 20),
        ("What depends on what", b.depends.len(), 12),
        ("Risks", b.risks.len(), 10),
        ("Quality", b.quality.len(), 10),
        ("The week", b.week.len(), 6),
        ("The day", b.day.len(), 8),
        ("Numbers to watch", b.numbers.len(), 8),
    ];
    for (part, n, most) in lists {
        if n > most {
            wrong.push(format!("{part}: {n} are too many to follow. Keep the {most} that matter most."));
        }
    }
    let today = chrono::DateTime::from_timestamp_millis(now).map(|d| d.date_naive()).unwrap_or_default();
    let dates =
        b.milestones.iter().map(|m| ("Milestones", &m.by, before.milestones.iter().any(|x| x.by == m.by)));
    let dates = dates.chain(b.parts.tasks.iter().filter_map(|t| {
        t.by.as_ref().map(|d| ("Tasks", d, before.parts.tasks.iter().any(|x| x.by.as_ref() == Some(d))))
    }));
    for (part, d, was) in dates {
        match day(d) {
            None => wrong.push(format!("{part}: \"{d}\" is not a day. Write it as 2026-03-31.")),
            Some(x) if !was && x < today.pred_opt().unwrap_or(today) => {
                wrong.push(format!("{part}: {d} is already past."));
            }
            Some(_) => {}
        }
    }
    b.milestones.sort_by_key(|m| day(&m.by));
    let names: Vec<(&str, String)> = (b.duties.iter().map(|d| ("Who does what", d.who.clone())))
        .chain(b.parts.tasks.iter().map(|t| ("Tasks", t.who.clone())))
        .chain(b.parts.routines.iter().filter_map(|r| r.agent.clone().map(|a| ("Routines", a))))
        .chain(b.first_task.iter().filter_map(|t| t.agent.clone().map(|a| ("The first task", a))))
        .collect();
    for (part, who) in names {
        if b.member(&who).is_none() {
            wrong.push(format!("{part}: nobody here is called \"{who}\". Use `you`, `Chausar` or the name of an agent in the plan's parts."));
        }
    }
    let of = |b: &Body, who: &str| b.member(who).unwrap_or_else(|| who.to_string());
    let duties: Vec<String> = b.duties.iter().map(|d| of(b, &d.who)).collect();
    let tasks: Vec<String> = b.parts.tasks.iter().map(|t| of(b, &t.who)).collect();
    b.duties.iter_mut().zip(duties).for_each(|(d, w)| d.who = w);
    b.parts.tasks.iter_mut().zip(tasks).for_each(|(t, w)| t.who = w);
    let mut seen = BTreeSet::new();
    for g in &b.week {
        if g.what.trim().is_empty() || g.target == 0 || g.target > 10_000 {
            wrong.push("The week: each goal needs a name and a number above nothing.".into());
        }
        if !seen.insert(g.what.trim().to_lowercase()) {
            wrong.push(format!("The week: \"{}\" is there twice.", g.what));
        }
    }
    if b.risks.iter().any(|r| [&r.what, &r.sign, &r.then].iter().any(|t| t.trim().is_empty())) {
        wrong.push("Risks: each needs what could go wrong, its first sign and what to do then.".into());
    }
    if let Some(t) = &b.first_task
        && [&t.title, &t.brief, &t.outcome].iter().any(|t| t.trim().is_empty())
    {
        wrong.push(
            "The first task: it needs a title, what to do, and what there is to look at afterwards.".into(),
        );
    }
}

/// What the sections of two versions differ in.
pub fn changes(a: &Body, b: &Body) -> Result<Vec<Change>> {
    Ok(crate::diff::changes(&serde_json::to_value(a)?, &serde_json::to_value(b)?))
}
/// The sums as they stand with what the person wants now.
pub fn sums(b: &Body, w: &Wants) -> Option<crate::figures::Sums> {
    b.figures.as_ref().and_then(|f| f.work_out(w).ok())
}
