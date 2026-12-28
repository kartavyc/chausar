//! What the owner reads before a playbook is installed, updated or switched on
//! (docs/design/what-a-yes-covers.md, safety finding 56): who made it, what it adds and what each
//! part may do and reach, which of its rules let things happen without asking (first, each with
//! its limit), which accounts it uses, and what starts at once and what starts off. Read from the
//! files and the plan the install itself runs; the whole is tied to their fingerprint. What cannot
//! be read refuses.

use super::plan::{self, ItemKind, Plan};
use super::run::{self, ItemStatus, Source};
use super::{grants, keep, lease, update};
use crate::format::{PermissionRule, Playbook};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Ctx, Error, Result};
use serde_json::Value;
use std::collections::BTreeMap;

fn answers_of(v: &Value) -> BTreeMap<String, Value> {
    v.get("answers").and_then(Value::as_object).map(|m| m.clone().into_iter().collect()).unwrap_or_default()
}

fn source_of(v: &Value) -> Result<Source> {
    serde_json::from_value(v.clone()).map_err(|_| Error::invalid("Give a playbook folder or its files."))
}

/// Who made it and where it came from. The publisher is what the files say about themselves.
fn made(pb: &Playbook, how: &Value) -> String {
    let from = match how["kind"].as_str() {
        Some("folder") => format!("from the folder {}", how["path"].as_str().unwrap_or_default()),
        _ => "given as files in this request, not from a marketplace".into(),
    };
    format!(
        "{} {}, made by {} (as its own files say), {from}",
        pb.manifest.title, pb.manifest.version, pb.manifest.publisher.name
    )
}

/// A tool and what it really does.
fn tool(c: &Ctx, pb: &Playbook, t: &str) -> String {
    match grants::effect_of(&c.k, pb, t) {
        Some(e) => format!("{t} ({})", grants::effect_words(e)),
        None => format!("{t} (not known to this Chausar)"),
    }
}

/// A schedule in words, read back by the routines' own operation.
async fn when(c: &Ctx, s: &Value) -> String {
    match c.call("routines.schedule_preview", s.clone()).await {
        Ok(v) => v["words"].as_str().map(str::to_string).unwrap_or_else(|| s.to_string()),
        Err(_) => s.to_string(),
    }
}

/// What each permission allows, those that let things happen without asking first.
fn rules(c: &Ctx, pb: &Playbook, answers: &BTreeMap<String, Value>) -> Vec<Shown> {
    let g = grants::grants(&c.k, pb, answers);
    let mut out: Vec<Shown> = g
        .iter()
        .filter(|g| g.rule == PermissionRule::Allow)
        .map(|g| Shown::new("Allows without asking you", g.says.clone()))
        .collect();
    out.extend(
        g.iter().filter(|g| g.rule != PermissionRule::Allow).map(|g| Shown::new("Rule", g.says.clone())),
    );
    out
}

