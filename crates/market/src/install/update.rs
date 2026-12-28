//! Updating an installed playbook to a new version, and rolling back the last update.
//!
//! The new version is merged three ways with what was installed (`base`) and the installation's
//! own copy (`mine`, which carries the owner's edits). A conflict stops the update before
//! anything changes; the owner settles it by passing the file as they want it. Then every item
//! is made again through its owner's operation: changed ones are saved over their old id, new
//! ones are made, ones the new version dropped are taken away (record types stay). What was
//! there before is kept, so `playbooks.rollback` can put it back the same way.

mod switchkar;

use super::lease;
use super::plan::{self, ItemKind};
use super::run::{self, ItemStatus, Placed, Source};
use crate::{merge, store};
use chausar_kernel::{Ctx, Effect, Error, NewEvent, Op, Result, Setup, Tx};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UpdateInput {
    pub installation: String,
    #[serde(flatten)]
    pub source: Source,
    /// Answers to new questions, or changed answers. The rest are kept.
    #[serde(default)]
    pub answers: BTreeMap<String, Value>,
    /// Files as the owner wants them where the merge found a conflict.
    #[serde(default)]
    pub resolved: BTreeMap<String, String>,
    /// Only show what would change.
    #[serde(default)]
    pub dry_run: bool,
    /// The fingerprint from the dry run the owner agreed to. Needed unless `dry_run`.
    #[serde(default)]
    pub fingerprint: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct UpdateView {
    /// `updated`, `conflicts` (nothing changed), `would_update` for a dry run, or `failed`
    /// (rolled back to what was there).
    pub outcome: String,
    pub from_version: String,
    pub to_version: String,
    pub conflicts: Vec<merge::Conflict>,
    /// Files the update changed that the owner had not touched.
    pub updated: Vec<String>,
    /// Files where the owner's changes and the update's were combined.
    pub combined: Vec<String>,
    pub added: Vec<String>,
    pub dropped: Vec<String>,
    pub error: Option<String>,
    pub installation: Option<run::View>,
    /// What the update or going back does, part by part, in sentences: what nobody had changed
    /// is updated; what a person changed stays and the new version is offered beside it; what a
    /// person removed stays removed; what is new and can act starts switched off. Empty means
    /// nothing changes.
    pub grant_changes: Vec<String>,
    /// The same, one entry for each part.
    pub parts: Vec<PartChange>,
    /// Why it cannot be applied as it is.
    pub refusals: Vec<String>,
    /// What the owner's yes covers; give it back to apply the update.
    pub fingerprint: String,
}

/// What an installation was, kept for rollback.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Snapshot {
    pub(super) version: String,
    title: String,
    pub(super) files: BTreeMap<String, String>,
    base_files: BTreeMap<String, String>,
    answers: Map<String, Value>,
    items: Vec<Value>,
}

#[derive(PartialEq)]
struct Head {
    inst: store::Installation,
    previous: Option<String>,
}

impl Head {
    fn read(db: &rusqlite::Connection, ws: &str, id: &str) -> Result<Self> {
        let (inst, previous) = store::with_previous(db, ws, id)?;
        Ok(Self { inst, previous })
    }

    fn check(&self, db: &rusqlite::Connection, ws: &str) -> Result<()> {
        if self != &Self::read(db, ws, &self.inst.id)? {
            return Err(lease::stale());
        }
        Ok(())
    }

    fn fingerprint(&self, review: impl Serialize) -> Result<String> {
        let bytes = serde_json::to_string(&(&self.inst, &self.inst.base_files, &self.previous, review))?;
        Ok(crate::catalog::package::sha256(&bytes))
    }
}

fn snapshot(i: &store::Installation) -> Snapshot {
    Snapshot {
        version: i.version.clone(),
        title: i.title.clone(),
        files: i.files.clone(),
        base_files: i.base_files.clone(),
        answers: i.answers.clone(),
        items: i.items.clone(),
    }
}

/// One part of the installation and what an update or going back does to it, in words.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct PartChange {
    pub key: String,
    pub kind: ItemKind,
    pub title: String,
    /// `updated` (nobody had changed it), `offered` (a person changed it: theirs stays and the new
    /// version is offered beside it), `stays_removed` (a person removed it), `added`, `added_off`
    /// (new and able to act or reach further: it starts switched off), `taken_away` (the new
    /// version drops it and nobody had changed it) or `kept` (dropped, but a person changed it).
    pub what: String,
    pub says: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
