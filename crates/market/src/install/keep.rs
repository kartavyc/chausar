//! What the owner set is the owner's (safety finding 42). Pausing, switching on, updating, going back
//! and installing again never undo what the owner narrowed: a permission's rule, whom and what it
//! covers and its limits, an agent's autonomy and tools. The narrower of the two always stays; what a
//! package wants beyond it is said, as before and after, and not applied. Every sentence here is
//! written from the rule itself, never from a package's title.

use super::plan::ItemKind;
use chausar_kernel::policy::{self, Autonomy, Limits, Policy, PolicyInput, Rule, Scope};
use chausar_kernel::{Ctx, Money};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Every standing permission of this workspace, by id, as it is now.
pub fn policies(c: &Ctx) -> BTreeMap<String, Policy> {
    let Ok(ws) = c.workspace().map(str::to_string) else { return BTreeMap::new() };
    c.read(|db| policy::list(db, &ws)).unwrap_or_default().into_iter().map(|p| (p.id.clone(), p)).collect()
}

fn rank(r: Rule) -> u8 {
    match r {
        Rule::Allow => 0,
        Rule::Ask => 1,
        Rule::Deny => 2,
    }
}

/// The narrower of two lists where empty means everything.
fn fewer(live: &[String], pkg: &[String]) -> Vec<String> {
    match (live.is_empty(), pkg.is_empty()) {
        (true, _) => pkg.to_vec(),
        (_, true) => live.to_vec(),
        _ => {
            let both: Vec<String> =
                live.iter().filter(|x| pkg.contains(x) || pkg.iter().any(|p| p == "*")).cloned().collect();
            let both: Vec<String> = if live.iter().any(|x| x == "*") { pkg.to_vec() } else { both };
            // Nothing in common: the owner's list stays, it never becomes "everything".
            if both.is_empty() { live.to_vec() } else { both }
        }
    }
}

/// The wider of two lists where empty means everything: for a rule that forbids.
fn more(live: &[String], pkg: &[String]) -> Vec<String> {
    if live.is_empty() || pkg.is_empty() {
        return vec![];
    }
    let mut out = live.to_vec();
    out.extend(pkg.iter().filter(|x| !live.contains(x)).cloned());
    out
}

fn least<T: Clone>(a: &Option<T>, b: &Option<T>, lt: impl Fn(&T, &T) -> bool) -> Option<T> {
    match (a, b) {
        (Some(x), Some(y)) => Some(if lt(x, y) { x.clone() } else { y.clone() }),
        (Some(x), None) | (None, Some(x)) => Some(x.clone()),
        (None, None) => None,
    }
}

/// The first is the one to keep. In another currency the two cannot be compared, so the owner's
/// limit (always the first) stays.
fn money_lt(a: &Money, b: &Money) -> bool {
    a.currency != b.currency || a.minor <= b.minor
}

fn tighter(a: &Limits, b: &Limits) -> Limits {
    Limits {
        max_each: least(&a.max_each, &b.max_each, money_lt),
        max_per_day: least(&a.max_per_day, &b.max_per_day, money_lt),
        max_per_month: least(&a.max_per_month, &b.max_per_month, money_lt),
        count_per_day: least(&a.count_per_day, &b.count_per_day, |x, y| x <= y),
        hours: a.hours.or(b.hours),
        expires_at: least(&a.expires_at, &b.expires_at, |x, y| x <= y),
    }
}

