//! Whose a record is, as the engine remembers it: the records it hangs on through its relation
//! fields, any number of steps away, by the type of what they are (a client, an organisation),
//! from the moment it first hangs on one. A job whose own client field is empty but whose project
//! is Acme's holds Acme, the same as if its own field said so; one that says Beta as well holds both.
//!
//! The memory is a row of kind `whose` in the record's history (`object_changes`), written by the
//! engine in the same transaction as the write that caused it, never from a caller's input. No
//! operation writes or changes it. It moves only when:
//! - a record first points at something of a type it never pointed at (`first`),
//! - a merge or the undoing of one moves it, which a person said yes to (`merged`, `unmerged`),
//! - Chausar starts on a database from before this rule: what each record holds then (`existing`).
//!
//! What it holds now is read from its fields and the fields of what it hangs on. Whoever checks whether something may go out for a
//! client (connect's `record_belongs`) compares the two; a person's confirmation of a move is kept
//! there, not here. A record whose memory is missing while it holds something counts as moved.

use crate::objects::{self, Fields};
use crate::types::{self, FieldKind};
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, params};
use chausar_kernel::{Result, Tx};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

/// How far a chain is followed, in steps and in records. Past that, what it holds cannot be worked
/// out, so it holds [`FAR`] as well: such a record never matches what was remembered by accident.
const DEPTH: usize = 16;
const NODES: usize = 500;
/// Stands for whatever lies past the end of a chain too long to follow.
pub const FAR: &str = "(too far to follow)";

/// Rows written since the memory follows chains. A record whose newest row is older is looked at
/// once more at start (`note_existing`).
const SOURCE: &str = "whose2";

/// Ids pointed at, by the type of the record they point at.
pub type Held = BTreeMap<String, BTreeSet<String>>;

/// Why the memory moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    First,
    Merged,
    Unmerged,
    Existing,
}
impl How {
    fn word(self) -> &'static str {
        match self {
            How::First => "first",
            How::Merged => "merged",
            How::Unmerged => "unmerged",
            How::Existing => "existing",
        }
    }
}

/// One type's part of a record's memory, and what the record holds of that type now.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Whose {
    /// The type of the records pointed at, such as `client`.
    #[serde(rename = "type")]
    pub type_: String,
    /// What the engine remembers: empty when it never pointed at one.
    pub remembered: Vec<String>,
    /// `first`, `merged`, `unmerged` or `existing`; none when nothing is remembered.
    pub how: Option<String>,
    /// Who made the write that moved the memory.
    pub by: Option<String>,
    pub at: Option<i64>,
    /// What its relation fields hold now.
    pub now: Vec<String>,
    /// The relation fields that hold it now.
    pub fields: Vec<String>,
}

fn ids(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        _ => vec![],
    }
}

/// The records a chain reaches: each one's type and what its relation fields point at.
struct Graph {
    ty: HashMap<String, String>,
    out: HashMap<String, Vec<String>>,
    /// Some chain went on past `DEPTH` or `NODES`.
    far: bool,
}

fn relations(t: &types::TypeDef, fields: &Fields) -> Vec<(String, String)> {
    t.live_fields()
        .filter(|f| f.kind == FieldKind::Relation)
        .flat_map(|f| ids(fields.get(&f.key)).into_iter().map(move |i| (f.key.clone(), i)))
        .collect()
}