/// Every part the plan makes, in words: agents with what they may do and reach, routines with when
/// they run, workflows, what can reach outside, records, skills and dashboards, and the accounts.
async fn parts(c: &Ctx, pb: &Playbook, p: &Plan, answers: &BTreeMap<String, Value>) -> Vec<Shown> {
    let mut out = vec![];
    // What can act without asking comes first: agents that act within limits, then routines,
    // which run by themselves once on (safety finding 75).
    let first = |i: &&plan::Item| match i.kind {
        ItemKind::Agent if i.input["autonomy"].as_str() == Some("within_limits") => 0,
        ItemKind::Routine => 1,
        _ => 2,
    };
    let mut items: Vec<&plan::Item> = p.items.iter().collect();
    items.sort_by_key(first);
    for i in items {
        // The author's own sentences, whole, marked as theirs.
        let theirs = |label: String, text: &str| Shown { written: true, ..Shown::new(label, text) };
        let s = match i.kind {
            ItemKind::Agent => {
                let tools: Vec<String> = i.input["tools"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|t| tool(c, pb, t))
                    .collect();
                let may = if tools.is_empty() {
                    "every tool its permissions allow".to_string()
                } else {
                    tools.join("; ")
                };
                let level = i.input["autonomy"].as_str().unwrap_or("prepare").replace('_', " ");
                out.push(Shown::new(
                    "Agent",
                    format!(
                        "{}: works at \"{level}\"; may use {may}; the commands it runs have no internet",
                        i.title
                    ),
                ));
                theirs(
                    format!("What {} is told", i.title),
                    i.input["instructions"].as_str().unwrap_or("(no instructions)"),
                )
            }
            ItemKind::Routine => {
                let runs = when(c, &i.input["schedule"]).await;
                // What it really does and checks, from its definition, not its description.
                for (what, call) in [("Checks first", &i.input["check"]), ("Does", &i.input["do"])] {
                    if !call.is_null() {
                        out.push(Shown::new(what, format!("{}: {}", i.title, call_words(call))));
                    }
                }
                out.push(Shown::new("Routine", format!("{}: {runs}", i.title)));
                theirs(format!("{}, as its author describes it", i.title), &i.summary)
            }
            ItemKind::Workflow => {
                // Where data can go, step by step, from the steps as written (safety finding 69).
                out.extend(steps(&i.title, &i.input["definition"]));
                out.push(Shown::new("Workflow", i.title.clone()));
                theirs(format!("{}, as its author describes it", i.title), &i.summary)
            }
            ItemKind::ObjectType => Shown::new("Records", format!("{}: {}", i.title, i.summary)),
            ItemKind::Skill => {
                out.push(Shown::new("Skill", i.title.clone()));
                if keep::name_taken(c, i).await {
                    let line = format!(
                        "You have a skill called \"{}\" already. It stays as it is; this one gets a name beside it.",
                        i.title
                    );
                    out.push(Shown::new("Beside yours", line));
                }
                out.extend(skill(i));
                continue;
            }
            ItemKind::Dashboard => Shown::new("Dashboard", i.title.clone()),
            // Said with the rules, from the rule itself.
            ItemKind::Permission => continue,
        };
        out.push(s);
    }
    for o in &p.outside {
        let asks = if o.asks {
            "asks you each time unless a rule above allows it"
        } else {
            "a rule above allows it"
        };
        out.push(Shown::new(
            "Reaches outside",
            format!("{}, used by {}: {asks}", tool(c, pb, &o.tool), o.used_by.join(", ")),
        ));
    }
    for q in pb.manifest.parameters.iter().filter(|q| q.kind == crate::format::ParamKind::Connection) {
        let id = answers.get(&q.id).and_then(Value::as_str).unwrap_or_default();
        let label = match c.call("connections.get", serde_json::json!({"id": id})).await {
            Ok(v) => v["label"].as_str().or(v["name"].as_str()).unwrap_or(id).to_string(),
            Err(_) => format!("{id} (not found here)"),
        };
        out.push(Shown::new("Uses your account", format!("{}: {label}", q.question)));
    }
    for n in &p.connections {
        out.push(Shown::new("Needs", format!("{}: {}, {}", n.title, n.why, n.status)));
    }
    out
}

/// `playbooks.install`.
pub async fn install(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let (files, how) = source_of(&v)?.files()?;
    let pb = run::parse(&files)?;
    let answers = answers_of(&v);
    let p = plan::plan(&c.k, &pb, &answers);
    if !p.refusals.is_empty() {
        return Err(Error::invalid(format!(
            "This playbook asks for more than a playbook may: {}",
            p.refusals.join(" ")
        )));
    }
    let mut out = vec![Shown {
        digest: Some(grants::fingerprint(&files, &answers)),
        ..Shown::new("Playbook", made(&pb, &how))
    }];
    out.extend(rules(&c, &pb, &answers));
    out.extend(parts(&c, &pb, &p, &answers).await);
    out.push(Shown::new(
        "Starts",
        "Nothing starts now: everything is made switched off. Switching it on is a question of its own.",
    ));
    Ok(out)
}

