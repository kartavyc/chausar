//! Forgetting a person. A run that was about them ends, and everything it held is cleared; where
//! they are one among others, only what is theirs goes. That the work happened, when, and what it
//! cost stays.

use crate::engine::{flow::Flow, store};
use crate::library;
use crate::machines::RunState;
use chausar_kernel::forget::{Forget, Kept, scrub, scrub_json};
use chausar_kernel::rusqlite::{self, params};
use chausar_kernel::{Result, Tx};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The person, in the two forms data can hold them.
struct Who {
    ids: Vec<String>,
    values: Vec<String>,
    low: Vec<String>,
}
impl Who {
    /// Whether a stored text speaks of them.
    fn is_in(&self, text: &str) -> bool {
        if self.ids.iter().any(|i| text.contains(i.as_str())) {
            return true;
        }
        let text = text.to_lowercase();
        self.low.iter().any(|v| text.contains(v.as_str()))
    }
    /// Their record wherever it appears whole, then their address and name in any text.
    fn clear(&self, v: &mut Value) -> bool {
        let records = self.records(v);
        scrub_json(v, &self.values) || records
    }
    fn records(&self, v: &mut Value) -> bool {
        match v {
            Value::Array(a) => a.iter_mut().fold(false, |hit, x| self.records(x) | hit),
            Value::Object(o) => {
                let theirs = o.get("id").and_then(Value::as_str).filter(|i| self.ids.iter().any(|x| x == i));
                if let Some(id) = theirs.filter(|_| o.len() > 1 && !o.contains_key("forgotten")) {
                    *v = json!({"id": id, "forgotten": true});
                    return true;
                }
                o.values_mut().fold(false, |hit, x| self.records(x) | hit)
            }
            _ => false,
        }
    }
    fn cleared(&self, text: &str) -> Option<String> {
        let mut v: Value = serde_json::from_str(text).ok()?;
        self.clear(&mut v).then(|| v.to_string())
    }
}

pub fn forget(tx: &Tx, f: &Forget) -> Result<Vec<Kept>> {
    let values = f.values();
    let who = Who {
        ids: f.ids().into_iter().filter(|i| !i.is_empty()).map(str::to_string).collect(),
        low: values.iter().map(|v| v.to_lowercase()).collect(),
        values,
    };
    let ws = f.workspace_id.as_str();
    runs(tx, ws, &who)?;
    columns(tx, "workflow_tests", "id", &["title", "body", "last"], "workspace_id=?1", &[&ws], &who)?;
    let drafts = &["prompt", "base", "draft", "doing", "waiting", "error"];
    columns(tx, "workflow_drafts", "id", drafts, "workspace_id=?1", &[&ws], &who)?;
    let mut kept = definitions(tx, ws, &who)?;
    kept.extend(routines(tx, ws, &who)?);
    Ok(kept)
}