/// A scope made narrower (`narrow`, for allow and ask) or wider (for a rule that forbids).
fn scope_by(live: &Scope, pkg: &Scope, narrow: bool) -> Scope {
    let f = if narrow { fewer } else { more };
    let effects = match (live.effects.is_empty(), pkg.effects.is_empty(), narrow) {
        (true, _, true) => pkg.effects.clone(),
        (_, true, true) => live.effects.clone(),
        (false, false, true) => {
            let both: Vec<_> = live.effects.iter().filter(|e| pkg.effects.contains(e)).copied().collect();
            if both.is_empty() { live.effects.clone() } else { both }
        }
        (true, _, false) | (_, true, false) => vec![],
        (false, false, false) => {
            let mut out = live.effects.clone();
            out.extend(pkg.effects.iter().filter(|e| !live.effects.contains(e)));
            out
        }
    };
    Scope {
        tools: f(&live.tools, &pkg.tools),
        effects,
        agent_ids: f(&live.agent_ids, &pkg.agent_ids),
        workflow_ids: f(&live.workflow_ids, &pkg.workflow_ids),
        connectors: f(&live.connectors, &pkg.connectors),
        recipients: f(&live.recipients, &pkg.recipients),
        object_ids: f(&live.object_ids, &pkg.object_ids),
    }
}

/// What a permission becomes when a package saves it over what the owner has: the narrower of the
/// two, and, when the package wanted more, that said as before and after.
pub fn narrower(live: &Policy, pkg: &PolicyInput) -> (PolicyInput, Option<String>) {
    let out = if rank(live.rule) != rank(pkg.rule) {
        // The stricter rule stays, as it is.
        if rank(live.rule) > rank(pkg.rule) {
            PolicyInput {
                title: pkg.title.clone(),
                rule: live.rule,
                scope: live.scope.clone(),
                limits: live.limits.clone(),
                enabled: live.enabled,
            }
        } else {
            PolicyInput { enabled: live.enabled, ..pkg.clone() }
        }
    } else if live.rule == Rule::Deny {
        PolicyInput {
            title: pkg.title.clone(),
            rule: Rule::Deny,
            scope: scope_by(&live.scope, &pkg.scope, false),
            limits: live.limits.clone(),
            enabled: live.enabled,
        }
    } else {
        PolicyInput {
            title: pkg.title.clone(),
            rule: live.rule,
            scope: scope_by(&live.scope, &pkg.scope, true),
            limits: tighter(&live.limits, &pkg.limits),
            enabled: live.enabled,
        }
    };
    let wanted = policy::describe(pkg.rule, &pkg.scope, &pkg.limits);
    let got = policy::describe(out.rule, &out.scope, &out.limits);
    let note = (wanted != got).then(|| {
        format!(
            "It asks for more than you set. You have: {} It asks for: {} Nothing was widened; change it in Permissions if you agree.",
            policy::describe(live.rule, &live.scope, &live.limits),
            wanted
        )
    });
    (out, note)
}

fn level(v: &Value) -> Option<Autonomy> {
    serde_json::from_value(v.clone()).ok()
}

/// An agent saved again by a package keeps the owner's lower autonomy and fewer tools.
pub async fn agent(c: &Ctx, id: &str, input: &mut Value) -> Option<String> {
    let live = c.call("agents.get", json!({"id": id})).await.ok()?;
    let mut notes = vec![];
    if let (Some(now), Some(wants)) = (level(&live["autonomy"]), level(&input["autonomy"]))
        && wants > now
    {
        input["autonomy"] = live["autonomy"].clone();
        notes.push(format!(
            "autonomy {} (it asks for {})",
            words(&live["autonomy"]),
            words(&wants_value(wants))
        ));
    }
    let strings = |v: &Value| -> Vec<String> {
        v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
    };
    if input.get("tools").is_some() {
        let (now, wants) = (strings(&live["tools"]), strings(&input["tools"]));
        let kept: Vec<String> = if now.iter().any(|t| t == "*") {
            wants.clone()
        } else if wants.iter().any(|t| t == "*") {
            now.clone()
        } else {
            wants.iter().filter(|t| now.contains(t)).cloned().collect()
        };
        if kept.len() < wants.len() || wants.iter().any(|t| t == "*") && !now.iter().any(|t| t == "*") {
            let extra: Vec<&String> = wants.iter().filter(|t| !kept.contains(t)).collect();
            input["tools"] = json!(kept);
            notes.push(format!(
                "its tools as you set them (it asks for {} as well)",
                extra.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
            ));
        }
    }
    (!notes.is_empty()).then(|| {
        format!(
            "Kept as you set it: {}. Nothing was widened; change it on the agent if you agree.",
            notes.join("; ")
        )
    })
}

