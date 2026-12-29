//! While a command an agent started runs beyond its workspace, nothing else an agent does in the
//! same folder starts (safety findings 79 and 84). What the owner read was the command line and the
//! files as they were when it started; a command that reaches the internet or other folders can go on
//! reading for as long as it runs, so another command or a file change made meanwhile could turn what
//! it reads into something the owner never saw. Those calls are refused with the reason, and the
//! owner's own hand is never held back.
//!
//! What is held is what the command was shown: the folder it runs in and every file the question
//! shows, wherever it is. Places are compared by what they open on the disk (device and inode), never
//! by their letters. A command with that reach also does not start while an older command of an
//! agent runs in the same places, and the check and the start are one step.

use super::Spawn;
use crate::store::Store;
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Names that hold a place in the workspace, in what an agent asks for.
const PLACES: &[&str] = &["path", "from", "to", "dir", "cwd", "into", "folder", "dest", "target"];

/// What each running command was shown: its folder first, then every file.
static HOLDS: Mutex<Option<HashMap<String, Vec<PathBuf>>>> = Mutex::new(None);
/// Taken by whoever checks and starts a command, so that two cannot both pass the check.
pub(super) static START: Mutex<()> = Mutex::new(());

pub(super) fn register(id: &str, places: Vec<PathBuf>) {
    HOLDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Default::default)
        .insert(id.into(), places);
}
pub(super) fn release(id: &str) {
    if let Some(m) = HOLDS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.remove(id);
    }
}

#[cfg(unix)]
fn ident(p: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()))
}
#[cfg(not(unix))]
fn ident(p: &Path) -> Option<(u64, u64)> {
    std::fs::canonicalize(p).ok().map(|c| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        c.to_string_lossy().to_lowercase().hash(&mut h);
        (0, h.finish())
    })
}

/// What `p` and each folder above it open, for those that exist.
fn chain(p: &Path) -> Vec<(u64, u64)> {
    p.ancestors().filter_map(ident).collect()
}

/// Whether a place that may not exist yet (`named`) is, or is inside, or contains, a place that
/// does (`held`): by what they open, not by their letters.
fn touches(named: &Path, held: &Path) -> bool {
    let Some(h) = ident(held) else { return held.starts_with(named) || named.starts_with(held) };
    if chain(named).contains(&h) {
        return true;
    }
    // A named place that exists and holds the other one.
    ident(named).is_some_and(|n| chain(held).contains(&n))
}

/// A row of a running command of an agent.
struct Row {
    id: String,
    cwd: String,
    title: String,
    reach: bool,
}

fn running(k: &Kernel, ws: &str) -> Result<Vec<Row>> {
    k.db().read(|db| running_in(db, ws))
}

fn running_in(db: &rusqlite::Connection, ws: &str) -> Result<Vec<Row>> {
    let mut q = db.prepare_cached(
            "SELECT id, cwd, title, confinement FROM terminals WHERE workspace_id=? AND state='running' AND by <> 'owner'",
        )?;
    Ok(q.query_map([ws], |r| {
        let how: String = r.get(3)?;
        Ok(Row { id: r.get(0)?, cwd: r.get(1)?, title: r.get(2)?, reach: how != "confined" })
    })?
    .collect::<rusqlite::Result<_>>()?)
}

fn held_places(row: &Row) -> Option<Vec<PathBuf>> {
    HOLDS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&row.id).cloned())
}

/// Delivery already holds the write transaction. Use that same snapshot and
/// the actual places reviewed at launch. Until registration is complete we
/// cannot know whether the command also saw files outside its working folder.
pub(crate) fn blocks_delivery(db: &rusqlite::Connection, ws: &str, path: &Path) -> Result<bool> {
    Ok(running_in(db, ws)?.iter().filter(|row| row.reach).any(|row| {
        held_places(row).is_none_or(|places| {
            places.is_empty() || places.iter().any(|p| touches(path, p) || touches(p, path))
        })
    }))
}

/// Where a running command was shown things: what it was started with, or else its folder.
fn places_of(s: &Store, ws: &str, row: &Row) -> Vec<PathBuf> {
    held_places(row)
        .unwrap_or_else(|| s.locate(ws, &row.cwd).map(|l| vec![l.disk]).into_iter().flatten().collect())
}

fn close(a: &[PathBuf], b: &[PathBuf]) -> bool {
    a.iter().any(|x| b.iter().any(|y| touches(x, y) || touches(y, x)))
}

