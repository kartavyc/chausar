//! Each MCP task is a fresh restricted run bound to its issuing credential.

use crate::run::{self, RunKind, flow};
use chausar_kernel::{Error, Result, Setup, Tx};
use chausar_server::{MODEL_CHAT_PREFIX, McpTaskWork, mcp_run_current};
use rusqlite::{Connection, OptionalExtension, params};
use std::sync::Arc;

pub(super) const ORIGIN_SUFFIX: &str = ":mcp";
pub(super) const TITLE: &str = "MCP client";
const REVOKED: &str = "The MCP client key was revoked.";
pub(super) const RUN_KEY_PREFIX: &str = "model-client:mcp:";

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(McpTaskWork { agent, revoke }));
}

fn key_pattern(client: &str) -> String {
    format!("{RUN_KEY_PREFIX}{client}:*")
}

fn agent(db: &Connection, ws: &str, client: &str, id: &str) -> Result<Option<String>> {
    Ok(db
        .prepare_cached(
            "SELECT r.agent_id FROM runs r JOIN conversations c ON c.id=r.conversation_id
         WHERE r.id=? AND r.workspace_id=? AND r.key GLOB ? AND c.origin GLOB ? AND r.kind='chat'",
        )?
        .query_row(
            params![id, ws, key_pattern(client), format!("{MODEL_CHAT_PREFIX}*{ORIGIN_SUFFIX}")],
            |r| r.get(0),
        )
        .optional()?)
}

fn revoke(tx: &Tx, client: &str) -> Result<()> {
    let sql = format!(
        "SELECT r.id FROM runs r JOIN conversations c ON c.id=r.conversation_id
         WHERE r.key GLOB ? AND c.origin GLOB ? AND r.state IN {}",
        run::OPEN,
    );
    let mut q = tx.prepare_cached(&sql)?;
    let ids = q
        .query_map([key_pattern(client), format!("{MODEL_CHAT_PREFIX}*{ORIGIN_SUFFIX}")], |r| {
            r.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        flow::stop(tx, &id, REVOKED, false)?;
    }
    Ok(())
}

pub(crate) fn run_current(tx: &Tx, run: &run::Run) -> Result<bool> {
    let binding: Option<Option<String>> = tx
        .prepare_cached(
            "SELECT r.key FROM runs r JOIN conversations c ON c.id=r.conversation_id
         WHERE r.id=? AND c.origin GLOB ?",
        )?
        .query_row(params![run.id, format!("{MODEL_CHAT_PREFIX}*{ORIGIN_SUFFIX}")], |r| r.get(0))
        .optional()?;
    let Some(binding) = binding else { return Ok(true) };
    let Some((client, _request)) = binding
        .as_deref()
        .and_then(|key| key.strip_prefix(RUN_KEY_PREFIX))
        .and_then(|key| key.split_once(':'))
    else {
        return Ok(false);
    };
    mcp_run_current(tx, client, &run.workspace_id, &run.agent_id)
}

/// A client task has one run. Other operations cannot append work to its conversation.
pub(crate) fn check_start(tx: &Tx, conversation: &str, kind: RunKind, key: Option<&str>) -> Result<()> {
    if kind == RunKind::Chat && key.is_some_and(|key| key.starts_with(RUN_KEY_PREFIX)) {
        return Ok(());
    }
    let is_task = tx
        .prepare_cached("SELECT 1 FROM conversations WHERE id=? AND origin GLOB ?")?
        .exists(params![conversation, format!("{MODEL_CHAT_PREFIX}*{ORIGIN_SUFFIX}")])?;
    if is_task {
        return Err(Error::invalid("Submit a new MCP task in the client."));
    }
    Ok(())
}
