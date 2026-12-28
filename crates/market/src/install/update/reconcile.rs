//! Apply the frozen plan one part at a time, under the installation's exclusive lease.

use super::super::keep;
use super::{Do, ItemKind, ItemStatus, Journal, Placed, plan, run};
use chausar_kernel::{Ctx, Error, Result};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) async fn apply(c: &Ctx, installation: &str, old: &[Placed], journal: &mut Journal) -> Result<()> {
    let active = journal.was_active();
    let next = journal.change.next.clone();
    let done = journal.items.len();
    let mut made: BTreeMap<String, String> = old
        .iter()
        .filter(|p| p.status == ItemStatus::Done)
        .filter_map(|p| Some((p.item.key.clone(), p.id.clone()?)))
        .collect();
    for p in &journal.items {
        match (p.status, &p.id) {
            (ItemStatus::Done, Some(id)) => {
                made.insert(p.item.key.clone(), id.clone());
            }
            (ItemStatus::Removed, _) => {
                made.remove(&p.item.key);
            }
            _ => {}
        }
    }
    for item in next.into_iter().skip(done) {
        let before = old.iter().find(|p| p.item.key == item.key && p.status == ItemStatus::Done);
        let any = old.iter().find(|p| p.item.key == item.key);
        let d = journal.change.decisions.get(&item.key).copied().unwrap_or(Do::Nothing);
        match d {
            Do::Nothing | Do::Offer if before.is_some() => {
                let mut kept = before.cloned().expect("checked");
                if d == Do::Offer {
                    kept.offered =
                        Some(json!({"title": item.title, "summary": item.summary, "input": item.input}));
                    kept.note =
                        Some("You changed it, so yours stays. The new version is offered beside it.".into());
                }
                journal.checkpoint(c, kept)?;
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
                made.remove(&item.key);
                journal.checkpoint(c, gone)?;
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
        if item.missing_module.is_some() || c.k.ops().get(&item.op).is_none() {
            placed.status = ItemStatus::Waiting;
            journal.checkpoint(c, placed)?;
            continue;
        }
        let input = match plan::resolve_refs(&item.input, &made, installation) {
            Ok(v) => crate::check::probe::no_nulls(v),
            Err(why) => {
                placed.status = ItemStatus::Waiting;
                placed.note = Some(format!("Waits until {why}."));
                journal.checkpoint(c, placed)?;
                continue;
            }
        };
        // What the owner narrowed stays narrow: the package's version is saved only as far as it
        // is not wider than what the owner has now; more is said, not applied.
        let mut kept = None;
        let (op, input) = match (before.and_then(|b| b.id.clone()), item.kind) {
            (Some(id), ItemKind::Agent) => {
                let mut v = input;
                kept = keep::agent(c, &id, &mut v).await;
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
                let live = keep::policies(c);
                if let (Some(l), Ok(pkg)) = (
                    live.get(&id),
                    serde_json::from_value::<chausar_kernel::policy::PolicyInput>(v["policy"].clone()),
                ) {
                    let (narrow, note) = keep::narrower(l, &pkg);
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
        let was_on = match (before.and_then(|b| b.id.clone()), keep::reading(item.kind).switches) {
            (Some(id), true) => keep::live(c, item.kind, &id).await.and_then(|l| l.on),
            _ => None,
        };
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
        let id = before.and_then(|p| p.id.as_deref());
        if item.kind == ItemKind::Agent
            && changed
            && let Some(id) = id
            && c.call("agents.get", json!({"id": id})).await?["state"] == "active"
        {
            // agents.update writes its live profile. Put the agent on hold before changing it.
            journal.call(c, &item, "agents.pause", json!({"id": id}), Some(id)).await?;
        }
        let res = journal.call(c, &item, &op, input, id).await?;
        placed.status = ItemStatus::Done;
        placed.id = before.and_then(|b| b.id.clone()).or_else(|| run::id_in(&res));
        if placed.id.is_none() {
            return Err(Error::internal("An operation returned no id for the playbook part."));
        }
        placed.hash = res.get("hash").and_then(Value::as_str).map(str::to_string);
        placed.note = kept.clone();
        // Paused by a person while the playbook was on: it stays paused.
        placed.held = held || changed || before.is_some_and(|b| b.held) || (active && was_on == Some(false));
        placed.active = before.is_some_and(|b| b.active) && !placed.held;
        // A skill of a playbook that is on is followed as it reads now: the owner agreed to it
        // whole (safety finding 85). Of one that is off, when it is switched on.
        if item.kind == ItemKind::Skill
            && active
            && let Some(v) = keep::skill_waiting(c, &placed).await
        {
            journal
                .call(c, &item, "skills.accept", json!({"id": placed.id, "version": v}), placed.id.as_deref())
                .await?;
            placed.active = true;
        }
        // A version that was live is replaced by the new one the owner agreed to, by its hash.
        if let (true, Some(id), Some((on, _))) = (placed.active, &placed.id, item.kind.activation())
            && item.kind != ItemKind::Permission
        {
            journal.call(c, &item, on, json!({"id": id, "hash": placed.hash}), Some(id)).await?;
        }
        // New or held parts stay off, even when making them switched them on: workflows and
        // routines paused, a new agent paused until the owner starts it.
        if placed.held
            && let Some(id) = &placed.id
        {
            if item.kind == ItemKind::Agent && before.is_none() {
                journal.call(c, &item, "agents.pause", json!({"id": id}), Some(id)).await?;
            } else if let Some((_, off)) = item.kind.activation()
                && keep::live(c, item.kind, id).await.is_some_and(|live| live.on == Some(true))
            {
                journal.call(c, &item, off, json!({"id": id}), Some(id)).await?;
            }
        }
        if let Some(id) = &placed.id {
            placed.base = keep::stamp(c, item.kind, id).await;
            made.insert(item.key.clone(), id.clone());
        }
        journal.checkpoint(c, placed)?;
    }
    let kept: BTreeSet<_> = journal.change.next.iter().map(|item| item.key.clone()).collect();
    for gone in old
        .iter()
        .filter(|p| !kept.contains(&p.item.key))
        .skip(journal.items.len().saturating_sub(kept.len()))
    {
        let mut g = gone.clone();
        if gone.status == ItemStatus::Done {
            match journal.change.decisions.get(&gone.item.key) {
                Some(Do::KeepDropped) => {
                    g.status = ItemStatus::Kept;
                    g.note = Some("The new version drops it, but you changed it, so it stays.".into());
                }
                Some(Do::StayRemoved) => {
                    g.status = ItemStatus::Removed;
                    g.removed_by_owner = true;
                }
                _ => match (gone.item.kind.removal(), gone.id.as_deref()) {
                    (Some(op), Some(id)) => {
                        journal.call(c, &gone.item, op, json!({"id": id}), Some(id)).await?;
                        g.status = ItemStatus::Removed;
                        g.active = false;
                    }
                    _ => g.status = ItemStatus::Kept,
                },
            }
        }
        journal.checkpoint(c, g)?;
    }
    Ok(())
}
