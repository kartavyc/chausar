//! Updating an installed playbook to a new version, and rolling back the last update.
//!
//! The new version is merged three ways with what was installed (`base`) and the installation's
//! own copy (`mine`, which carries the owner's edits). A conflict stops the update before
//! anything changes; the owner settles it by passing the file as they want it. Then every item
//! is made again through its owner's operation: changed ones are saved over their old id, new
//! ones are made, ones the new version dropped are taken away (record types stay). What was
//! there before is kept, so `playbooks.rollback` can put it back the same way.

mod journal;
mod reconcile;
mod switchkar;
mod witness;

use journal::{Change, Direction, Journal};

use super::lease;
use super::plan::{self, ItemKind};
use super::run::{self, ItemStatus, Placed, Source};
use crate::{merge, store};
use chausar_kernel::{Ctx, Effect, Error, NewEvent, Op, Result, Setup};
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
    /// `updated`, `rolled_back`, `conflicts`, `would_update`, `failed` or `recovery_required`.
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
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

/// Finalize under the original lease and in the same transaction as any retirement.
fn finish(c: &Ctx, head: &Head, old: &[Placed], journal: &Journal) -> Result<()> {
    let ws = c.workspace()?;
    let s = &journal.change.target;
    let before = snapshot(&head.inst);
    let retire = if journal.change.direction == Direction::Update {
        let pb = run::parse(&s.files)?;
        Some(switchkar::on_update(&head.inst, &pb, old))
    } else {
        None
    };
    if retire.as_ref().and_then(|r| r.review()) != journal.change.retirement {
        return Err(lease::stale());
    }
    let files = serde_json::to_string(&s.files)?;
    let base = serde_json::to_string(&s.base_files)?;
    let items = serde_json::to_string(&journal.items)?;
    let prev = serde_json::to_string(&before)?;
    c.write(|tx| {
        journal.finish(tx, ws, |tx, locked| {
            if let Some(r) = &retire {
                r.apply(tx, ws)?;
            }
            tx.execute(
                "UPDATE market_installations SET version=?1, title=?2, files=?3, base_files=?4, answers=?5, items=?6,
                 previous=?7, error=NULL WHERE id=?8 AND workspace_id=?9",
                params![s.version, s.title, files, base, Value::Object(s.answers.clone()).to_string(), items, prev, locked.inst.id, ws],
            )?;
            let event = match journal.change.direction {
                Direction::Update => "updated",
                Direction::Rollback => "rolled_back",
            };
            tx.emit(NewEvent::new(ws, "playbooks", event, &locked.inst.id, json!({"version": s.version})))?;
            Ok(())
        })
    })
}

async fn apply(
    c: &Ctx,
    head: &Head,
    old: &[Placed],
    journal: &mut Journal,
) -> Result<(&'static str, Option<String>)> {
    if let Err(e) = reconcile::apply(c, &head.inst.id, old, journal).await {
        if journal.failed(c, &e)? {
            return Ok(("failed", Some(e.message)));
        }
        return Ok(("recovery_required", Some(e.message)));
    }
    if let Err(e) = finish(c, head, old, journal) {
        // The last transaction is all or nothing. Keep its ready checkpoint for a fresh review.
        journal.finish_failed(c, &e)?;
        return Ok(("recovery_required", Some(e.message)));
    }
    let outcome = match journal.change.direction {
        Direction::Update => "updated",
        Direction::Rollback => "rolled_back",
    };
    Ok((outcome, None))
}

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
    let watched = Journal::watch(c, &old, &next_items)?;
    let (plan_of, mut parts) = decide(c, &old, &next_items).await;
    let retirement = switchkar::on_update(inst, &pb, &old).review();
    parts.extend(retirement.clone());
    view.grant_changes = parts.iter().map(|p| p.says.clone()).collect();
    // Bind the reviewed change to the installation it was calculated from, even when the
    // same new files and part descriptions would result from a different starting point.
    view.fingerprint = head.fingerprint((
        "update",
        &theirs,
        &merged.files,
        &answers,
        &next_items,
        &plan_of,
        &parts,
        &watched,
    ))?;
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
    let after = Snapshot {
        version: pb.manifest.version.clone(),
        title: pb.manifest.title.clone(),
        files: merged.files.clone(),
        base_files: theirs,
        answers: answers.into_iter().collect(),
        items: vec![],
    };
    let change = Change {
        direction: Direction::Update,
        target: after,
        next,
        decisions: plan_of,
        retirement,
        parts: view.parts.clone(),
    };
    let mut journal = Journal::begin(c, &head, change, watched)?;
    let (outcome, error) = apply(c, &head, &old, &mut journal).await?;
    view.outcome = outcome.into();
    view.error = error;
    view.installation = Some(run::view(c, &inst.id)?);
    Ok(view)
}