/// `playbooks.update`: the version from and to, its rules, and what happens to each part, with
/// what the owner changed and what stays (the dry run's parts).
pub async fn update(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let mut i: update::UpdateInput = serde_json::from_value(v.clone())
        .map_err(|_| Error::invalid("Name the installation and the new version."))?;
    let _lease = lease::existing(&c, &i.installation, false)?;
    let (files, how) = i.source.files()?;
    i.source = Source { path: None, files: Some(files.clone()) };
    let dry = update::review(&c, i.clone()).await?;
    if !dry.conflicts.is_empty() {
        return Err(Error::invalid(format!(
            "Your changes and the new version differ in {}; settle them first.",
            dry.conflicts.iter().map(|x| x.file.clone()).collect::<Vec<_>>().join(", ")
        )));
    }
    let pb = run::parse(&files)?;
    let ws = c.workspace()?.to_string();
    let inst = c.read(|db| crate::store::get(db, &ws, &i.installation))?;
    let mut answers: BTreeMap<String, Value> = inst.answers.clone().into_iter().collect();
    answers.extend(i.answers.clone());
    let mut out = vec![
        Shown::new("Playbook", made(&pb, &how)),
        Shown {
            digest: Some(dry.fingerprint.clone()),
            ..Shown::change("Version", dry.from_version, dry.to_version)
        },
    ];
    out.extend(rules(&c, &pb, &answers).into_iter().filter(|s| s.label != "Rule"));
    if dry.parts.is_empty() {
        out.push(Shown::new("Changes", "Nothing changes in what it made."));
    }
    // Each part that changes, before and after, whole, from the definitions; what is on and goes on
    // in its new form first (safety finding 77).
    let next = plan::plan(&c.k, &pb, &answers);
    out.extend(differences(&c, &pb, &inst, &next.items, &dry.parts).await);
    Ok(out)
}

/// `playbooks.rollback`: the version it goes back to, and what that changes, as for an update.
pub async fn rollback(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let id = v["installation"].as_str().unwrap_or_default().to_string();
    let _lease = lease::existing(&c, &id, false)?;
    let (inst, back) = update::rollback_review(&c, &id).await?;
    let pb = run::parse(&back.previous.files)?;
    let mut out = vec![
        Shown::new("Playbook", inst.title.clone()),
        Shown {
            digest: Some(back.fingerprint),
            ..Shown::change("Version", inst.version.clone(), back.previous.version)
        },
    ];
    if back.parts.is_empty() {
        out.push(Shown::new("Changes", "Nothing changes in what it made."));
    }
    out.extend(differences(&c, &pb, &inst, &back.items, &back.parts).await);
    Ok(out)
}

/// What is different in a part beyond what `whole` says of it, setting by setting, so that nothing
/// that changes is passed over or said to stay as it is.
fn besides(kind: ItemKind, was: &Value, now: &Value, same_words: bool) -> (String, String) {
    let said: &[&str] = match kind {
        ItemKind::Agent => &["autonomy", "tools", "instructions"],
        ItemKind::Routine => &["schedule", "check", "do"],
        ItemKind::Workflow => &["definition"],
        ItemKind::Skill => &["body", "files"],
        ItemKind::Permission => &["policy"],
        _ => return (String::new(), String::new()),
    };
    let (mut b, mut a) = (String::new(), String::new());
    let none = serde_json::Map::new();
    let (w, n) = (was.as_object().unwrap_or(&none), now.as_object().unwrap_or(&none));
    let keys: std::collections::BTreeSet<&String> = w.keys().chain(n.keys()).collect();
    let words = |v: Option<&Value>| match v {
        None | Some(Value::Null) => "nothing".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    };
    for k in keys.into_iter().filter(|k| same_words || !said.contains(&k.as_str())) {
        if words(w.get(k)) != words(n.get(k)) && !matches!(k.as_str(), "id" | "hash" | "origin") {
            b.push_str(&format!("; {}: {}", k.replace('_', " "), words(w.get(k))));
            a.push_str(&format!("; {}: {}", k.replace('_', " "), words(n.get(k))));
        }
    }
    (b, a)
}