enum Do {
    Nothing,
    Save { revision: Option<u32> },
    Offer,
    StayRemoved,
    Make { held: bool },
    TakeAway,
    KeepDropped,
}

fn named(kind: ItemKind, title: &str, input: &Value) -> String {
    // A permission is named by what its rule does, never by its title.
    if kind == ItemKind::Permission
        && let Ok(p) = serde_json::from_value::<chausar_kernel::policy::PolicyInput>(input["policy"].clone())
    {
        return chausar_kernel::policy::describe(p.rule, &p.scope, &p.limits);
    }
    format!("{} \"{title}\"", kind_word(kind))
}

fn kind_word(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::ObjectType => "The record type",
        ItemKind::Skill => "The skill",
        ItemKind::Agent => "The agent",
        ItemKind::Workflow => "The workflow",
        ItemKind::Routine => "The routine",
        ItemKind::Dashboard => "The dashboard",
        ItemKind::Permission => "The permission",
    }
}

/// What happens to each part, read from the parts as they are now. Nothing is written. An empty
/// list of changes means nothing changes.
async fn decide(c: &Ctx, old: &[Placed], next: &[plan::Item]) -> (BTreeMap<String, Do>, Vec<PartChange>) {
    let mut out = BTreeMap::new();
    let mut said = vec![];
    let mut say = |key: &str, kind: ItemKind, title: &str, what: &str, says: String| {
        said.push(PartChange { key: key.into(), kind, title: title.into(), what: what.into(), says });
    };
    for item in next {
        let name = named(item.kind, &item.title, &item.input);
        let any = old.iter().find(|p| p.item.key == item.key);
        let same = any.is_some_and(|b| b.item.input == item.input && b.item.title == item.title);
        if any.is_some_and(|b| b.removed_by_owner) {
            out.insert(item.key.clone(), Do::StayRemoved);
            if !same {
                say(
                    &item.key,
                    item.kind,
                    &item.title,
                    "stays_removed",
                    format!("{name}: you removed it, so it stays removed. The new version is not put back."),
                );
            }
            continue;
        }
        let done = any.filter(|b| b.status == ItemStatus::Done);
        let Some((b, id)) = done.and_then(|b| Some((b, b.id.clone()?))) else {
            let held = super::keep::reading(item.kind).reaches;
            out.insert(item.key.clone(), Do::Make { held });
            if held {
                say(
                    &item.key,
                    item.kind,
                    &item.title,
                    "added_off",
                    format!(
                        "{name}: new in this version. It can act or reach further, so it starts switched off; turn it on yourself if you want it."
                    ),
                );
            } else {
                say(&item.key, item.kind, &item.title, "added", format!("{name}: new in this version."));
            }
            continue;
        };
        let Some(l) = super::keep::live(c, item.kind, &id).await else {
            out.insert(item.key.clone(), Do::StayRemoved);
            if !same {
                say(
                    &item.key,
                    item.kind,
                    &item.title,
                    "stays_removed",
                    format!("{name}: you removed it, so it stays removed. The new version is not put back."),
                );
            }
            continue;
        };
        let touched = match item.kind {
            ItemKind::Skill => super::keep::skill_is_theirs(c, b).await,
            _ => b.base.as_deref() != Some(l.content.as_str()),
        };
        let d = match (same, touched) {
            (true, _) => Do::Nothing,
            (false, true) => {
                say(
                    &item.key,
                    item.kind,
                    &item.title,
                    "offered",
                    format!(
                        "{}: you changed it, so yours stays. The new version is offered beside it; it does not replace yours.",
                        named(b.item.kind, &b.item.title, &b.item.input)
                    ),
                );
                Do::Offer
            }
            (false, false) => {
                let mut name = name.clone();
                // What the owner has stays where the new version would widen it, or where it is in
                // other money; that is said here, not found out later.
                if item.kind == ItemKind::Permission
                    && let (Some(l), Ok(pkg)) = (
                        super::keep::policies(c).get(&id).cloned(),
                        serde_json::from_value::<chausar_kernel::policy::PolicyInput>(
                            item.input["policy"].clone(),
                        ),
                    )
                    && let (_, Some(note)) = super::keep::narrower(&l, &pkg)
                {
                    name = format!("{name}. {note}");
                }
                let was = named(b.item.kind, &b.item.title, &b.item.input);
                say(
                    &item.key,
                    item.kind,
                    &item.title,
                    "updated",
                    if was == name {
                        format!("{name}: the new version replaces it; nobody had changed it.")
                    } else {
                        format!("{was}: becomes {name}. Nobody had changed it.")
                    },
                );
                Do::Save { revision: l.revision }
            }
        };
        out.insert(item.key.clone(), d);
    }
    for b in old.iter().filter(|p| p.status == ItemStatus::Done && !next.iter().any(|n| n.key == p.item.key))
    {
        let name = named(b.item.kind, &b.item.title, &b.item.input);
        let Some(id) = &b.id else { continue };
        match super::keep::live(c, b.item.kind, id).await {
            None => {
                out.insert(b.item.key.clone(), Do::StayRemoved);
            }
            Some(l) if b.base.as_deref() != Some(l.content.as_str()) => {
                out.insert(b.item.key.clone(), Do::KeepDropped);
                say(
                    &b.item.key,
                    b.item.kind,
                    &b.item.title,
                    "kept",
                    format!("{name}: the new version drops it, but you changed it, so it stays."),
                );
            }
            Some(_) => {
                out.insert(b.item.key.clone(), Do::TakeAway);
                let what = if b.item.kind.removal().is_some() { "taken_away" } else { "kept" };
                let words = if what == "kept" {
                    format!("{name}: the new version drops it; it stays because it may hold records.")
                } else {
                    format!(
                        "{name}: the new version drops it, and nobody had changed it, so it is taken away."
                    )
                };
                say(&b.item.key, b.item.kind, &b.item.title, what, words);
            }
        }
    }
    (out, said)
}