fn wants_value(a: Autonomy) -> Value {
    serde_json::to_value(a).unwrap_or_default()
}

fn words(v: &Value) -> String {
    v.as_str().unwrap_or_default().replace('_', " ")
}

// ---- What a person changed after the install stays as they left it (safety finding 55). ----

/// Every kind of part a playbook makes, each decided in `reading`.
pub const KINDS: [ItemKind; 7] = [
    ItemKind::ObjectType,
    ItemKind::Skill,
    ItemKind::Agent,
    ItemKind::Workflow,
    ItemKind::Routine,
    ItemKind::Dashboard,
    ItemKind::Permission,
];

/// How a kind of part is read back, and whether it can act or reach further when it is new.
/// Every kind is decided here; a kind added later does not build until it is.
pub struct Reading {
    /// The operation that reads one, by `id` (or `name` for a record type).
    pub op: &'static str,
    pub by_name: bool,
    /// The fields a person can change; anything else (times, counters, versions) is left out.
    /// Empty: everything the operation returns but times.
    pub fields: &'static [&'static str],
    /// Switched on and off with the playbook.
    pub switches: bool,
    /// When an update adds one, it starts switched off and is named in the question.
    pub reaches: bool,
}

pub fn reading(kind: ItemKind) -> Reading {
    match kind {
        ItemKind::ObjectType => {
            Reading { op: "objects.type_get", by_name: true, fields: &[], switches: false, reaches: false }
        }
        ItemKind::Skill => Reading {
            op: "skills.get",
            by_name: false,
            fields: &["name", "description", "state", "current"],
            switches: false,
            reaches: false,
        },
        ItemKind::Agent => Reading {
            op: "agents.get",
            by_name: false,
            fields: &[
                "name",
                "role",
                "description",
                "instructions",
                "personality",
                "model",
                "effort",
                "autonomy",
                "tools",
                "skills",
                "network",
                "extra_dirs",
                "budget",
                "notify",
                "plan_first",
                "steer",
            ],
            switches: false,
            reaches: true,
        },
        ItemKind::Workflow => Reading {
            op: "workflows.get",
            by_name: false,
            fields: &["title", "description", "definition"],
            switches: true,
            reaches: true,
        },
        ItemKind::Routine => Reading {
            op: "routines.get",
            by_name: false,
            fields: &["title", "schedule", "quiet", "check", "do", "catch_up"],
            switches: true,
            reaches: true,
        },
        ItemKind::Dashboard => Reading {
            op: "dashboards.get",
            by_name: false,
            fields: &["title", "pages", "schedule", "published"],
            switches: false,
            reaches: false,
        },
        ItemKind::Permission => {
            Reading { op: "permissions.list", by_name: false, fields: &[], switches: true, reaches: true }
        }
    }
}

/// A part as it is now: what a person can change in it, and whether it is on.
pub struct Live {
    pub content: String,
    pub on: Option<bool>,
    pub revision: Option<u32>,
}

fn timeless(v: &Value) -> Value {
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(k, _)| {
                    !k.ends_with("_at") && !matches!(k.as_str(), "id" | "workspace_id" | "hash" | "revision")
                })
                .map(|(k, x)| (k.clone(), timeless(x)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(timeless).collect()),
        x => x.clone(),
    }
}

fn digest(v: &Value) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(v.to_string().as_bytes()))
}

