//! Each MCP task is a fresh restricted run bound to its issuing credential.

use crate::run::{self, RunKind, flow};
use crate::toolbox::Toolbox;
use chausar_kernel::{Error, Kernel, Result, Setup, ToolSpec, Tx};
use chausar_providers::runtime::ToolHost;
use chausar_server::{MODEL_CHAT_PREFIX, McpTaskWork, mcp_run_current};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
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

const ASK: &str = "messages.ask";

fn binding(key: &str) -> Option<(&str, &str)> {
    key.strip_prefix(RUN_KEY_PREFIX)?.split_once(':')
}

pub(crate) fn tools(key: Option<&str>) -> Vec<String> {
    if key.and_then(binding).is_some_and(|(_, request)| request.starts_with("interactive_")) {
        vec![ASK.into()]
    } else {
        vec![]
    }
}

pub(crate) fn asks_only(run: &run::Run) -> bool {
    matches!(run.tools.as_deref(), Some([tool]) if tool == ASK)
}

// Keep the private turn's normal sandbox. Only the in-process host receives
// this operation, with no generic dispatch, file requests or private inputs.
pub(crate) struct Questions {
    host: Toolbox,
    spec: ToolSpec,
}

fn ordinary_field(key: &str) -> bool {
    matches!(key, "question" | "options" | "multiple")
}

impl Questions {
    pub(crate) fn new(k: &Kernel, host: Toolbox) -> Result<Self> {
        // Looking up one built-in operation avoids discovery of connected tools.
        let op = k.ops().get(ASK).ok_or_else(|| Error::not_found("tool", ASK))?;
        let mut spec = op.spec.clone();
        spec.description = "Ask the task client an ordinary question, then end this turn. Never ask for private information or files.".into();
        if let Some(fields) = spec.input_schema["properties"].as_object_mut() {
            fields.retain(|key, _| ordinary_field(key));
        }
        Ok(Self { host, spec })
    }
}

#[async_trait::async_trait]
impl ToolHost for Questions {
    async fn tools(&self) -> Result<Vec<ToolSpec>> {
        Ok(vec![self.spec.clone()])
    }

    fn refused_call(&self) -> Result<()> {
        self.host.refused_call()
    }
    fn check_usage(&self, usage: &chausar_providers::runtime::Usage) -> Result<()> {
        self.host.check_usage(usage)
    }
    async fn call(&self, name: &str, input: Value) -> Result<Value> {
        if name != ASK
            || !input.as_object().is_some_and(|fields| fields.keys().all(|key| ordinary_field(key)))
            || crate::own::private_input::sensitive(&input)
        {
            self.host.admit()?;
            return Err(Error::not_found("tool", name));
        }
        self.host.call(ASK, input).await
    }
}

pub(crate) fn run_current(tx: &Tx, run: &run::Run) -> Result<bool> {
    let (key, task): (Option<String>, bool) = tx
        .prepare_cached(
            "SELECT r.key, c.origin GLOB ?2 FROM runs r JOIN conversations c ON c.id=r.conversation_id
             WHERE r.id=?1",
        )?
        .query_row(params![run.id, format!("{MODEL_CHAT_PREFIX}*{ORIGIN_SUFFIX}")], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    if !task {
        // Ordinary private messages have no client request key. Keep them available.
        return Ok(run.tools.as_deref() == Some(&[])
            && (!key.as_deref().is_some_and(|s| s.starts_with(MODEL_CHAT_PREFIX))
                || chausar_server::script_access::Policy::read(tx)?.enabled(&run.agent_id)));
    }
    let Some((client, request)) = key.as_deref().and_then(binding) else { return Ok(false) };
    if run.tools.as_deref() != Some(&[]) && !(request.starts_with("interactive_") && asks_only(run)) {
        return Ok(false);
    }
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