/// Everything the record hangs on, following relation fields from record to record.
fn explore(c: &Connection, ws: &str, root: &str, edges: &[(String, String)]) -> Result<Graph> {
    let mut g = Graph { ty: HashMap::new(), out: HashMap::new(), far: false };
    let mut defs: HashMap<String, Option<types::TypeDef>> = HashMap::new();
    let mut queue: VecDeque<(String, usize)> = edges.iter().map(|(_, i)| (i.clone(), 1)).collect();
    while let Some((id, depth)) = queue.pop_front() {
        if id == root || g.ty.contains_key(&id) {
            continue;
        }
        if g.ty.len() >= NODES {
            g.far = true;
            break;
        }
        let row: Option<(String, String)> = c
            .query_row(
                "SELECT type, fields FROM objects WHERE id=? AND workspace_id=?",
                params![id, ws],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((ty, raw)) = row else {
            g.ty.insert(id, "unknown".into());
            continue;
        };
        if !defs.contains_key(&ty) {
            defs.insert(ty.clone(), types::get(c, ws, &ty).ok());
        }
        let next: Vec<String> = match &defs[&ty] {
            Some(t) => relations(t, &serde_json::from_str(&raw).unwrap_or_default())
                .into_iter()
                .map(|(_, i)| i)
                .collect(),
            None => vec![],
        };
        g.ty.insert(id.clone(), ty);
        if depth >= DEPTH {
            g.far |= next.iter().any(|n| n != root);
        } else {
            queue.extend(next.iter().map(|n| (n.clone(), depth + 1)));
        }
        g.out.insert(id, next);
    }
    Ok(g)
}

/// What the record holds now, by the type of each record it hangs on, with its own relation fields
/// that lead there. For a type, a chain stops at the first record of that type: a job under Acme's
/// project holds Acme; a job whose own client is Beta under Acme's project holds both; a record of
/// Acme's that points at its parent company holds Acme, not the parent's own client. A bare link
/// (`objects.link` with any name) is not a relation field and does not count.
pub fn now(
    c: &Connection,
    ws: &str,
    id: &str,
    type_: &str,
    fields: &Fields,
) -> Result<(Held, BTreeMap<String, BTreeSet<String>>)> {
    let t = types::get(c, ws, type_)?;
    let edges = relations(&t, fields);
    let g = explore(c, ws, id, &edges)?;
    let mut held = Held::new();
    let mut by_field: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let kinds: BTreeSet<&String> = g.ty.values().collect();
    for want in kinds {
        for (key, first) in &edges {
            let mut seen = BTreeSet::new();
            let mut queue = VecDeque::from([first.clone()]);
            while let Some(n) = queue.pop_front() {
                if n == id || !seen.insert(n.clone()) {
                    continue;
                }
                let Some(ty) = g.ty.get(&n) else { continue };
                if ty == want {
                    held.entry(ty.clone()).or_default().insert(n);
                    by_field.entry(ty.clone()).or_default().insert(key.clone());
                    continue;
                }
                queue.extend(g.out.get(&n).into_iter().flatten().cloned());
            }
        }
    }
    if g.far {
        for set in held.values_mut() {
            set.insert(FAR.to_string());
        }
    }
    Ok((held, by_field))
}

/// The newest memory of a record, with how, by and when for each type.
fn remembered(c: &Connection, id: &str) -> Result<Option<Map<String, Value>>> {
    Ok(newest(c, id)?.map(|(m, _)| m))
}

/// The newest memory and whether it was written since the memory follows chains.
fn newest(c: &Connection, id: &str) -> Result<Option<(Map<String, Value>, bool)>> {
    let row: Option<(String, Option<String>)> = c
        .query_row(
            "SELECT changes, source FROM object_changes WHERE object_id=? AND kind='whose' ORDER BY id DESC LIMIT 1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.map(|(c, src)| {
        let chains = src.is_some_and(|s| s.starts_with(&format!("{SOURCE}:")));
        (serde_json::from_str::<Map<String, Value>>(&c).unwrap_or_default(), chains)
    }))
}

fn as_held(m: &Map<String, Value>) -> Held {
    m.iter()
        .map(|(t, v)| (t.clone(), ids(v.get("ids")).into_iter().collect::<BTreeSet<_>>()))
        .filter(|(_, s)| !s.is_empty())
        .collect()
}

