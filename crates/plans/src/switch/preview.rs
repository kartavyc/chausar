//! Looking: everything switching on would create, or a paused plan would go on with, worked out by
//! code. Nothing here writes.

use super::Made;
use super::parts::{self, Kind, Make, Step};
use super::read;
use crate::plan::body::Section;
use crate::plan::{self, PlanState};
use crate::{figures, playbook};
use chausar_kernel::policy::{Rule, by_level};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Autonomy, Ctx, Effect, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// What sets a part going.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "PlanPartStarts")]
pub enum Starts {
    /// As soon as everything is there.
    AtOnce,
    /// By itself, when the first piece of work is done.
    AfterFirst,
    /// By itself, again and again, at its times.
    AtTimes,
    /// When it is asked or given work.
    WhenAsked,
    /// Only after the person has published it.
    WhenPublished,
    /// Never: it is the person's own to do, or only there to look at.
    Never,
}
/// One thing that would be created, or that goes on.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanPreviewItem")]
pub struct Item {
    pub kind: Kind,
    /// With what hides in it made visible.
    pub title: String,
    /// All of what it is made with, as the operation that makes it says it.
    pub shown: Vec<Shown>,
    pub starts: Starts,
    /// Who does it, for work and routines. `Chausar` is the lead agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
    /// When it starts by itself, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// The same as a schedule, for a screen that says it in the person's own language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Value>,
    /// What it may do without asking.
    pub by_itself: Vec<Effect>,
    /// What it asks for first, every time.
    pub asks: Vec<Effect>,
}
/// What a playbook would put there: what adding it by itself would ask about.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanPreviewPlaybook")]
pub struct FromPlaybook {
    pub id: String,
    pub title: String,
    /// Its rules, each thing it makes, and what reaches outside.
    pub shown: Vec<Shown>,
    /// What its author could not confirm; check it before relying on it.
    pub check_before_relying: Vec<String>,
}
/// A standing permission that already holds for whoever would work here.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanPreviewRule")]
pub struct RuleSeen {
    pub title: String,
    /// The rule in full, from the rule itself.
    pub shown: Vec<Shown>,
}
/// Something that is not settled, with what settles it. Those marked `stops` have to be settled first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schemars(rename = "PlanUnsettled")]
pub enum Unsettled {
    /// A section of the plan is empty.
    Section { section: Section },
    /// The price is an estimate; the person has not settled it.
    Price,
    /// The playbook asks something only the person can answer.
    Question {
        name: String,
        question: String,
        /// The question as `playbooks.preview` gives it: what kind of answer it takes, the choices
        /// there are, and a word of help.
        ask: Value,
        /// The answer it has now, when that is not one it takes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wrong: Option<String>,
    },
    /// The playbook cannot be added as it is.
    Playbook { why: String },
    /// Something to connect, and what it is for. What needs it waits until then.
    Connection { connector: String, title: String, why: String },
    /// An agent of that name works here already.
    NameTaken { name: String },
}
impl Unsettled {
    fn stops(&self) -> bool {
        !matches!(self, Unsettled::Price | Unsettled::Connection { .. })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanPreview")]
pub struct Preview {
    pub plan_id: String,
    pub version: u32,
    /// The plan is paused: this is what goes on, not something new.
    pub goes_on: bool,
    pub items: Vec<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playbook: Option<FromPlaybook>,
    /// What the person already allows every agent, or the lead agent where it works for the plan.
    pub rules: Vec<RuleSeen>,
    pub unsettled: Vec<Unsettled>,
    /// Whether it can be switched on, or go on, now.
    pub can: bool,
    /// What the yes covers. Give it back with `plans.activate`, or with `plans.resume`.
    pub fingerprint: String,
    #[serde(skip)]
    pub steps: Vec<Step>,
    /// Each routine that goes on, with the version that was looked at.
    #[serde(skip)]
    pub hashes: BTreeMap<String, String>,
}

const EFFECTS: [Effect; 9] = [
    Effect::Read,
    Effect::Fetch,
    Effect::Write,
    Effect::Act,
    Effect::Send,
    Effect::Publish,
    Effect::Spend,
    Effect::Delete,
    Effect::Admin,
];
/// The lead agent, as the plan names it.
const LEAD: &str = "Chausar";

fn powers(level: Autonomy) -> (Vec<Effect>, Vec<Effect>) {
    EFFECTS.into_iter().partition(|e| by_level(level, *e) == Rule::Allow)
}

pub async fn look(c: &Ctx, id: &str) -> Result<Preview> {
    let ws = c.workspace()?.to_string();
    let (r, made) = c.read(|db| Ok((plan::row(db, &ws, id)?, super::made(db, id)?)))?;
    if r.state == PlanState::Paused {
        return goes_on(c, r, &made).await;
    }
    let mut unsettled: Vec<Unsettled> =
        r.body.missing().into_iter().map(|section| Unsettled::Section { section }).collect();
    let mut steps = vec![];
    let mut from = None;
    if let Some(p) = &r.body.playbook
        && !made.iter().any(|m| m.kind == Kind::Playbook)
        && let Some((view, step)) = ready_made(c, p, &r.body.answers, &mut unsettled).await?
    {
        from = Some(view);
        steps.extend(step);
    }
    steps.extend(parts::new(&r.body, &made));

    let lead = Lead::find(c).await?;
    let first_done = first_is_done(c, &made).await?;
    let taken = c.call("agents.list", json!({})).await?;
    let mut items = vec![];
    for s in &steps {
        if let Make::Agent(a) = &s.make
            && taken
                .as_array()
                .into_iter()
                .flatten()
                .any(|x| x["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(a.name.trim())))
        {
            unsettled.push(Unsettled::NameTaken { name: a.name.clone() });
        }
        items.extend(item(c, s, lead.level, first_done).await?);
    }
    if r.body.figures.as_ref().is_some_and(|f| f.price.on.basis == figures::Basis::Estimate) {
        unsettled.push(Unsettled::Price);
    }
    for x in &r.body.parts.connections {
        connection(c, &x.connector, &x.why, &mut unsettled).await?;
    }
    let leads = items.iter().any(|i| i.who.as_deref() == Some(LEAD));
    let rules = rules(c, leads.then_some(&lead))?;
    let can = unsettled.iter().all(|u| !u.stops())
        && !steps.is_empty()
        && matches!(r.state, PlanState::Ready | PlanState::Active);
    let said = json!({ "plan": r.id, "version": r.version, "steps": steps, "items": items, "playbook": from, "rules": rules });
    Ok(Preview {
        plan_id: r.id,
        version: r.version,
        goes_on: false,
        items,
        playbook: from,
        rules,
        unsettled,
        can,
        fingerprint: hex::encode(Sha256::digest(said.to_string())),
        steps,
        hashes: BTreeMap::new(),
    })
}

struct Lead {
    id: String,
    level: Autonomy,
}
impl Lead {
    async fn find(c: &Ctx) -> Result<Lead> {
        let l = c.call("agents.lead", json!({})).await?;
        Ok(Lead {
            id: l["id"].as_str().unwrap_or_default().into(),
            level: serde_json::from_value(l["autonomy"].clone()).unwrap_or_default(),
        })
    }
}
/// Work that waits for the first piece starts at once when that is done already.
async fn first_is_done(c: &Ctx, made: &[Made]) -> Result<bool> {
    let Some(m) = made.iter().find(|m| m.kind == Kind::FirstTask) else { return Ok(false) };
    Ok(c.call("tasks.get", json!({ "id": m.id })).await.is_ok_and(|t| t["state"] == "done"))
}

async fn item(c: &Ctx, s: &Step, lead: Autonomy, first_done: bool) -> Result<Option<Item>> {
    let level = |who: &str| if who.eq_ignore_ascii_case(LEAD) { lead } else { Autonomy::Prepare };
    let name = |who: &Option<String>| match who {
        Some(w) if !w.eq_ignore_ascii_case(LEAD) => w.clone(),
        _ => LEAD.to_string(),
    };
    let (who, when, starts, (by_itself, asks)) = match &s.make {
        Make::Playbook { .. } => return Ok(None),
        Make::Agent(_) => (None, None, Starts::WhenAsked, powers(Autonomy::Prepare)),
        // A draft does nothing; letting it run is a decision of its own.
        Make::Workflow(_) => (None, None, Starts::WhenPublished, (vec![], vec![Effect::Admin])),
        Make::Dashboard(_) => (None, None, Starts::Never, (vec![Effect::Read], vec![])),
        Make::Routine(r) => {
            let words = c.call("routines.schedule_preview", json!({ "cron": r.cron })).await?;
            let when = words["words"].as_str().unwrap_or(&r.cron).to_string();
            let who = name(&r.agent);
            let powers = powers(level(&who));
            (Some(who), Some(when), Starts::AtTimes, powers)
        }
        Make::FirstTask(t) => {
            let who = name(&t.agent);
            let powers = powers(level(&who));
            (Some(who), None, Starts::AtOnce, powers)
        }
        Make::Task(t) if t.who == "you" => (Some(t.who.clone()), None, Starts::Never, (vec![], vec![])),
        Make::Task(t) => {
            let starts = if first_done { Starts::AtOnce } else { Starts::AfterFirst };
            let who = name(&Some(t.who.clone()));
            let powers = powers(level(&who));
            (Some(who), None, starts, powers)
        }
    };
    let schedule = match &s.make {
        Make::Routine(r) => Some(json!({ "cron": r.cron })),
        _ => None,
    };
    Ok(Some(Item {
        kind: s.kind(),
        title: read::visible(&s.title),
        shown: read::of_step(c, s).await?,
        starts,
        who: who.map(|w| read::visible(&w)),
        when,
        schedule,
        by_itself,
        asks,
    }))
}

/// What a paused plan goes on with: its routines as they are now, whoever changed them since, and
/// its agents with the work that waits for them.
async fn goes_on(c: &Ctx, r: plan::Row, made: &[Made]) -> Result<Preview> {
    let lead = Lead::find(c).await?;
    let names = c.call("agents.list", json!({})).await?;
    let name = |id: &Value| {
        let a = names.as_array().into_iter().flatten().find(|a| a["id"] == *id);
        a.and_then(|a| a["name"].as_str()).unwrap_or(LEAD).to_string()
    };
    let work = c.call("tasks.list", json!({ "limit": 500 })).await?;
    let (mut items, mut hashes, mut leads) = (vec![], BTreeMap::new(), false);
    for m in made {
        match m.kind {
            Kind::Routine => {
                let Ok(now) = c.call("routines.get", json!({ "id": m.id })).await else { continue };
                if now["state"] != "paused" {
                    continue;
                }
                let part = r.body.parts.routines.iter().find(|p| parts::key("routine", &p.title) == m.key);
                let who = &now["do"]["agent_id"];
                let its_lead = who.is_null() || *who == json!(lead.id);
                leads |= its_lead;
                let level = if its_lead { lead.level } else { level_of(&names, who) };
                let words = c.call("routines.schedule_preview", now["schedule"].clone()).await?;
                let (by_itself, asks) = powers(level);
                items.push(Item {
                    kind: Kind::Routine,
                    title: read::visible(now["title"].as_str().unwrap_or(&m.title)),
                    shown: read::of_routine(&now, part.map(|p| p.asks.as_str()), &name(who)),
                    starts: Starts::AtTimes,
                    who: Some(read::visible(&name(who))),
                    when: words["words"].as_str().map(str::to_string),
                    schedule: Some(now["schedule"].clone()),
                    by_itself,
                    asks,
                });
                hashes.insert(m.id.clone(), now["hash"].as_str().unwrap_or_default().to_string());
            }
            Kind::Agent => {
                let Ok(a) = c.call("agents.get", json!({ "id": m.id })).await else { continue };
                if a["state"] != "paused" {
                    continue;
                }
                let waits = work.as_array().into_iter().flatten().filter(|t| {
                    t["agent_id"] == json!(m.id)
                        && matches!(t["state"].as_str(), Some("todo" | "waiting" | "working" | "stuck"))
                });
                let waits: Vec<&str> = waits.filter_map(|t| t["title"].as_str()).collect();
                let text = |k: &str| a[k].as_str().unwrap_or_default().trim().to_string();
                // Read like a new one, with every setting it has now: any of them may have changed.
                let mut shown = read::of_call(c, "agents.create", &a).await?;
                if !waits.is_empty() {
                    shown.insert(0, Shown::new("Goes on with", waits.join("\n")));
                }
                let (by_itself, asks) = powers(level_of(&names, &a["id"]));
                items.push(Item {
                    kind: Kind::Agent,
                    title: read::visible(&text("name")),
                    shown: read::all_marked(shown),
                    starts: if waits.is_empty() { Starts::WhenAsked } else { Starts::AtOnce },
                    who: None,
                    when: None,
                    schedule: None,
                    by_itself,
                    asks,
                });
            }
            _ => {}
        }
    }
    let rules = rules(c, leads.then_some(&lead))?;
    let said =
        json!({ "goes_on": r.id, "version": r.version, "items": items, "rules": rules, "hashes": hashes });
    Ok(Preview {
        plan_id: r.id,
        version: r.version,
        goes_on: true,
        items,
        playbook: None,
        rules,
        unsettled: vec![],
        can: true,
        fingerprint: hex::encode(Sha256::digest(said.to_string())),
        steps: vec![],
        hashes,
    })
}
fn level_of(agents: &Value, id: &Value) -> Autonomy {
    let a = agents.as_array().into_iter().flatten().find(|a| a["id"] == *id);
    a.and_then(|a| serde_json::from_value(a["autonomy"].clone()).ok()).unwrap_or_default()
}

/// The playbook with its answers, and the step that adds it unless it is here already.
async fn ready_made(
    c: &Ctx,
    id: &str,
    answers: &std::collections::BTreeMap<String, Value>,
    unsettled: &mut Vec<Unsettled>,
) -> Result<Option<(FromPlaybook, Option<Step>)>> {
    let Some((fit, path)) = playbook::find(c, id).await? else {
        unsettled.push(Unsettled::Playbook { why: format!("There is no playbook called {id} any more.") });
        return Ok(None);
    };
    if fit.installed {
        return Ok(None);
    }
    let p = c.call("playbooks.preview", json!({ "path": path, "answers": answers })).await?;
    let get = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    let ask = |q: &Value, wrong| {
        let (name, question) = (get(q, "id"), get(q, "question"));
        Unsettled::Question { name, question, ask: q.clone(), wrong }
    };
    unsettled.extend(p["questions"].as_array().into_iter().flatten().map(|q| ask(q, None)));
    // A wrong answer is told by the name of its question, sometimes with a reason. A person answers the
    // question once more; the name alone would tell them nothing.
    let wrong = playbook::texts(&p["invalid"]);
    let mut refused = playbook::texts(&p["plan"]["refusals"]);
    if !wrong.is_empty() {
        let all = c.call("playbooks.preview", json!({ "path": path, "answers": {} })).await?;
        for w in wrong {
            let name = w.split(':').next().unwrap_or_default().to_string();
            match all["questions"].as_array().into_iter().flatten().find(|q| q["id"] == json!(name)) {
                Some(q) => {
                    let was = answers.get(&name).map(|v| v.as_str().map_or(v.to_string(), str::to_string));
                    unsettled.push(ask(q, was));
                }
                None => refused.push(w),
            }
        }
    }
    unsettled.extend(refused.into_iter().map(|why| Unsettled::Playbook { why }));
    for x in p["plan"]["connections"].as_array().into_iter().flatten().filter(|x| x["optional"] != true) {
        connection(c, &get(x, "connector"), &get(x, "why"), unsettled).await?;
    }
    let input = json!({ "path": path, "answers": answers, "fingerprint": get(&p, "fingerprint") });
    let shown = match read::of_call(c, "playbooks.install", &input).await {
        Ok(all) => all,
        Err(e) => {
            unsettled.push(Unsettled::Playbook { why: e.message });
            vec![]
        }
    };
    let view = FromPlaybook {
        id: fit.id.clone(),
        title: read::visible(&fit.title),
        shown,
        check_before_relying: fit.check_before_relying,
    };
    let step = Step {
        key: parts::key("playbook", &fit.id),
        title: fit.title,
        make: Make::Playbook {
            id: fit.id,
            path,
            answers: answers.clone(),
            fingerprint: get(&p, "fingerprint"),
        },
    };
    Ok(Some((view, Some(step))))
}

/// Not connected yet: named once, with what it is for.
async fn connection(c: &Ctx, id: &str, why: &str, unsettled: &mut Vec<Unsettled>) -> Result<()> {
    if c.k.ops().get("connections.list").is_none()
        || unsettled.iter().any(|u| matches!(u, Unsettled::Connection { connector, .. } if connector == id))
    {
        return Ok(());
    }
    let all = c.call("connections.list", json!({ "connector": id })).await.unwrap_or_default();
    if all.as_array().into_iter().flatten().any(|x| x["state"] == "ready") {
        return Ok(());
    }
    let about = c.call("connectors.get", json!({ "id": id })).await.unwrap_or_default();
    let title = ["title", "name"].iter().find_map(|k| about[k].as_str()).unwrap_or(id).to_string();
    unsettled.push(Unsettled::Connection { connector: id.into(), title, why: why.into() });
    Ok(())
}

/// What holds for whoever would work here, so that "asks you first" is never said of something that
/// a rule lets through.
fn rules(c: &Ctx, lead: Option<&Lead>) -> Result<Vec<RuleSeen>> {
    let all = read::rules(c, lead.map(|l| l.id.as_str()))?;
    all.iter().map(|p| Ok(RuleSeen { title: read::visible(&p.title), shown: read::of_rule(c, p)? })).collect()
}