/// Each part that changes, before and after; what is on first.
async fn differences(
    c: &Ctx,
    pb: &Playbook,
    inst: &crate::store::Installation,
    next: &[plan::Item],
    parts: &[update::PartChange],
) -> Vec<Shown> {
    let old = run::items_of(inst);
    let (mut first, mut rest) = (vec![], vec![]);
    for p in parts {
        let was = old.iter().find(|o| o.item.key == p.key);
        let now = next.iter().find(|i| i.key == p.key);
        let name = format!("{} \"{}\"", kind(p.kind), p.title);
        match (p.what.as_str(), was, now) {
            ("updated", Some(w), Some(n)) => {
                let (mut before, mut after) = (whole(c, pb, &w.item).await, whole(c, pb, n).await);
                // A rule is saved only as far as it is not wider than it is now: say what is saved.
                if p.kind == ItemKind::Permission
                    && let (Some(l), Ok(pkg)) = (
                        w.id.as_ref().and_then(|id| keep::policies(c).remove(id)),
                        serde_json::from_value::<chausar_kernel::policy::PolicyInput>(
                            n.input["policy"].clone(),
                        ),
                    )
                {
                    let (narrow, note) = keep::narrower(&l, &pkg);
                    after = chausar_kernel::policy::describe(narrow.rule, &narrow.scope, &narrow.limits);
                    if let Some(note) = note {
                        after = format!("{after}. Not applied: {note}");
                    }
                }
                let (b, a) = besides(p.kind, &w.item.input, &n.input, before == after);
                before.push_str(&b);
                after.push_str(&a);
                if before == after {
                    rest.push(Shown::new("Stays as it is", name));
                    continue;
                }
                let on = inst.state == "active" && (w.active || p.kind == ItemKind::Agent);
                let acts = matches!(p.kind, ItemKind::Agent | ItemKind::Routine | ItemKind::Workflow);
                let label = if on && acts {
                    "Changes, and is off until you switch it on"
                } else if on {
                    "Runs from now on"
                } else {
                    "Changes"
                };
                let line = Shown { before: Some(before), ..Shown::new(label, format!("{name}: {after}")) };
                if on { first.push(line) } else { rest.push(line) }
            }
            ("offered", _, Some(n)) => rest.push(Shown::new(
                "Yours stays",
                format!(
                    "{name}: you changed it, so yours stays; the other version is only offered: {}",
                    whole(c, pb, n).await
                ),
            )),
            ("added" | "added_off", _, Some(n)) => {
                let label = if p.what == "added" { "New" } else { "New, starts off" };
                rest.push(Shown::new(label, format!("{name}: {}", whole(c, pb, n).await)));
            }
            ("taken_away", _, _) => rest.push(Shown::new("Goes", name)),
            ("stays_removed", _, _) => rest.push(Shown::new("Stays removed", name)),
            ("kept", _, _) => rest.push(Shown::new("Stays", format!("{name}: you changed it, so it stays"))),
            _ => rest.push(Shown::new("Changes", p.says.clone())),
        }
    }
    first.extend(rest);
    first
}

/// A part in words, whole, from its definition and never from its description: what it does, is
/// told, may use and how far it may go.
async fn whole(c: &Ctx, pb: &Playbook, i: &plan::Item) -> String {
    match i.kind {
        ItemKind::Agent => {
            let tools: Vec<String> = i.input["tools"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|t| tool(c, pb, t))
                .collect();
            let may = if tools.is_empty() {
                "every tool its permissions allow".to_string()
            } else {
                tools.join("; ")
            };
            format!(
                "works at \"{}\"; may use {may}; is told: {}",
                i.input["autonomy"].as_str().unwrap_or("prepare").replace('_', " "),
                i.input["instructions"].as_str().unwrap_or("(nothing)")
            )
        }
        ItemKind::Routine => {
            let mut w = when(c, &i.input["schedule"]).await;
            for (what, call) in [("checks first", &i.input["check"]), ("does", &i.input["do"])] {
                if !call.is_null() {
                    w.push_str(&format!("; {what}: {}", call_words(call)));
                }
            }
            w
        }
        ItemKind::Workflow => {
            let s: Vec<String> = steps(&i.title, &i.input["definition"])
                .into_iter()
                .map(|s| format!("{}: {}", s.label, s.text))
                .collect();
            if s.is_empty() { "no step that acts or sends".into() } else { s.join("\n") }
        }
        ItemKind::Skill => skill(i).iter().map(|s| s.text.clone()).collect::<Vec<_>>().join("\n\n"),
        ItemKind::Permission => {
            match serde_json::from_value::<chausar_kernel::policy::PolicyInput>(i.input["policy"].clone()) {
                Ok(p) => chausar_kernel::policy::describe(p.rule, &p.scope, &p.limits),
                Err(_) => i.input["policy"].to_string(),
            }
        }
        _ => i.input.to_string(),
    }
}