/// What to do about it, the same in both cases. Each message stands in its own `Error::new`, where
/// the list of sentences to translate finds it.
fn later(e: Error) -> Error {
    e.recovery("Try again when it has finished, or ask the owner to stop it.")
}

/// Commands of agents that run near these places, for the question to say.
pub fn running_near(c: &Ctx, spots: &[PathBuf]) -> Result<Vec<String>> {
    let ws = c.workspace()?.to_string();
    let s = Store::new(c.k.clone());
    Ok(running(&c.k, &ws)?
        .iter()
        .filter(|r| close(spots, &places_of(&s, &ws, r)))
        .map(|r| format!("\"{}\"", r.title.chars().take(60).collect::<String>()))
        .collect())
}

/// Refuses what an agent asks for where such a command is running. `v` names the places; a call that
/// names none is taken to reach the whole workspace.
pub fn check(c: &Ctx, v: &Value) -> Result<()> {
    check_except(c, v, None)
}

/// The same, leaving out the running command `id` itself: typing into it changes nothing it was
/// shown for.
pub fn check_except(c: &Ctx, v: &Value, id: Option<&str>) -> Result<()> {
    if matches!(c.actor, Actor::Owner) {
        return Ok(());
    }
    let Ok(ws) = c.workspace().map(str::to_string) else { return Ok(()) };
    let rows: Vec<Row> =
        running(&c.k, &ws)?.into_iter().filter(|r| r.reach && Some(r.id.as_str()) != id).collect();
    if rows.is_empty() {
        return Ok(());
    }
    let s = Store::new(c.k.clone());
    let mut named: Vec<PathBuf> = PLACES
        .iter()
        .filter_map(|k| v.get(*k).and_then(Value::as_str))
        .filter_map(|p| s.locate(&ws, p).ok().map(|l| l.disk))
        .collect();
    if named.is_empty() {
        named.push(s.roots(&ws)?.files);
    }
    for r in rows {
        if close(&named, &places_of(&s, &ws, &r)) {
            return Err(later(Error::new(
                Code::NotAllowedNow,
                format!(
                    "\"{}\" is running here with access beyond this workspace, and reads what the owner was shown (its folder and every file shown) for as long as it runs, so this waits.",
                    r.title.chars().take(60).collect::<String>()
                ),
            )));
        }
    }
    Ok(())
}

/// Right before a command of an agent starts, in the same step as the start: it does not start
/// where another command of an agent runs, when either of them reaches beyond the workspace.
pub(super) fn admit(k: &Kernel, s: &Spawn) -> Result<()> {
    if s.by == "owner" {
        return Ok(());
    }
    let store = Store::new(k.clone());
    let new_reach = s.confinement != super::Confinement::Confined;
    for r in running(k, &s.ws)? {
        if (new_reach || r.reach) && close(&s.places, &places_of(&store, &s.ws, &r)) {
            return Err(later(Error::new(
                Code::NotAllowedNow,
                format!(
                    "\"{}\" is running here and one of the two reaches beyond this workspace, so this does not start.",
                    r.title.chars().take(60).collect::<String>()
                ),
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delivery_respects_only_the_places_shown_to_an_unconfined_agent() -> Result<()> {
        let root = tempfile::tempdir()?;
        let work = root.path().join("work");
        let other = root.path().join("other");
        std::fs::create_dir(&work)?;
        std::fs::create_dir(&other)?;
        let file = other.join("invoice.pdf");
        let mut db = rusqlite::Connection::open_in_memory()?;
        let tx = db.transaction()?;
        tx.execute_batch(
            "CREATE TABLE terminals(id, workspace_id, cwd, title, confinement, state, by);
             INSERT INTO terminals VALUES
             ('delivery-test', 'ws','work','Review','unconfined','running','agent'),
             ('owner-test','ws','','Owner','unconfined','running','owner'),
             ('local-test','ws','','Local','confined','running','agent'),
             ('done-test','ws','','Done','unconfined','exited','agent'),
             ('elsewhere-test','another','','Other','unconfined','running','agent');",
        )?;
        // No registration yet. The working directory alone is insufficient.
        assert!(blocks_delivery(&tx, "ws", &file)?);
        register("delivery-test", vec![work.clone()]);
        assert!(!blocks_delivery(&tx, "ws", &file)?);
        assert!(blocks_delivery(&tx, "ws", &work.join("nested/new.txt"))?);
        register("delivery-test", vec![work, other]);
        assert!(blocks_delivery(&tx, "ws", &file)?);
        release("delivery-test");
        Ok(())
    }
}