/// Note what the record holds after a write. With `First`, only a type it never held is added,
/// and so on for every record that hangs on it: a project that first gets a client gives its jobs
/// that client too, unless they hold one already. With `Existing`, a record whose memory is from
/// before it followed chains gets the types it holds through them, and is looked at only once.
/// A merge and its undoing use [`swap`]. Nothing else ever changes it.
pub fn note(tx: &Tx, ws: &str, id: &str, how: How) -> Result<()> {
    if matches!(how, How::Merged | How::Unmerged) {
        return Err(chausar_kernel::Error::internal("a merge notes with whose::swap"));
    }
    if !note_one(tx, ws, id, how)? || how != How::First {
        return Ok(());
    }
    // What hangs on it, any number of steps back, may hold something new through it.
    let mut seen = BTreeSet::from([id.to_string()]);
    let mut queue = VecDeque::from([id.to_string()]);
    while let Some(cur) = queue.pop_front() {
        let from: Vec<String> = {
            let mut q = tx.prepare_cached(
                "SELECT DISTINCT from_id FROM object_links WHERE to_id=? AND workspace_id=?",
            )?;
            q.query_map(params![cur, ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        for f in from {
            if seen.len() >= NODES || !seen.insert(f.clone()) {
                continue;
            }
            if note_one(tx, ws, &f, How::First)? {
                queue.push_back(f);
            }
        }
    }
    Ok(())
}

/// Note one record; whether its memory gained a type.
fn note_one(tx: &Tx, ws: &str, id: &str, how: How) -> Result<bool> {
    if objects::forgotten(tx, ws, id)? {
        return Ok(false);
    }
    let row: Option<(String, String, u32)> = tx
        .query_row(
            "SELECT type, fields, version FROM objects WHERE id=? AND workspace_id=? AND merged_into IS NULL",
            params![id, ws],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((ty, fields, version)) = row else { return Ok(false) };
    let fields: Fields = serde_json::from_str(&fields).unwrap_or_default();
    let (held, _) = now(tx, ws, id, &ty, &fields)?;
    let old = newest(tx, id)?;
    if how == How::Existing && old.as_ref().is_some_and(|(_, chains)| *chains) {
        return Ok(false);
    }
    let mut m = old.map(|(m, _)| m).unwrap_or_default();
    let before = as_held(&m);
    let entry =
        |set: &BTreeSet<String>| json!({ "ids": set, "how": how.word(), "by": tx.actor(), "at": tx.now });
    let mut moved = false;
    for (t, set) in &held {
        if !before.contains_key(t) {
            m.insert(t.clone(), entry(set));
            moved = true;
        }
    }
    // A record from before this rule is noted even when it holds nothing, so it is looked at once.
    if !moved && how != How::Existing {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO object_changes(object_id,workspace_id,version,kind,changes,source,actor,at) VALUES(?,?,?,'whose',?,?,?,?)",
        params![id, ws, version, Value::Object(m).to_string(), format!("{SOURCE}:{}", how.word()), tx.actor(), tx.now],
    )?;
    Ok(moved)
}

/// Records that have no memory yet, or one from before it followed chains, noted as they are now:
/// they belong to whom they belong when this version first starts, and what they hold through
/// what they hang on is added where their memory has nothing of that type. Runs at every start
/// and finds nothing after the first.
pub fn note_existing(tx: &Tx) -> Result<usize> {
    let rows: Vec<(String, String)> = {
        let mut q = tx.prepare(&format!(
            "SELECT o.id, o.workspace_id FROM objects o WHERE o.merged_into IS NULL AND {}
             AND COALESCE((SELECT c.source FROM object_changes c WHERE c.object_id=o.id AND c.kind='whose' ORDER BY c.id DESC LIMIT 1), '') NOT LIKE '{SOURCE}:%'",
            objects::visible_sql("o")
        ))?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (id, ws) in &rows {
        // A type that no longer exists cannot be read; such a record holds nothing we can judge.
        let _ = note(tx, ws, id, How::Existing);
    }
    Ok(rows.len())
}

/// A merge the owner agreed to moved this record from `from` to `into`: wherever the memory holds
/// `from`, it holds `into` now. Only that: whatever else the record holds that nobody confirmed stays
/// unconfirmed. Undoing the merge swaps back. Whether the memory held `from`.
pub fn swap(tx: &Tx, id: &str, from: &str, into: &str, how: How) -> Result<bool> {
    let Some(mut m) = remembered(tx, id)? else { return Ok(false) };
    let version: u32 = tx.query_row("SELECT version FROM objects WHERE id=?", [id], |r| r.get(0))?;
    let ws: String = tx.query_row("SELECT workspace_id FROM objects WHERE id=?", [id], |r| r.get(0))?;
    let mut moved = false;
    for (_, e) in m.iter_mut() {
        let list = ids(e.get("ids"));
        if !list.iter().any(|i| i == from) {
            continue;
        }
        let set: BTreeSet<String> =
            list.into_iter().map(|i| if i == from { into.to_string() } else { i }).collect();
        *e = json!({ "ids": set, "how": how.word(), "by": tx.actor(), "at": tx.now, "from": from });
        moved = true;
    }
    if !moved {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO object_changes(object_id,workspace_id,version,kind,changes,source,actor,at) VALUES(?,?,?,'whose',?,?,?,?)",
        params![id, ws, version, Value::Object(m).to_string(), format!("{SOURCE}:{}", how.word()), tx.actor(), tx.now],
    )?;
    Ok(true)
}

/// A merge of `from` into `into`, for every record whose memory holds `from`, also those that only
/// hang on it through others (a job under a project of the merged client). The ids it swapped, so
/// undoing the merge swaps back exactly those.
pub fn swap_all(tx: &Tx, ws: &str, from: &str, into: &str) -> Result<Vec<String>> {
    let rows: Vec<String> = {
        let mut q = tx.prepare(&format!(
            "SELECT DISTINCT c.object_id FROM object_changes c JOIN objects o ON o.id=c.object_id
             WHERE c.workspace_id=? AND o.workspace_id=c.workspace_id AND c.kind='whose'
             AND o.merged_into IS NULL AND instr(c.changes, ?) > 0 AND {}",
            objects::visible_sql("o")
        ))?;
        q.query_map(params![ws, format!("\"{from}\"")], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    let mut out = Vec::new();
    for id in rows {
        if swap(tx, &id, from, into, How::Merged)? {
            out.push(id);
        }
    }
    Ok(out)
}

/// A record's memory and what it holds now, for every type it points at or pointed at.
pub fn of(c: &Connection, ws: &str, id: &str) -> Result<Vec<Whose>> {
    let o = objects::load_visible(c, ws, id)?;
    let (held, by_field) = now(c, ws, id, &o.type_, &o.fields)?;
    let mem = remembered(c, id)?.unwrap_or_default();
    let types: BTreeSet<String> = held.keys().cloned().chain(mem.keys().cloned()).collect();
    Ok(types
        .into_iter()
        .map(|t| {
            let e = mem.get(&t);
            Whose {
                remembered: ids(e.and_then(|e| e.get("ids"))),
                how: e.and_then(|e| e["how"].as_str().map(str::to_string)),
                by: e.and_then(|e| e["by"].as_str().map(str::to_string)),
                at: e.and_then(|e| e["at"].as_i64()),
                now: held.get(&t).map(|s| s.iter().cloned().collect()).unwrap_or_default(),
                fields: by_field.get(&t).map(|s| s.iter().cloned().collect()).unwrap_or_default(),
                type_: t,
            }
        })
        .collect())
}