/// Apply the reviewed plan, keeping what a person changed since: changed parts stay as
/// they are (the new version is offered beside them), removed ones stay removed, paused ones stay
/// paused, new ones that can act start switched off. Returns the items as they now stand, or the
/// first failure.
async fn reconcile(
    c: &Ctx,
    inst: &store::Installation,
    old: &[Placed],
    next: Vec<plan::Item>,
    plan_of: &BTreeMap<String, Do>,
) -> (Vec<Placed>, Option<String>) {
    let active = inst.state == "active";
    let mut out: Vec<Placed> = Vec::new();
    let mut made: BTreeMap<String, String> = old
        .iter()
        .filter(|p| p.status == ItemStatus::Done)
        .filter_map(|p| Some((p.item.key.clone(), p.id.clone()?)))
        .collect();
    let mut failure = None;
    for item in next {
        let before = old.iter().find(|p| p.item.key == item.key && p.status == ItemStatus::Done);
        let any = old.iter().find(|p| p.item.key == item.key);
        let d = plan_of.get(&item.key).copied().unwrap_or(Do::Nothing);
        match d {
            Do::Nothing | Do::Offer if before.is_some() => {
                let mut kept = before.cloned().expect("checked");
                if d == Do::Offer {
                    kept.offered =
                        Some(json!({"title": item.title, "summary": item.summary, "input": item.input}));
                    kept.note =
                        Some("You changed it, so yours stays. The new version is offered beside it.".into());
                }
                out.push(kept);
                continue;
            }
            Do::StayRemoved => {
                let mut gone = any.cloned().unwrap_or(Placed {
                    item: item.clone(),
                    status: ItemStatus::Removed,
                    id: None,
                    note: None,
                    active: false,
                    hash: None,
                    base: None,
                    held: false,
                    removed_by_owner: true,
                    offered: None,
                });
                gone.status = ItemStatus::Removed;
                gone.removed_by_owner = true;
                gone.active = false;
                gone.note = Some("You removed it, so it stays removed.".into());
                if let Some(id) = &gone.id {
                    made.remove(&item.key);
                    let _ = id;
                }
                out.push(gone);
                continue;
            }
            _ => {}
        }
        let held = matches!(d, Do::Make { held: true });
        let mut placed = Placed {
            item: item.clone(),
            status: ItemStatus::Pending,
            id: None,
            note: None,
            active: false,
            hash: None,
            base: None,
            held,
            removed_by_owner: false,
            offered: None,
        };
        if failure.is_some() || c.k.ops().get(&item.op).is_none() {
            placed.status = ItemStatus::Waiting;
            out.push(placed);
            continue;
        }
        let input = match plan::resolve_refs(&item.input, &made, &inst.id) {
            Ok(v) => crate::check::probe::no_nulls(v),
            Err(why) => {
                placed.status = ItemStatus::Waiting;
                placed.note = Some(format!("Waits until {why}."));
                out.push(placed);
                continue;
            }
        };
        // What the owner narrowed stays narrow: the package's version is saved only as far as it
        // is not wider than what the owner has now; more is said, not applied.
        let mut kept = None;
        let (op, input) = match (before.and_then(|b| b.id.clone()), item.kind) {
            (Some(id), ItemKind::Agent) => {
                let mut v = input;
                kept = super::keep::agent(c, &id, &mut v).await;
                v["id"] = json!(id);
                // agents.update knows no origin: the agent keeps the one it was made with, so the
                // playbook's mark stays (safety finding 77).
                if let Some(o) = v.as_object_mut() {
                    o.remove("origin");
                }
                ("agents.update".to_string(), v)
            }
            (Some(id), ItemKind::Permission) => {
                let mut v = input;
                let live = super::keep::policies(c);
                if let (Some(l), Ok(pkg)) = (
                    live.get(&id),
                    serde_json::from_value::<chausar_kernel::policy::PolicyInput>(v["policy"].clone()),
                ) {
                    let (narrow, note) = super::keep::narrower(l, &pkg);
                    v["policy"] = json!(narrow);
                    kept = note;
                }
                v["id"] = json!(id);
                (item.op.clone(), v)
            }
            (Some(id), ItemKind::Workflow | ItemKind::Routine | ItemKind::Dashboard | ItemKind::Skill) => {
                let mut v = input;
                v["id"] = json!(id);
                if item.kind == ItemKind::Workflow
                    && let Do::Save { revision: Some(revision) } = d
                {
                    v["revision"] = json!(revision);
                }
                (item.op.clone(), v)
            }
            (None, ItemKind::Permission) => {
                // New: it starts switched off.
                let mut v = input;
                v["policy"]["enabled"] = json!(false);
                (item.op.clone(), v)
            }
            _ => (item.op.clone(), input),
        };
        // Whether it is on now, as a person left it.
        let was_on = match (before.and_then(|b| b.id.clone()), super::keep::reading(item.kind).switches) {
            (Some(id), true) => super::keep::live(c, item.kind, &id).await.and_then(|l| l.on),
            _ => None,
        };
        match c.call(&op, input.clone()).await {
            Ok(res) => {
                // A part that was on and now does, is told, may use or reaches something else stays
                // off until the owner switches it on (safety finding 77).
                let changed = before.is_some_and(|b| {
                    b.item.input != item.input
                        && match item.kind {
                            ItemKind::Agent => active,
                            ItemKind::Routine | ItemKind::Workflow => b.active,
                            _ => false,
                        }
                });
                if active && !changed {
                    run::settle(c, &op, &input, &res).await;
                }
                placed.status = ItemStatus::Done;
                placed.id = before.and_then(|b| b.id.clone()).or_else(|| run::id_in(&res));
                placed.hash = res.get("hash").and_then(Value::as_str).map(str::to_string);
                placed.note = kept.clone();
                // Paused by a person while the playbook was on: it stays paused.
                placed.held =
                    held || changed || before.is_some_and(|b| b.held) || (active && was_on == Some(false));
                placed.active = before.is_some_and(|b| b.active) && !placed.held;
                // A skill of a playbook that is on is followed as it reads now: the owner agreed to it
                // whole (safety finding 85). Of one that is off, when it is switched on.
                if item.kind == ItemKind::Skill
                    && active
                    && let Some(v) = super::keep::skill_waiting(c, &placed).await
                {
                    placed.active =
                        c.call("skills.accept", json!({"id": placed.id, "version": v})).await.is_ok();
                }
                // A version that was live is replaced by the new one the owner agreed to, by its hash.
                if let (true, Some(id), Some((on, _))) = (placed.active, &placed.id, item.kind.activation())
                    && item.kind != ItemKind::Permission
                {
                    let _ = c.call(on, json!({"id": id, "hash": placed.hash})).await;
                }
                // New or held parts stay off, even when making them switched them on: workflows and
                // routines paused, a new agent paused until the owner starts it.
                if let (true, Some(id)) = (placed.held, &placed.id) {
                    let off = match item.kind {
                        ItemKind::Agent if before.is_none() || changed => Some("agents.pause"),
                        ItemKind::Permission => None,
                        k => k.activation().map(|x| x.1),
                    };
                    if let Some(off) = off {
                        let _ = c.call(off, json!({"id": id})).await;
                    }
                }
                if let Some(id) = &placed.id {
                    placed.base = super::keep::stamp(c, item.kind, id).await;
                    made.insert(item.key.clone(), id.clone());
                }
            }
            Err(e) => {
                placed.status = ItemStatus::Failed;
                placed.note = Some(e.message.clone());
                failure = Some(format!("{} could not be updated: {}", item.title, e.message));
            }
        }
        out.push(placed);
    }
    if failure.is_none() {
        let kept: Vec<String> = out.iter().map(|o| o.item.key.clone()).collect();
        for gone in old.iter().filter(|p| !kept.contains(&p.item.key)) {
            let mut g = gone.clone();
            if gone.status != ItemStatus::Done {
                out.push(g);
                continue;
            }
            match plan_of.get(&gone.item.key).copied() {
                Some(Do::KeepDropped) => {
                    g.status = ItemStatus::Kept;
                    g.note = Some("The new version drops it, but you changed it, so it stays.".into());
                }
                Some(Do::StayRemoved) => {
                    g.status = ItemStatus::Removed;
                    g.removed_by_owner = true;
                }
                _ => match (gone.item.kind.removal(), gone.id.clone()) {
                    (Some(op), Some(id)) => match c.call(op, json!({"id": id})).await {
                        Ok(_) => g.status = ItemStatus::Removed,
                        Err(e) => {
                            failure =
                                Some(format!("{} could not be taken away: {}", gone.item.title, e.message));
                            g.note = Some(e.message);
                        }
                    },
                    _ => g.status = ItemStatus::Kept,
                },
            }
            out.push(g);
        }
    }
    (out, failure)
}