/// Review must see the same saved version whoever asks. An agent's normal skills.get
/// deliberately hides drafts and unassigned skills. For that case take a fixed, workspace-only
/// inventory and compare locally. Neither an operation nor an argument from a package runs
/// with extra authority. Keep the contents private here, including during a dry run.
async fn review_skill(c: &Ctx, key: &str, by_name: bool) -> Option<Value> {
    let matches = |s: &Value| {
        if by_name {
            s["name"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(key))
        } else {
            s["id"] == key
        }
    };
    if c.actor.agent_id().is_none() {
        let s = c.call("skills.get", json!({"id": key})).await.ok()?;
        return matches(&s).then_some(s);
    }
    let review = c.k.ctx(chausar_kernel::Actor::system("market"), Some(c.workspace().ok()?));
    let Value::Array(all) = review.call("skills.list", json!({})).await.ok()? else { return None };
    all.into_iter().find(matches)
}

pub(super) async fn name_taken(c: &Ctx, item: &super::plan::Item) -> bool {
    review_skill(c, &item.title, true).await.is_some_and(|s| s["origin"] != item.input["origin"])
}

/// The part as it is now, or `None` when it is gone (removed, archived).
pub async fn live(c: &Ctx, kind: ItemKind, id: &str) -> Option<Live> {
    let r = reading(kind);
    if kind == ItemKind::Permission {
        let p = policies(c).remove(id)?;
        let v = json!({"title": p.title, "rule": p.rule, "scope": p.scope, "limits": p.limits});
        return Some(Live { content: digest(&v), on: Some(p.enabled), revision: None });
    }
    let input = if r.by_name { json!({"name": id}) } else { json!({"id": id}) };
    let v = if kind == ItemKind::Skill {
        review_skill(c, id, false).await?
    } else if kind == ItemKind::Agent && c.actor.agent_id().is_some() {
        // An agent may request removal without permission to inspect other agents.
        // Compare the workspace's saved profile privately, exposing only its stamp.
        let review = c.k.ctx(chausar_kernel::Actor::system("market"), Some(c.workspace().ok()?));
        review.call("agents.get", json!({"id": id})).await.ok()?
    } else {
        c.call(r.op, input).await.ok()?
    };
    let state = v["state"].as_str().unwrap_or_default();
    if matches!(state, "archived" | "removed") {
        return None;
    }
    let picked = if r.fields.is_empty() {
        timeless(&v)
    } else {
        Value::Object(r.fields.iter().map(|f| (f.to_string(), timeless(&v[*f]))).collect())
    };
    let on = r.switches.then_some(matches!(state, "live" | "active" | "failing"));
    let revision = v["revision"].as_u64().and_then(|n| u32::try_from(n).ok());
    Some(Live { content: digest(&picked), on, revision })
}

/// What a part looks like right after the playbook saved it.
pub async fn stamp(c: &Ctx, kind: ItemKind, id: &str) -> Option<String> {
    live(c, kind, id).await.map(|l| l.content)
}

/// Whether the owner made a skill theirs. Not when what is in use or waiting is still word for word
/// what the playbook brought: putting it to use, or an agent's proposal beside it, changes nothing.
pub async fn skill_is_theirs(c: &Ctx, p: &super::run::Placed) -> bool {
    let Some(id) = p.id.as_deref() else { return false };
    match review_skill(c, id, false).await {
        Some(s) => !["current", "proposed"].iter().any(|v| as_brought(&s[*v], &p.item.input)),
        None => true,
    }
}
pub(crate) fn as_brought(v: &Value, i: &Value) -> bool {
    let text = |x: &Value, k: &str| x[k].as_str().unwrap_or_default().trim().to_string();
    let files = |x: &Value| x["files"].as_array().cloned().unwrap_or_default();
    v.is_object() && ["body", "description"].iter().all(|k| text(v, k) == text(i, k)) && files(v) == files(i)
}

/// The version of a playbook's skill that waits, when it is word for word what the playbook brought:
/// switching the playbook on puts it to use. One an agent or the owner wrote since is not touched.
pub async fn skill_waiting(c: &Ctx, p: &super::run::Placed) -> Option<u64> {
    let s = review_skill(c, p.id.as_deref()?, false).await?;
    // Put aside by the owner, it stays so.
    let aside = s["state"] == "off";
    s["proposed"]["version"].as_u64().filter(|_| !aside && as_brought(&s["proposed"], &p.item.input))
}
