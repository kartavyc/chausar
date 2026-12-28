//! One-way, read-only copies of records whose truth lives in another module (outreach sequences,
//! careers applications). The copy is keyed by that module's id and can be rebuilt at any time; an
//! identical copy changes nothing at all.

use crate::objects::{self, Fields, Source};
use crate::types::{self, FieldKind};
use chausar_kernel::{Code, Error, NewEvent, Result, Tx, new_id};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProjectLink {
    pub rel: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Project {
    #[serde(rename = "type")]
    pub type_: String,
    /// The owning module's own id for the record.
    pub key: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub fields: Fields,
    /// Taken as given (the owning module's machine already decided it), but must be a declared state.
    #[serde(default)]
    pub state: Option<String>,
    /// Extra links besides relation fields. Replaces the projected record's earlier extra links.
    #[serde(default)]
    pub links: Vec<ProjectLink>,
    #[serde(default)]
    pub archived: bool,
    /// Delete this copy completely: its links, history and search entry. Nothing happens if it is
    /// not there.
    #[serde(default)]
    pub gone: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Projected {
    pub id: String,
    /// False when the copy was already identical and nothing was written.
    pub changed: bool,
}

pub fn project(tx: &Tx, ws: &str, p: Project, module: &str) -> Result<Projected> {
    let t = types::get(tx, ws, &p.type_)?;
    if p.gone {
        let id: Option<String> = tx
            .query_row(
                "SELECT id FROM objects WHERE workspace_id=? AND type=? AND project_key=?",
                params![ws, p.type_, p.key],
                |r| r.get(0),
            )
            .optional()?;
        let Some(id) = id else { return Ok(Projected { id: String::new(), changed: false }) };
        crate::privacy::erase(tx, &id)?;
        tx.emit(NewEvent::new(ws, "objects", "deleted", &id, json!({"type": p.type_, "by": module})))?;
        return Ok(Projected { id, changed: true });
    }
    let Some(owner) = &t.managed_by else {
        return Err(Error::invalid(format!(
            "{} are not kept by another module, so they cannot be projected.",
            t.plural
        ))
        .recovery("Save the type with managed_by set to the module that owns these records."));
    };
    if p.key.trim().is_empty() || p.key.len() > 200 {
        return Err(Error::invalid("Give the record's own id as the key."));
    }
    let mut fields = Fields::new();
    for (k, v) in p.fields {
        let f = t
            .field(&k)
            .ok_or_else(|| Error::invalid(format!("{} have no field called \"{k}\".", t.plural)))?;
        if f.kind == FieldKind::Computed {
            continue;
        }
        let v = objects::validate(tx, ws, f, v)?;
        if !v.is_null() {
            fields.insert(k, v);
        }
    }
    if let Some(s) = &p.state {
        let ok = t.states.as_ref().is_some_and(|m| m.states.iter().any(|x| &x.name == s));
        if !ok {
            return Err(Error::invalid(format!("\"{s}\" is not a state of {}.", t.plural.to_lowercase())));
        }
    }
    let mut links: Vec<(String, String)> = Vec::new();
    for l in &p.links {
        if !types::valid_key(&l.rel) || t.field(&l.rel).is_some() {
            return Err(Error::invalid(format!("\"{}\" cannot be used as an extra link name.", l.rel)));
        }
        let exists: bool = tx
            .query_row(
                &format!(
                    "SELECT 1 FROM objects o WHERE id=? AND workspace_id=? AND {}",
                    objects::visible_sql("o")
                ),
                params![l.to, ws],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if !exists {
            return Err(Error::invalid(format!(
                "The link \"{}\" points at a record that does not exist.",
                l.rel
            )));
        }
        links.push((l.rel.clone(), l.to.clone()));
    }
    links.sort();
    links.dedup();
    let title = p.title.trim().chars().take(500).collect::<String>();
    let title = if title.is_empty() { format!("Untitled {}", t.title.to_lowercase()) } else { title };
    #[allow(clippy::type_complexity)]
    let existing: Option<(String, String, String, Option<String>, Option<i64>, u32)> = tx
        .query_row(
            "SELECT id, title, fields, state, archived_at, version FROM objects WHERE workspace_id=? AND type=? AND project_key=?",
            params![ws, t.name, p.key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    let field_keys: Vec<String> =
        t.fields.iter().filter(|f| f.kind == FieldKind::Relation).map(|f| f.key.clone()).collect();
    let extra_links = |id: &str| -> Result<Vec<(String, String)>> {
        let mut q =
            tx.prepare_cached("SELECT rel, to_id FROM object_links WHERE from_id=? ORDER BY rel, to_id")?;
        let all: Vec<(String, String)> =
            q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(all.into_iter().filter(|(rel, _)| !field_keys.contains(rel)).collect())
    };
    let src = Source { source: Some(format!("projection:{owner}")) };
    let body = Value::Object(fields.clone()).to_string();
    let id = match existing {
        Some((id, old_title, old_fields, old_state, archived_at, version)) => {
            objects::check_not_forgotten(tx, ws, &id)?;
            let old: Map<String, Value> = serde_json::from_str(&old_fields).unwrap_or_default();
            if old_title == title
                && old == fields
                && old_state == p.state
                && archived_at.is_some() == p.archived
                && extra_links(&id)? == links
            {
                return Ok(Projected { id, changed: false });
            }
            let next = version + 1;
            let archived = if p.archived { Some(archived_at.unwrap_or(tx.now)) } else { None };
            tx.execute(
                "UPDATE objects SET title=?, fields=?, state=?, archived_at=?, version=?, updated_at=? WHERE id=?",
                params![title, body, p.state, archived, next, tx.now, id],
            )?;
            let mut diff = Map::new();
            for k in fields.keys().chain(old.keys()) {
                if fields.get(k) != old.get(k) && !diff.contains_key(k) {
                    diff.insert(k.clone(), json!({"from": old.get(k), "to": fields.get(k)}));
                }
            }
            if old_state != p.state {
                diff.insert("state".into(), json!({"from": old_state, "to": p.state}));
            }
            tx.execute(
                "INSERT INTO object_changes(object_id,workspace_id,version,kind,changes,source,actor,at) VALUES(?,?,?,?,?,?,?,?)",
                params![id, ws, next, "projected", Value::Object(diff).to_string(), src.source, tx.actor(), tx.now],
            )?;
            let kind = if old_state != p.state { "state" } else { "updated" };
            tx.emit(NewEvent::new(
                ws,
                "objects",
                kind,
                &id,
                json!({"type": t.name, "from": old_state, "to": p.state, "projected_by": module}),
            ))?;
            id
        }
        None => {
            let id = new_id(&t.name.chars().take(4).collect::<String>());
            tx.execute(
                "INSERT INTO objects(id,workspace_id,type,title,fields,state,version,origin,lineage,archived_at,merged_into,project_key,created_at,updated_at)
                 VALUES(?,?,?,?,?,?,1,?,'{}',?,NULL,?,?,?)",
                params![id, ws, t.name, title, body, p.state, format!("module:{owner}"), p.archived.then_some(tx.now), p.key, tx.now, tx.now],
            )?;
            tx.execute(
                "INSERT INTO object_changes(object_id,workspace_id,version,kind,changes,source,actor,at) VALUES(?,?,1,'created',?,?,?,?)",
                params![id, ws, body, src.source, tx.actor(), tx.now],
            )?;
            tx.emit(NewEvent::new(
                ws,
                "objects",
                "created",
                &id,
                json!({"type": t.name, "state": p.state, "projected_by": module}),
            ))?;
            id
        }
    };
    objects::resync(tx, ws, &t, &id, &fields, &title)?;
    crate::whose::note(tx, ws, &id, crate::whose::How::First)?;
    tx.execute(
        &format!(
            "DELETE FROM object_links WHERE from_id=? AND rel NOT IN ({})",
            field_keys
                .iter()
                .map(|k| format!("'{k}'"))
                .chain(["''".to_string()])
                .collect::<Vec<_>>()
                .join(",")
        ),
        [&id],
    )?;
    for (rel, to) in links {
        tx.execute(
            "INSERT OR IGNORE INTO object_links(workspace_id,from_id,rel,to_id,created_at) VALUES(?,?,?,?,?)",
            params![ws, id, rel, to, tx.now],
        )?;
    }
    Ok(Projected { id, changed: true })
}

/// Only Chausar's own modules may project; people and agents change the source record instead.
pub fn check_actor(actor: &chausar_kernel::Actor) -> Result<String> {
    match actor {
        chausar_kernel::Actor::System { name } => Ok(name.clone()),
        _ => Err(Error::new(Code::Denied, "Only Chausar's own modules can publish these copies.")
            .recovery("Change the record with the operation of the module that owns it.")),
    }
}