fn save(
    c: &Ctx,
    head: &Head,
    s: &Snapshot,
    items: &[Placed],
    previous: Option<&Snapshot>,
    error: Option<&str>,
    finish: impl FnOnce(&Tx) -> Result<()>,
) -> Result<()> {
    let ws = c.workspace()?;
    let files = serde_json::to_string(&s.files).map_err(Error::internal)?;
    let base = serde_json::to_string(&s.base_files).map_err(Error::internal)?;
    let items = serde_json::to_string(items).map_err(Error::internal)?;
    let prev = previous.map(serde_json::to_string).transpose().map_err(Error::internal)?;
    c.write(|tx| {
        head.check(tx, ws)?;
        finish(tx)?;
        tx.execute(
            "UPDATE market_installations SET version=?1, title=?2, files=?3, base_files=?4, answers=?5, items=?6,
             previous=coalesce(?7, previous), error=?8, updated_at=max(?9, updated_at+1) WHERE id=?10 AND workspace_id=?11",
            params![s.version, s.title, files, base, Value::Object(s.answers.clone()).to_string(), items, prev, error, tx.now, head.inst.id, ws],
        )?;
        Ok(())
    })
}

/// For tests only: putting back after a failed update counts as failed too.
#[doc(hidden)]
pub static PUT_BACK_FAILS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) async fn review(c: &Ctx, mut i: UpdateInput) -> Result<UpdateView> {
    i.dry_run = true;
    update_held(c, i, None).await
}