/// Runs about them are the ones they set off: their record, their message or their name came in.
fn runs(tx: &Tx, ws: &str, who: &Who) -> Result<()> {
    let about: Vec<String> = {
        let mut q = tx.prepare("SELECT id, root_run_id, input FROM workflow_runs WHERE workspace_id=?")?;
        let mut rows = q.query([ws])?;
        let mut roots = BTreeSet::new();
        let mut ids = vec![];
        while let Some(r) = rows.next()? {
            let (id, root, input): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
            if who.is_in(&input) {
                if id == root {
                    roots.insert(id.clone());
                }
                ids.push(id);
            }
        }
        // What such a run started belongs to it.
        for root in roots {
            let mut q = tx.prepare_cached("SELECT id FROM workflow_runs WHERE root_run_id=?")?;
            ids.extend(q.query_map([&root], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?);
        }
        ids.sort();
        ids.dedup();
        ids
    };
    for id in &about {
        let run = store::run(tx, id)?;
        if !matches!(run.state, RunState::Done | RunState::Cancelled) {
            Flow::open(tx, id)?.cancel("the person it was about was forgotten")?;
        }
        const GONE: &str = "{\"forgotten\":true}";
        tx.execute(
            "UPDATE workflow_runs SET input=?2, output=iif(output IS NULL, NULL, ?2), error=iif(error IS NULL, NULL, json_object('code', coalesce(error->>'code', 'internal'), 'message', 'This run was about a person who has been forgotten.')) WHERE id=?1",
            params![id, GONE],
        )?;
        tx.execute(
            "UPDATE workflow_steps SET input=iif(input IS NULL, NULL, ?2), output=iif(output IS NULL, NULL, ?2), error=iif(error IS NULL, NULL, json_object('code', coalesce(error->>'code', 'internal'), 'message', 'This run was about a person who has been forgotten.')), wait=NULL, progress=NULL, preview=NULL, resume=NULL WHERE run_id=?1",
            params![id, GONE],
        )?;
        tx.execute(
            "UPDATE workflow_rounds SET result=iif(result IS NULL, NULL, ?2), error=NULL WHERE step_id IN (SELECT id FROM workflow_steps WHERE run_id=?1)",
            params![id, GONE],
        )?;
    }
    columns(
        tx,
        "workflow_runs",
        "id",
        &["title", "input", "output", "error"],
        "workspace_id=?1",
        &[&ws],
        who,
    )?;
    columns(
        tx,
        "workflow_steps",
        "id",
        &["input", "output", "error", "wait", "progress", "preview", "resume"],
        "workspace_id=?1",
        &[&ws],
        who,
    )?;
    columns(
        tx,
        "workflow_rounds",
        "rowid",
        &["result", "error"],
        "step_id IN (SELECT id FROM workflow_steps WHERE workspace_id=?1)",
        &[&ws],
        who,
    )
}

/// Clear them from JSON or plain text, row by row.
fn columns(
    tx: &Tx,
    table: &str,
    key: &str,
    cols: &[&str],
    which: &str,
    args: &[&dyn rusqlite::ToSql],
    who: &Who,
) -> Result<()> {
    for col in cols {
        let hits: Vec<(rusqlite::types::Value, String)> = {
            let mut q =
                tx.prepare(&format!("SELECT {key}, {col} FROM {table} WHERE {which} AND {col} IS NOT NULL"))?;
            let mut rows = q.query(args)?;
            let mut hits = vec![];
            while let Some(r) = rows.next()? {
                let text: String = r.get(1)?;
                if !who.is_in(&text) {
                    continue;
                }
                let new = match who.cleared(&text) {
                    Some(n) => Some(n),
                    None if serde_json::from_str::<Value>(&text).is_ok() => None,
                    None => scrub(&text, &who.values),
                };
                if let Some(n) = new {
                    hits.push((r.get(0)?, n));
                }
            }
            hits
        };
        for (k, new) in hits {
            tx.execute(&format!("UPDATE {table} SET {col}=?1 WHERE {key}=?2"), params![new, k])?;
        }
    }
    Ok(())
}

/// Definitions are named by their content, so a cleared one gets a new name and takes over its
/// versions and runs. One that is in use keeps what the owner wrote in it, and they are told.
fn definitions(tx: &Tx, ws: &str, who: &Who) -> Result<Vec<Kept>> {
    let mut kept = vec![];
    let mut in_use = BTreeSet::new();
    for w in library::list(tx, ws, true)? {
        let mut named = false;
        for v in [Some(w.version), w.live_version].into_iter().flatten() {
            let hash = library::hash_of(tx, &w.id, v)?;
            if who.is_in(&serde_json::to_string(&store::definition(tx, &hash)?)?) {
                in_use.insert(hash);
                named = true;
            }
        }
        if named {
            kept.push(Kept {
                what: format!("The workflow \"{}\" names them in its steps.", w.title),
                why: "You wrote it that way, and taking them out could break it. Change it, or remove it."
                    .into(),
            });
        } else {
            columns(tx, "workflows", "id", &["title", "description"], "id=?1", &[&w.id], who)?;
        }
    }
    let notes = "workflow_id IN (SELECT id FROM workflows WHERE workspace_id=?1)";
    columns(tx, "workflow_versions", "rowid", &["note"], notes, &[&ws], who)?;
    let old: Vec<(String, String)> = {
        let mut q = tx.prepare(
            "SELECT hash, body FROM workflow_definitions WHERE hash IN (SELECT hash FROM workflow_runs WHERE workspace_id=?1
             UNION SELECT v.hash FROM workflow_versions v JOIN workflows w ON w.id=v.workflow_id WHERE w.workspace_id=?1)",
        )?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (hash, body) in old {
        if in_use.contains(&hash) || !who.is_in(&body) {
            continue;
        }
        let Some(def) = who.cleared(&body).and_then(|b| serde_json::from_str(&b).ok()) else { continue };
        let new = store::keep(tx, &def)?;
        tx.execute(
            "UPDATE workflow_runs SET hash=?2 WHERE hash=?1 AND workspace_id=?3",
            params![hash, new, ws],
        )?;
        tx.execute(
            "UPDATE workflow_versions SET hash=?2 WHERE hash=?1 AND workflow_id IN (SELECT id FROM workflows WHERE workspace_id=?3)",
            params![hash, new, ws],
        )?;
        tx.execute(
            "DELETE FROM workflow_definitions WHERE hash=?1 AND NOT EXISTS (SELECT 1 FROM workflow_runs WHERE hash=?1)
             AND NOT EXISTS (SELECT 1 FROM workflow_versions WHERE hash=?1)",
            [&hash],
        )?;
    }
    Ok(kept)
}

fn routines(tx: &Tx, ws: &str, who: &Who) -> Result<Vec<Kept>> {
    let all: Vec<(String, String, String, String)> = {
        let mut q = tx.prepare("SELECT id, title, body, state FROM routines WHERE workspace_id=?")?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    let mut kept = vec![];
    for (id, title, body, state) in all {
        if state != "finished" && (who.is_in(&body) || who.is_in(&title)) {
            kept.push(Kept {
                what: format!("The routine \"{title}\" names them."),
                why: "It is still set to run as you wrote it. Change it, or remove it.".into(),
            });
            continue;
        }
        if state == "finished" {
            columns(tx, "routines", "id", &["title", "body"], "id=?1", &[&id], who)?;
        }
    }
    columns(tx, "routines", "id", &["seen"], "workspace_id=?1", &[&ws], who)?;
    columns(
        tx,
        "routine_log",
        "id",
        &["note", "recovery", "provenance"],
        "routine_id IN (SELECT id FROM routines WHERE workspace_id=?1)",
        &[&ws],
        who,
    )?;
    Ok(kept)
}