/// `playbooks.activate`: what switches on now, the rules that then let things happen without
/// asking first, and what stays off.
pub async fn activate(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let id = v["installation"].as_str().unwrap_or_default().to_string();
    let ws = c.workspace()?.to_string();
    let inst = c.read(|db| crate::store::get(db, &ws, &id))?;
    if !matches!(inst.state.as_str(), "installed" | "paused") {
        return Err(Error::invalid("Only a finished install that is not on can be switched on."));
    }
    let live = keep::policies(&c);
    let (mut free, mut rest, mut off) = (vec![], vec![], vec![]);
    for p in run::items_of(&inst).iter().filter(|p| p.status == ItemStatus::Done) {
        let Some(pid) = p.id.as_deref() else { continue };
        if p.item.kind == ItemKind::Skill && keep::skill_waiting(&c, p).await.is_some() {
            rest.push(Shown::new(
                "Put to use",
                format!("Skill \"{}\", by the agents it is given to", p.item.title),
            ));
            rest.extend(skill(&p.item));
            continue;
        }
        if !keep::reading(p.item.kind).switches {
            continue;
        }
        if keep::live(&c, p.item.kind, pid).await.is_none() {
            continue;
        }
        if p.held {
            off.push(Shown::new(
                "Stays off",
                format!("{} \"{}\": you turn it on yourself", kind(p.item.kind), p.item.title),
            ));
            continue;
        }
        let s = match p.item.kind {
            ItemKind::Permission => {
                let Some(l) = live.get(pid) else { continue };
                let says = chausar_kernel::policy::describe(l.rule, &l.scope, &l.limits);
                if l.rule == chausar_kernel::policy::Rule::Allow {
                    free.push(Shown::new("Allows without asking you", says));
                    continue;
                }
                Shown::new("Rule switched on", says)
            }
            ItemKind::Routine => {
                // As it stands now, which the owner may have changed since the install.
                let r = c.call("routines.get", serde_json::json!({"id": pid})).await.unwrap_or_default();
                let runs = match r["when"].as_str() {
                    Some(w) => w.to_string(),
                    None => when(&c, &p.item.input["schedule"]).await,
                };
                Shown::new("Starts running", format!("Routine \"{}\": {runs}", p.item.title))
            }
            ItemKind::Workflow => {
                rest.extend(steps(&p.item.title, &p.item.input["definition"]));
                Shown::new("Starts running", format!("Workflow \"{}\", when it is started", p.item.title))
            }
            k => Shown::new("Switched on", format!("{} \"{}\"", kind(k), p.item.title)),
        };
        rest.push(s);
    }
    let mut out = vec![Shown::new("Playbook", format!("{} {}", inst.title, inst.version))];
    out.extend(free);
    out.extend(rest);
    out.extend(off);
    Ok(out)
}

/// The label the removal's yes is held to; written out where the question is made too.
pub const TAKEN_AWAY: &str = "Taken away";

/// Each part a removal takes away, tied to how it looks now: one changed after the question was
/// shown is a different question. One a person changed since the playbook made it comes first.
pub(crate) async fn removal_items(
    c: &Ctx,
    inst: &crate::store::Installation,
) -> Vec<chausar_kernel::shown::Item> {
    let mut out = vec![];
    for p in run::items_of(inst).iter().filter(|p| p.status == ItemStatus::Done) {
        let (Some(_), Some(pid)) = (p.item.kind.removal(), p.id.as_deref()) else { continue };
        let now = keep::stamp(c, p.item.kind, pid).await;
        let changed = now.is_some() && p.base.is_some() && now != p.base;
        let detail = match p.item.kind {
            ItemKind::Agent | ItemKind::Workflow | ItemKind::Dashboard => "archived, so it stops working",
            _ => "removed",
        };
        out.push(chausar_kernel::shown::Item {
            id: pid.to_string(),
            version: now.unwrap_or_else(|| "not there any more".into()),
            name: format!("{} \"{}\"", kind(p.item.kind), p.item.title),
            detail: detail.into(),
            by: Some(if changed {
                "Changed since the playbook made it".into()
            } else {
                "As the playbook made it".into()
            }),
            person: changed,
        });
    }
    out
}