/// The update, held under a yes to exactly the files read here, once.
async fn update_held(c: &Ctx, i: UpdateInput, agreed: Option<&chausar_kernel::Facts>) -> Result<UpdateView> {
    let ws = c.workspace()?.to_string();
    let head = c.read(|db| Head::read(db, &ws, &i.installation))?;
    let inst = &head.inst;
    if !matches!(inst.state.as_str(), "installed" | "active" | "paused") {
        return Err(Error::invalid("Only a finished install can be updated. Resume or remove it first."));
    }
    let (theirs, _) = i.source.files()?;
    let content = {
        let mut f = theirs.clone();
        f.extend(i.resolved.iter().map(|(k, v)| (format!("resolved:{k}"), v.clone())));
        super::grants::fingerprint(&f, &i.answers)
    };
    let mut merged = merge::files(&inst.base_files, &inst.files, &theirs);
    merged.conflicts.retain(|x| !i.resolved.contains_key(&x.file));
    for (f, t) in &i.resolved {
        merged.files.insert(f.clone(), t.clone());
    }
    let pb = run::parse(&merged.files)?;
    let mut view = UpdateView {
        outcome: "conflicts".into(),
        from_version: inst.version.clone(),
        to_version: pb.manifest.version.clone(),
        conflicts: merged.conflicts.clone(),
        updated: merged.updated.clone(),
        combined: merged.combined.clone(),
        added: vec![],
        dropped: vec![],
        error: None,
        installation: None,
        grant_changes: vec![],
        parts: vec![],
        refusals: vec![],
        fingerprint: String::new(),
    };
    if !merged.conflicts.is_empty() {
        if !i.dry_run && i.fingerprint.is_some() {
            return Err(lease::stale());
        }
        return Ok(view);
    }
    if !run::compatible(&pb) {
        return Err(Error::invalid(format!("This version needs engine {}.", pb.manifest.requires.engine)));
    }
    let mut answers: BTreeMap<String, Value> = inst.answers.clone().into_iter().collect();
    answers.extend(i.answers);
    let (missing, invalid) = plan::answers_problems(&pb, &answers);
    if !missing.is_empty() {
        return Err(Error::missing(
            "answers",
            format!("This version asks new questions: {}.", missing.join(", ")),
        )
        .data(json!({"need": "answers", "missing": missing})));
    }
    if !invalid.is_empty() {
        return Err(Error::invalid(format!("These answers need fixing: {}.", invalid.join("; "))));
    }
    let next_items = plan::plan(&c.k, &pb, &answers).items;
    let old = run::items_of(inst);
    let (plan_of, mut parts) = decide(c, &old, &next_items).await;
    let retire = switchkar::on_update(inst, &pb, &old);
    parts.extend(retire.review());
    view.grant_changes = parts.iter().map(|p| p.says.clone()).collect();
    // Bind the reviewed change to the installation it was calculated from, even when the
    // same new files and part descriptions would result from a different starting point.
    view.fingerprint =
        head.fingerprint(("update", &theirs, &merged.files, &answers, &next_items, &plan_of, &parts))?;
    view.parts = parts;
    view.refusals =
        super::grants::problems(&c.k, &pb).into_iter().map(|(f, _, m)| format!("{f}: {m}")).collect();
    let next = next_items;
    view.added =
        next.iter().filter(|n| !old.iter().any(|o| o.item.key == n.key)).map(|n| n.title.clone()).collect();
    view.dropped = old
        .iter()
        .filter(|o| !next.iter().any(|n| n.key == o.item.key))
        .map(|o| o.item.title.clone())
        .collect();
    if i.dry_run {
        view.outcome = "would_update".into();
        return Ok(view);
    }
    if !view.refusals.is_empty() {
        return Err(Error::new(
            chausar_kernel::Code::Denied,
            format!("This version asks for more than a playbook may: {}", view.refusals.join(" ")),
        ));
    }
    if i.fingerprint.as_deref() != Some(view.fingerprint.as_str()) {
        return Err(Error::new(
            chausar_kernel::Code::Conflict,
            "The update or the answers changed since the dry run the owner agreed to.",
        )
        .recovery("Run the dry run again and agree to what it shows now."));
    }
    run::tied(agreed, &content, "Version", &view.fingerprint)?;
    let before = snapshot(inst);
    let after = Snapshot {
        version: pb.manifest.version.clone(),
        title: pb.manifest.title.clone(),
        files: merged.files.clone(),
        base_files: theirs,
        answers: answers.into_iter().collect(),
        items: vec![],
    };
    c.read(|db| head.check(db, &ws))?;
    let (items, failure) = reconcile(c, inst, &old, next, &plan_of).await;
    let failure = failure.or_else(|| {
        save(c, &head, &after, &items, Some(&before), None, |tx| {
            retire.apply(tx, &ws)?;
            tx.emit(NewEvent::new(&ws, "playbooks", "updated", &inst.id, json!({"version": after.version})))?;
            Ok(())
        })
        .err()
        .map(|e| e.message)
    });
    match failure {
        None => {
            view.outcome = "updated".into();
        }
        Some(e) => {
            let note = restore(c, &head, &old, &items, &e).await?;
            view.outcome = "failed".into();
            view.error = Some(note);
        }
    }
    view.installation = Some(run::view(c, &inst.id)?);
    Ok(view)
}

