//! A download is a fixed projection of visible events. Never serialize the event itself:
//! payloads, entity names and even the suffix of a system actor can be arbitrary text.
use super::{Event, NewEvent};
use crate::{Actor, Ctx, Ms, Result, Role, Theirs, Tx, people::nothing_here};
use rusqlite::params;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const PAGE_SIZE: usize = 500;
const MAX_BYTES: usize = 192 * 1024;

#[derive(Serialize, JsonSchema)]
pub struct TeamAuditDownload {
    jsonl: String,
    count: usize,
    next_before: Option<i64>,
}

fn actor_label(actor: &str) -> String {
    match actor {
        "owner" => "owner".into(),
        _ => match actor.split_once(':') {
            Some((kind @ ("person" | "agent" | "workflow"), _)) => {
                // Correlate activity without publishing device identifiers or display names.
                format!("{kind}:{}", hex::encode(&Sha256::digest(actor.as_bytes())[..12]))
            }
            _ => "system".into(),
        },
    }
}

/// The server resolves the active team rooms and verifies membership under this write lock.
/// Members only get actions made with their current device identity. The live feed rules
/// still apply to the full event, including references we won't put in the file.
pub fn team_download(
    c: &Ctx,
    tx: &Tx,
    rooms: BTreeSet<String>,
    since: Ms,
    before: Option<i64>,
) -> Result<TeamAuditDownload> {
    let ws = c.workspace()?;
    let only = match &c.actor {
        Actor::Owner => None,
        Actor::Person { role: Role::Member, .. } => Some(c.actor.to_string()),
        _ => return Err(nothing_here()),
    };
    if !rooms.contains(ws) {
        return Err(nothing_here());
    }
    // Include the export itself in a fresh download, even for a new member. A failed
    // query or commit rolls this back. The event contains no counts from private rooms.
    tx.emit(NewEvent::new(
        ws,
        "audit_log",
        "exported",
        ws,
        json!({"own_only": only.is_some(), "older": before.is_some()}),
    ))?;
    let ids = serde_json::to_string(&rooms)?;
    let scope = Theirs::These(rooms);
    // Only these fixed words may be copied from storage. Bound the number and size of
    // records decoded for visibility checks, including when most records are private.
    let mut q = tx.prepare_cached(
        "SELECT * FROM events
         WHERE workspace_id IN (SELECT value FROM json_each(?1))
           AND seq < ?2 AND at >= ?3 AND (?4 IS NULL OR actor=?4)
           AND topic IN ('workspaces','policies','approvals','receipts','agents','skills',
                         'connections','mcp_servers','conversations','messages','tasks',
                         'workflows','routines','privacy','holds','team_names','audit_log')
           AND kind IN ('created','updated','deleted','state','archived','restored','cleared',
                        'held','lifted','forgotten','changed','policy_changed','exported')
           AND length(CAST(data AS BLOB)) <= 65536
           AND length(CAST(entity_id AS BLOB)) <= 512 AND length(CAST(actor AS BLOB)) <= 256
         ORDER BY seq DESC LIMIT 1000",
    )?;
    let events = q.query_map(params![ids, before.unwrap_or(i64::MAX), since, only], Event::from_row)?;
    let mut page = TeamAuditDownload { jsonl: String::new(), count: 0, next_before: None };
    let mut last = None;
    for row in events {
        let e = row?;
        if !c.k.may_hear(&c.actor, &scope, &e) {
            continue;
        }
        let line = serde_json::to_string(&json!({
            "seq": e.seq, "at": e.at, "workspace_id": e.workspace_id,
            "actor": actor_label(&e.actor), "action": format!("{}.{}", e.topic, e.kind),
        }))?;
        if page.count == PAGE_SIZE || page.jsonl.len() + line.len() >= MAX_BYTES {
            page.next_before = last;
            break;
        }
        page.jsonl.push_str(&line);
        page.jsonl.push('\n');
        page.count += 1;
        last = Some(e.seq);
    }
    Ok(page)
}