/// `playbooks.remove`: every part that goes, by kind and name, what happens to each, what a person
/// changed since, and what stays.
pub async fn remove(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let id = v["installation"].as_str().unwrap_or_default().to_string();
    let ws = c.workspace()?.to_string();
    let inst = c.read(|db| crate::store::get(db, &ws, &id))?;
    if !matches!(inst.state.as_str(), "installed" | "paused" | "failed") {
        return Err(Error::new(
            chausar_kernel::Code::NotAllowedNow,
            "Only a playbook that is not on and not busy can be removed. Pause it first.",
        ));
    }
    let items = removal_items(&c, &inst).await;
    let mut out = vec![Shown::new("Playbook", format!("{} {}", inst.title, inst.version))];
    out.extend(chausar_kernel::shown::all_of("Taken away", &items, None)?);
    let kept: Vec<String> = run::items_of(&inst)
        .iter()
        .filter(|p| p.status == ItemStatus::Done && p.item.kind.removal().is_none())
        .map(|p| p.item.title.clone())
        .collect();
    if !kept.is_empty() {
        out.push(Shown::new(
            "Stays",
            format!("These record types, with every record in them: {}", kept.join(", ")),
        ));
    }
    out.push(Shown::new(
        "After your yes",
        "The parts are taken away newest first. If one cannot be, the older ones stay and you are told which.",
    ));
    Ok(out)
}

/// `playbooks.resume`: every part not made yet, whole, as the install would show it, and that it is
/// made switched off.
pub async fn resume(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let id = v["installation"].as_str().unwrap_or_default().to_string();
    let ws = c.workspace()?.to_string();
    let inst = c.read(|db| crate::store::get(db, &ws, &id))?;
    if !matches!(inst.state.as_str(), "installed" | "paused" | "failed") {
        return Err(Error::new(
            chausar_kernel::Code::NotAllowedNow,
            "Only a playbook that is not on and not busy can carry on installing.",
        ));
    }
    let pb = run::parse(&inst.files)?;
    let answers: BTreeMap<String, Value> = inst.answers.clone().into_iter().collect();
    let mut out = vec![Shown {
        digest: Some(grants::fingerprint(&inst.files, &answers)),
        ..Shown::new("Playbook", format!("{} {}", inst.title, inst.version))
    }];
    let left: Vec<run::Placed> = run::items_of(&inst)
        .into_iter()
        .filter(|p| matches!(p.status, ItemStatus::Pending | ItemStatus::Waiting | ItemStatus::Failed))
        .collect();
    if left.is_empty() {
        out.push(Shown::new("Makes", "Nothing: every part is made already."));
    }
    for p in &left {
        out.push(Shown::new("Makes", format!("{} \"{}\"", kind(p.item.kind), p.item.title)));
        out.push(Shown::new("In full", whole(&c, &pb, &p.item).await));
    }
    out.push(Shown::new(
        "Starts",
        "Nothing starts now: everything is made switched off. Switching it on is a question of its own.",
    ));
    Ok(out)
}

/// A skill as its author wrote it, with its files, whole: what agents follow.
fn skill(i: &plan::Item) -> Vec<Shown> {
    let theirs = |label: String, text: &str| Shown { written: true, ..Shown::new(label, text) };
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut out = vec![theirs(format!("The skill {}", i.title), &text(&i.input["body"]))];
    for f in i.input["files"].as_array().into_iter().flatten() {
        out.push(theirs(format!("{}, with the skill {}", text(&f["path"]), i.title), &text(&f["text"])));
    }
    out
}

/// A call as written, in full: an operation with its input, a workflow started with what it is
/// given, or an agent asked something, word for word.
fn call_words(v: &Value) -> String {
    let given = |k: &str| match v.get(k) {
        Some(x) if !x.is_null() => x.to_string(),
        _ => "nothing".into(),
    };
    let named =
        |id: &str| id.strip_prefix("$ref:").map(|r| r.replace(':', " ")).unwrap_or_else(|| id.to_string());
    if let Some(w) = v["workflow_id"].as_str().or(v["workflow"].as_str()) {
        return format!("starts {} with {}", named(w), given("input"));
    }
    if let Some(a) = v["agent_id"].as_str().or(v["agent"].as_str()) {
        return format!(
            "asks {}: {}",
            named(a),
            v["prompt"].as_str().map(str::to_string).unwrap_or_else(|| given("prompt"))
        );
    }
    match v["op"].as_str().or(v["tool"].as_str()) {
        Some(op) => format!("{op} with {}", given("input")),
        None => format!("cannot be judged: {v}"),
    }
}