/// Put back what was there before something failed half way, through the same operations. What is
/// said of it, for the owner, comes with it.
async fn restore(c: &Ctx, head: &Head, old: &[Placed], items: &[Placed], e: &str) -> Result<String> {
    // A failed save must not start undoing anything if it lost its installation in the meantime.
    let ws = c.workspace()?;
    c.read(|db| head.check(db, ws))?;
    let back: Vec<plan::Item> =
        old.iter().filter(|p| p.status == ItemStatus::Done).map(|p| p.item.clone()).collect();
    // What the update did not reach is still as it was, and still the playbook's: its old
    // entry, id and all, so putting back finds it instead of making a second one beside
    // it that the playbook no longer owns (safety finding 74).
    let now: Vec<Placed> = items
        .iter()
        .map(|p| match old.iter().find(|o| o.item.key == p.item.key && o.status == ItemStatus::Done) {
            Some(o) if p.status != ItemStatus::Done => o.clone(),
            _ => p.clone(),
        })
        .chain(old.iter().filter(|o| !items.iter().any(|p| p.item.key == o.item.key)).cloned())
        .collect();
    let (plan_of, _) = decide(c, &now, &back).await;
    let (restored, again) = reconcile(c, &head.inst, &now, back, &plan_of).await;
    let again = match PUT_BACK_FAILS.load(std::sync::atomic::Ordering::SeqCst) {
        true => again.or(Some("a test made it fail".into())),
        false => again,
    };
    let note = match again {
        None => format!("{e}. Everything was put back as it was."),
        Some(a) => {
            // What could not be put back is named. Rules that allow without asking fall to
            // off; rules that ask first or never allow stay on, since switching those off
            // would give more freedom, not less.
            let live = super::keep::policies(c);
            let (mut off, mut kept) = (vec![], vec![]);
            for p in restored.iter().filter(|p| p.item.kind == ItemKind::Permission) {
                let Some(l) = p.id.as_ref().and_then(|id| live.get(id)).filter(|l| l.enabled) else {
                    continue;
                };
                if l.rule != chausar_kernel::policy::Rule::Allow {
                    kept.push(l.title.clone());
                    continue;
                }
                let policy = json!({"title": l.title, "rule": l.rule, "scope": l.scope, "limits": l.limits, "enabled": false});
                if c.call("permissions.save", json!({"id": p.id, "policy": policy})).await.is_ok() {
                    off.push(l.title.clone());
                }
            }
            let mut off = if off.is_empty() {
                String::new()
            } else {
                format!(
                    " These rules that allowed without asking are off until you switch them on: {}.",
                    off.join(", ")
                )
            };
            if !kept.is_empty() {
                off.push_str(&format!(
                    " These rules that ask first or never allow stay on: {}.",
                    kept.join(", ")
                ));
            }
            format!("{e}. Putting it back also failed: {a}.{off}")
        }
    };
    save(c, head, &snapshot(&head.inst), &restored, None, Some(&note), |_| Ok(()))?;
    Ok(note)
}

