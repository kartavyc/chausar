//! Saved calls can contain private notebook data, including copies made by history tools.

use super::{Run, RunCall};
use crate::conversation::folder_access;
use chausar_kernel::{Actor, Result, enum_col, json_col};
use rusqlite::{Connection, OptionalExtension, Row};
use serde_json::json;

#[derive(Clone, Copy)]
pub(crate) enum Payload<'a> {
    Diagnostics,
    Notebook(Option<&'a [String]>),
    Owner,
}

impl Payload<'_> {
    fn shows(self, name: &str) -> bool {
        if folder_access::is_tool(name) {
            return false;
        }
        match name {
            // Older snapshots can contain payloads from someone else's notebook.
            "runs.calls" | "runs.output" => matches!(self, Self::Owner),
            name if name.starts_with("memory.") => match self {
                Self::Notebook(tools) => crate::only::within(tools, name),
                Self::Owner => true,
                Self::Diagnostics => false,
            },
            _ => true,
        }
    }
}

fn stored_run(db: &Connection, id: &str) -> Result<Option<Run>> {
    Ok(db.prepare_cached("SELECT * FROM runs WHERE id=?")?.query_row([id], super::load).optional()?)
}

fn same_notebook(db: &Connection, source: &Run, reader: &Run) -> Result<bool> {
    Ok(source.workspace_id == reader.workspace_id
        && source.agent_id == reader.agent_id
        && crate::memory::allows_private(db, reader)?
        && (source.id == reader.id || crate::memory::allows_private(db, source)?))
}

pub(super) fn for_reader(db: &Connection, source: &Run, actor: &Actor) -> Result<Vec<RunCall>> {
    let mut calls = if *actor == Actor::Owner {
        list(db, &source.id, Payload::Owner)?
    } else if let Actor::Agent { agent_id, run_id } = actor
        && *agent_id == source.agent_id
        && let Some(reader) = stored_run(db, run_id)?
        && same_notebook(db, source, &reader)?
    {
        list(db, &source.id, Payload::Notebook(reader.tools.as_deref()))?
    } else {
        list(db, &source.id, Payload::Diagnostics)?
    };
    // An abandoned host call can still return a real receipt. Do not retire the stored call
    // here or change what replay sees. Only its originating turn can show live activity.
    for call in &mut calls {
        if call.state == crate::toolbox::CallState::Started
            && !(source.turn_open && source.state == super::RunState::Working && source.turn == call.turn)
        {
            call.state = crate::toolbox::CallState::Lost;
        }
    }
    Ok(calls)
}

pub(crate) fn may_page(db: &Connection, source: &str, reader: &str, name: &str) -> Result<bool> {
    if Payload::Diagnostics.shows(name) {
        return Ok(true);
    }
    if !Payload::Notebook(None).shows(name) {
        return Ok(false);
    }
    let (Some(source), Some(reader)) = (stored_run(db, source)?, stored_run(db, reader)?) else {
        return Ok(false);
    };
    Ok(Payload::Notebook(reader.tools.as_deref()).shows(name) && same_notebook(db, &source, &reader)?)
}

pub(crate) fn list(db: &Connection, run: &str, payload: Payload<'_>) -> Result<Vec<RunCall>> {
    let mut q = db.prepare_cached("SELECT * FROM run_calls WHERE run_id=? ORDER BY created_at, id")?;
    Ok(q.query_map([run], |row| load(row, payload))?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn load(r: &Row, payload: Payload<'_>) -> rusqlite::Result<RunCall> {
    let name: String = r.get("name")?;
    let shows = payload.shows(&name);
    Ok(RunCall {
        id: r.get("id")?,
        run_id: r.get("run_id")?,
        turn: r.get("turn")?,
        name,
        title: r.get("title")?,
        effect: enum_col(r, "effect")?,
        state: enum_col(r, "state")?,
        input: if shows { json_col(r, "input")? } else { json!({}) },
        output: if shows {
            r.get::<_, Option<String>>("output")?.and_then(|s| serde_json::from_str(&s).ok())
        } else {
            None
        },
        approval_id: if shows { r.get("approval_id")? } else { None },
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