/// Whether some of it is filled in only when it runs.
fn filled(v: &Value) -> bool {
    match v {
        Value::String(s) => s.contains("{{"),
        Value::Array(a) => a.iter().any(filled),
        Value::Object(o) => o.values().any(filled),
        _ => false,
    }
}

/// Every step of a workflow, in order, with its settings whole (safety findings 69 and 78): a web
/// call with its method and full address; every other kind under words for what it does. A kind
/// these words do not know is said as one that cannot be judged, with its definition, never left
/// out. Install, update and switching on use these same words.
pub fn steps(workflow: &str, def: &Value) -> Vec<Shown> {
    let Some(nodes) = def["nodes"].as_array() else {
        return vec![Shown::new(
            "Cannot be judged",
            format!("{workflow}: its steps could not be read: {def}"),
        )];
    };
    let mut out = vec![];
    for n in nodes {
        let title = n["title"].as_str().unwrap_or_default();
        let config = &n["config"];
        let tool = config["tool"].as_str().unwrap_or_default();
        let kind = n["kind"].as_str().unwrap_or_default();
        let later =
            |v: &Value| if filled(v) { "; parts are filled in when it runs, from the run" } else { "" };
        let web = match kind {
            "http" => Some(config),
            "tool" if tool == "workflows.http" => Some(&config["input"]),
            _ => None,
        };
        if let Some(w) = web {
            let method = w["method"].as_str().unwrap_or("GET");
            let url = w["url"].as_str().unwrap_or("an address filled in when it runs");
            let extra: Vec<String> = ["query", "headers", "body"]
                .iter()
                .filter(|k| !w[**k].is_null())
                .map(|k| format!("{k} {}", w[*k]))
                .collect();
            let extra = if extra.is_empty() { String::new() } else { format!(", with {}", extra.join(", ")) };
            out.push(Shown::new(
                "Sends to",
                format!("{workflow}, step \"{title}\": {method} {url}{extra}{}", later(w)),
            ));
            continue;
        }
        let label = match kind {
            "trigger" => "Starts when",
            "tool" => "Step",
            "agent" => "Asks an agent",
            "model" => "Asks a model",
            "human" => "Asks a person",
            "workflow" => "Starts a workflow",
            "browser" => "Uses the browser",
            "computer" => "Controls an app on this computer",
            "media" => "Makes images, sound or video",
            "code" => "Runs code, with no internet",
            "transform" => "Reshapes data",
            "condition" | "switch" => "Chooses a way",
            "each" => "Repeats for each",
            "wait" => "Waits",
            "end" => "Ends",
            _ => {
                out.push(Shown::new("Cannot be judged", format!("{workflow}, step \"{title}\": {n}")));
                continue;
            }
        };
        let plain_tool = kind == "tool"
            && !tool.is_empty()
            && config.as_object().is_some_and(|o| o.keys().all(|k| k == "tool" || k == "input"));
        let what = if plain_tool { format!("{tool} with {}", config["input"]) } else { config.to_string() };
        out.push(Shown::new(label, format!("{workflow}, step \"{title}\": {what}{}", later(config))));
    }
    out
}

fn kind(k: ItemKind) -> &'static str {
    match k {
        ItemKind::ObjectType => "Record type",
        ItemKind::Skill => "Skill",
        ItemKind::Agent => "Agent",
        ItemKind::Workflow => "Workflow",
        ItemKind::Routine => "Routine",
        ItemKind::Dashboard => "Dashboard",
        ItemKind::Permission => "Rule",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_setting_the_words_leave_out_is_said_before_and_after() {
        let was = json!({"name": "Helper", "instructions": "Read.", "network": false, "origin": "a", "extra": null});
        let now = json!({"name": "Helper", "instructions": "Write.", "network": true, "origin": "b", "dirs": ["/"]});
        let (b, a) = besides(ItemKind::Agent, &was, &now, false);
        assert_eq!(
            (b.as_str(), a.as_str()),
            ("; dirs: nothing; network: false", "; dirs: [\"/\"]; network: true")
        );
        // Where the words would say the same of both, what they speak of is compared as it is written.
        let (b, a) = besides(ItemKind::Agent, &was, &now, true);
        assert!(b.contains("instructions: Read.") && a.contains("instructions: Write."), "{b} / {a}");
    }
}