/// What going back would do: the version, its files, its parts, and what happens to each.
pub(super) struct Back {
    pub previous: Snapshot,
    pub items: Vec<plan::Item>,
    pub parts: Vec<PartChange>,
    pub fingerprint: String,
    plan_of: BTreeMap<String, Do>,
}

pub(super) async fn rollback_review(c: &Ctx, id: &str) -> Result<(store::Installation, Back)> {
    let ws = c.workspace()?;
    let head = c.read(|db| Head::read(db, ws, id))?;
    let back = back(c, &head, &run::items_of(&head.inst)).await?;
    Ok((head.inst, back))
}

async fn back(c: &Ctx, head: &Head, here: &[Placed]) -> Result<Back> {
    if !matches!(head.inst.state.as_str(), "installed" | "active" | "paused") {
        return Err(Error::invalid("Only a finished install can be updated. Resume or remove it first."));
    }
    let previous = head
        .previous
        .as_deref()
        .and_then(|p| serde_json::from_str::<Snapshot>(p).ok())
        .ok_or_else(|| Error::invalid("There is no earlier version to go back to."))?;
    let items: Vec<plan::Item> = previous
        .items
        .iter()
        .filter_map(|v| serde_json::from_value::<Placed>(v.clone()).ok())
        .filter(|p| p.status == ItemStatus::Done)
        .map(|p| p.item)
        .collect();
    let (plan_of, parts) = decide(c, here, &items).await;
    let fingerprint = head.fingerprint(("rollback", &items, &plan_of, &parts))?;
    Ok(Back { previous, items, parts, fingerprint, plan_of })
}

