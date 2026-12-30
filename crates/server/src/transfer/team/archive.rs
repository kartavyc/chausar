//! The optional format-2 header extension contains only inert author labels and
//! references to tasks in this file. It never carries the matching decisions.
use super::{Receipt, latest, roster};
use crate::transfer::{bytes, instance};
use chausar_kernel::{Error, Kernel, Result, base, new_id, rusqlite::Connection};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Author {
    pub key: String,
    pub name: String,
    pub tasks: Vec<String>,
}

pub(in crate::transfer) fn validate(k: &Kernel, authors: &[Author]) -> Result<()> {
    let mut keys = BTreeSet::new();
    let mut tasks = BTreeSet::new();
    let bridge = k.ext::<instance::InstanceAgents>();
    if authors.len() > 2000
        || authors.iter().any(|a| {
            !a.key.starts_with("author_")
                || !bytes::is_id(&a.key)
                || !keys.insert(&a.key)
                || !a.name.is_empty()
                    && !bridge.as_ref().is_some_and(|b| instance::archive::valid_business(&a.name, b))
                || a.tasks.iter().any(|id| !bytes::is_id(id) || !tasks.insert(id))
        })
        || tasks.len() > 100_000
    {
        return Err(Error::invalid("Check the teammate list and export this workspace again."));
    }
    Ok(())
}

pub(in crate::transfer) fn collect(
    k: &Kernel,
    db: &Connection,
    ws: &str,
) -> Result<(Vec<Author>, BTreeMap<String, String>)> {
    let mut senders = BTreeMap::new();
    let mut authors = vec![];
    let Some(bridge) = k.ext::<instance::InstanceAgents>() else { return Ok((authors, senders)) };
    if base::workspace(db, ws)?.kind != base::WorkspaceKind::Business {
        return Ok((authors, senders));
    }
    let people = roster(k, db, ws)?;
    let mut previous = BTreeMap::new();
    if let Some((_, mut counts)) = latest(db, ws)?
        && let Some(team) = counts.get_mut("_team")
    {
        let receipt: Receipt = serde_json::from_value(team.take())?;
        for mut a in receipt.authors {
            if let Some(key) = receipt.decisions.get(&a.key).and_then(|d| d.target.as_ref()) {
                previous.insert(key.clone(), a.key.clone());
                a.tasks.clear();
            }
            authors.push(a);
        }
    }
    if authors.is_empty() && people.is_empty() {
        return Ok((authors, senders));
    }
    // Preserve pending work on a second move, unless it was closed, cleared or
    // reassigned in the meantime. Match by the continuous grant only on this host.
    let mut q = db.prepare(
        "SELECT t.id,p.person_key,p.revision FROM tasks t LEFT JOIN task_people p ON p.task_id=t.id
         WHERE t.workspace_id=? AND t.state NOT IN ('done','cancelled')
         AND NOT EXISTS(SELECT 1 FROM task_set_aside WHERE id=t.id AND state<>'on_board') ORDER BY t.id",
    )?;
    let pending: BTreeSet<_> = authors.iter().flat_map(|a| a.tasks.iter().cloned()).collect();
    let mut open = BTreeSet::new();
    let mut assigned: BTreeMap<_, Vec<String>> =
        people.iter().map(|(p, _)| (p.key.clone(), vec![])).collect();
    let mut total = 0;
    let mut rows = q.query([ws])?;
    while let Some(row) = rows.next()? {
        if let Some(person) = row.get::<_, Option<String>>(1)? {
            if let Some(ids) = assigned.get_mut(&person) {
                total += 1;
                if total > 100_000 {
                    return Err(Error::invalid("Check the teammate list and export this workspace again."));
                }
                ids.push(row.get(0)?);
            }
        } else if row.get::<_, Option<String>>(2)?.is_none() {
            let id: String = row.get(0)?;
            if pending.contains(&id) {
                open.insert(id);
            }
        }
    }
    for a in &mut authors {
        a.tasks.retain(|id| open.contains(id));
        senders.insert(a.key.clone(), a.key.clone());
    }
    for (person, devices) in people {
        let key = previous.remove(&person.key).unwrap_or_else(|| new_id("author"));
        let tasks = assigned.remove(&person.key).unwrap_or_default();
        for (id, _, _) in devices {
            senders.insert(id, key.clone());
        }
        if let Some(a) = authors.iter_mut().find(|a| a.key == key) {
            a.tasks = tasks;
        } else {
            let name = if instance::archive::valid_business(&person.name, &bridge) {
                person.name
            } else {
                String::new()
            };
            authors.push(Author { key, name, tasks });
        }
    }
    validate(k, &authors)?;
    Ok((authors, senders))
}

// A member's message is history, never proof that a device here wrote it. Even
// old files or hand-edited device IDs must not acquire local editing rights.
pub(in crate::transfer) fn portable_sender(
    cols: &[String],
    row: &mut [Value],
    senders: &mut BTreeMap<String, String>,
) {
    if cols.iter().position(|c| c == "sender").is_some_and(|i| row[i] == "person")
        && let Some(i) = cols.iter().position(|c| c == "device_id")
        && let Some(id) = row[i].as_str()
    {
        row[i] = Value::String(senders.entry(id.into()).or_insert_with(|| new_id("author")).clone());
    }
}