/// What going back would do: the version, its files, its parts, and what happens to each.
pub(super) struct Back {
    pub previous: Snapshot,
    pub items: Vec<plan::Item>,
    pub parts: Vec<PartChange>,
    pub fingerprint: String,
    plan_of: BTreeMap<String, Do>,
    watched: Vec<witness::Witness>,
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
    let watched = Journal::watch(c, here, &items)?;
    let (plan_of, parts) = decide(c, here, &items).await;
    let fingerprint = head.fingerprint(("rollback", &items, &plan_of, &parts, &watched))?;
    Ok(Back { previous, items, parts, fingerprint, plan_of, watched })
}

async fn rollback(c: &Ctx, id: &str, agreed: Option<&chausar_kernel::Facts>) -> Result<UpdateView> {
    let ws = c.workspace()?.to_string();
    let head = c.read(|db| Head::read(db, &ws, id))?;
    let inst = &head.inst;
    let here = run::items_of(inst);
    let Back { previous, items, parts, fingerprint, plan_of, watched } = back(c, &head, &here).await?;
    if let Some(facts) = agreed
        && facts.shown.iter().find(|s| s.label == "Version").and_then(|s| s.digest.as_deref())
            != Some(fingerprint.as_str())
    {
        return Err(lease::stale());
    }
    let to_version = previous.version.clone();
    let change = Change {
        direction: Direction::Rollback,
        target: previous,
        next: items,
        decisions: plan_of,
        retirement: None,
        parts: parts.clone(),
    };
    let mut journal = Journal::begin(c, &head, change, watched)?;
    let (outcome, error) = apply(c, &head, &here, &mut journal).await?;
    Ok(UpdateView {
        outcome: outcome.into(),
        from_version: inst.version.clone(),
        to_version,
        conflicts: vec![],
        updated: vec![],
        combined: vec![],
        added: vec![],
        dropped: vec![],
        error,
        installation: Some(run::view(c, id)?),
        // Going back restores the package's earlier content where nobody changed it, never
        // the powers of then; what a person changed or removed since stays.
        grant_changes: parts.iter().map(|p| p.says.clone()).collect(),
        parts,
        refusals: vec![],
        fingerprint: String::new(),
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
struct RecoverInput {
    installation: String,
    fingerprint: String,
    #[serde(default)]
    discard: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Recovered {
    outcome: String,
    error: Option<String>,
}

async fn recover(c: &Ctx, input: RecoverInput) -> Result<Recovered> {
    let ws = c.workspace()?;
    let (head, mut journal) = c.read(|db| {
        let head = Head::read(db, ws, &input.installation)?;
        let journal = Journal::read(db, ws, &input.installation)?.ok_or_else(lease::stale)?;
        let review = journal.review(c, db, ws)?;
        if review.fingerprint != input.fingerprint {
            return Err(lease::stale());
        }
        if (input.discard && !review.can_discard) || (!input.discard && !review.can_continue()) {
            return Err(Error::conflict("This version change needs you to check its parts.").recovery(
                "Open the recovery review and check the listed operations before changing those parts.",
            ));
        }
        Ok((head, journal))
    })?;
    if input.discard {
        journal.discard(c, ws)?;
        return Ok(Recovered { outcome: "discarded".into(), error: None });
    }
    let old = run::items_of(&head.inst);
    let (outcome, error) = apply(c, &head, &old, &mut journal).await?;
    Ok(Recovered { outcome: outcome.into(), error })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("playbooks.change_review", "Review an interrupted playbook change").ui_only().owner_only(),
        |c: Ctx, i: run::ById| async move {
            let _lease = lease::recover(&c, &i.installation, false)?;
            let ws = c.workspace()?;
            c.read(|db| Journal::read(db, ws, &i.installation)?.map(|j| j.review(&c, db, ws)).transpose())
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "playbooks.change_continue", "Continue an interrupted playbook change")
            .ui_only()
            .owner_only()
            .timeout(300),
        |c: Ctx, i: RecoverInput| async move {
            let _lease = lease::recover(&c, &i.installation, true)?;
            recover(&c, i).await
        },
    );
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