async fn rollback(c: &Ctx, id: &str, agreed: Option<&chausar_kernel::Facts>) -> Result<UpdateView> {
    let ws = c.workspace()?.to_string();
    let head = c.read(|db| Head::read(db, &ws, id))?;
    let inst = &head.inst;
    let here = run::items_of(inst);
    let Back { previous, items, parts, fingerprint, plan_of } = back(c, &head, &here).await?;
    if let Some(facts) = agreed
        && facts.shown.iter().find(|s| s.label == "Version").and_then(|s| s.digest.as_deref())
            != Some(fingerprint.as_str())
    {
        return Err(lease::stale());
    }
    c.read(|db| head.check(db, &ws))?;
    let (items, failure) = reconcile(c, inst, &here, items, &plan_of).await;
    let current = snapshot(inst);
    let failure = failure.or_else(|| {
        save(c, &head, &previous, &items, Some(&current), None, |_| Ok(())).err().map(|e| e.message)
    });
    if let Some(e) = failure {
        // Not left half way: what the playbook is now comes back, and it stays the playbook's.
        let note = restore(c, &head, &here, &items, &e).await?;
        return Err(Error::invalid(format!("Going back did not finish: {note}")));
    }
    Ok(UpdateView {
        outcome: "rolled_back".into(),
        from_version: inst.version.clone(),
        to_version: previous.version,
        conflicts: vec![],
        updated: vec![],
        combined: vec![],
        added: vec![],
        dropped: vec![],
        error: None,
        installation: Some(run::view(c, id)?),
        // Going back restores the package's earlier content where nobody changed it, never
        // the powers of then; what a person changed or removed since stays.
        grant_changes: parts.iter().map(|p| p.says.clone()).collect(),
        parts,
        refusals: vec![],
        fingerprint: String::new(),
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "playbooks.update", "Update a playbook to a new version")
            .describe("Merge the new version with what was installed and the owner's own changes. A conflict stops it before anything changes: pass the file as you want it in `resolved`. Then every item is saved again through its owner's operation, new ones are made and dropped ones taken away; record types and records stay. With dry_run, only says what would change.")
            .timeout(300)
            // A yes covers this version, these resolutions and these answers.
            .facts(|input| {
                let mut f = chausar_kernel::Facts::default();
                if let Ok(i) = serde_json::from_value::<UpdateInput>(input.clone())
                    && let Ok((mut files, _)) = i.source.files() {
                        files.extend(i.resolved.iter().map(|(k, v)| (format!("resolved:{k}"), v.clone())));
                        f.content = Some(super::grants::fingerprint(&files, &i.answers));
                    }
                f
            })
            .shows_or(super::yes::update),
        // Under the owner's yes to what was shown, the parts are saved as the owner.
        |c: Ctx, i: UpdateInput| async move {
            let _lease = lease::existing(&c, &i.installation, !i.dry_run)?;
            let agreed = c.agreed()?;
            update_held(&crate::catalog::hands(&c), i, agreed.as_ref()).await
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "playbooks.rollback", "Go back to the version before the last update")
            .describe("Put back the files, answers and items as they were before the last update, through the same operations.")
            .shows_or(super::yes::rollback)
            .timeout(300),
        // Under the owner's yes to what was shown, the parts are saved as the owner, as in an update.
        |c: Ctx, i: run::ById| async move {
            let _lease = lease::existing(&c, &i.installation, true)?;
            let agreed = c.agreed()?;
            rollback(&crate::catalog::hands(&c), &i.installation, agreed.as_ref()).await
        },
    );
}
