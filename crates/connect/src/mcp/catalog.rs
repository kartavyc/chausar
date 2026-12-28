//! Keep catalogues checked under older visibility rules for comparison only
//! until rediscovery confirms which tools the model may use.
use super::*;
use chausar_kernel::{Actor, db::Db};
use std::sync::atomic::{AtomicU64, Ordering};

const VISIBILITY_VERSION: u32 = 1;

/// Missing visibility means both model and app. An explicit restriction is
/// never broadened by an unrecognized value or malformed array.
pub(super) fn model_tool(v: &Value) -> bool {
    let Some(ui) = v.pointer("/_meta/ui") else { return true };
    let Some(map) = ui.as_object() else { return false };
    match map.get("visibility") {
        None => true,
        Some(Value::Array(scope)) => {
            scope.iter().all(|value| matches!(value.as_str(), Some("model" | "app")))
                && scope.iter().any(|value| value == "model")
        }
        _ => false,
    }
}

#[derive(Deserialize, Serialize)]
struct Cached<T> {
    #[serde(flatten)]
    tool: T,
    #[serde(default)]
    model_visibility_version: u32,
}

pub(crate) fn checked(tools: &[McpTool]) -> Result<String> {
    let entries: Vec<_> =
        tools.iter().map(|tool| Cached { tool, model_visibility_version: VISIBILITY_VERSION }).collect();
    Ok(serde_json::to_string(&entries)?)
}

pub(super) fn read(r: &rusqlite::Row, compare: bool) -> rusqlite::Result<Vec<McpTool>> {
    let entries: Vec<Cached<McpTool>> = json_col(r, "tools")?;
    Ok(entries
        .into_iter()
        .filter(|entry| compare || entry.model_visibility_version == VISIBILITY_VERSION)
        .map(|entry| entry.tool)
        .collect())
}

pub(super) fn siblings<'a>(
    s: &'a McpServer,
    key: &'a Key,
    running: &'a HashMap<Key, Running>,
) -> impl Iterator<Item = &'a Running> {
    running.iter().filter_map(move |(other, r)| (other != key && other.current(s)).then_some(r))
}

// Never start another program merely to browse Connections or list tools.
// A request for an existing named tool can recheck its own server's old list.
pub(crate) async fn verify_named(ctx: &Ctx, hub: &Hub, name: &str) -> Result<()> {
    if !matches!(ctx.actor, Actor::Agent { .. } | Actor::Owner | Actor::Workflow { .. }) {
        return Ok(());
    }
    let Some((namespace, _)) = name.strip_prefix("mcp.").and_then(|s| s.split_once('.')) else {
        return Ok(());
    };
    let Ok(ws) = ctx.workspace() else { return Ok(()) };
    let server = ctx.read(|db| {
        Ok(db
            .query_row(
                &format!(
                    "{} WHERE workspace_id=? AND name=? AND state='ready' AND enabled=1 AND tools<>'[]'
                     AND json_extract(tools,'$[0].model_visibility_version') IS NOT ?",
                    offers::SERVERS
                ),
                params![ws, namespace, VISIBILITY_VERSION],
                |r| load_row(db, r, true),
            )
            .optional()?)
    })?;
    if let Some(s) = server.filter(|s| s.available() && s.tools.iter().any(|t| t.tool == name && s.chosen(t)))
    {
        // Only the session that reported a visibility change can confirm
        // its new list on an implicit lookup of an old name.
        let key = Key::new(&ctx.actor, &s);
        if siblings(&s, &key, &*hub.mcp.running.lock().await)
            .any(|r| r.listed.is_some_and(|v| v != r.client.service().watch.version()))
        {
            return Ok(());
        }
        let client = hub.mcp.client(ctx, &s).await?;
        discover(ctx, hub, &s, &client).await?;
    }
    Ok(())
}

/// A server may restrict a tool while its process stays open. Invalidate
/// persisted visibility too, so a restart cannot bring a stale listing back.
pub(super) struct Watch {
    db: Db,
    workspace: String,
    id: String,
    epoch: i64,
    version: AtomicU64,
}

impl Watch {
    pub(super) fn new(ctx: &Ctx, s: &McpServer) -> Self {
        Self {
            db: ctx.k.db().clone(),
            workspace: s.workspace_id.clone(),
            id: s.id.clone(),
            epoch: s.event_epoch,
            version: AtomicU64::new(0),
        }
    }
    pub(super) fn version(&self) -> u64 {
        self.version.load(Ordering::SeqCst)
    }
    pub(super) fn invalidate(&self) {
        self.version.fetch_add(1, Ordering::SeqCst);
        let _ = self.db.write(|tx| {
            let mut s = get(tx, &self.workspace, &self.id)?;
            s.ensure_policy()?;
            s.tools.append(&mut s.withheld);
            s.tools.append(&mut s.not_offered);
            if s.event_epoch == self.epoch && !s.tools.is_empty() {
                tx.execute(
                    "UPDATE mcp_servers SET tools=? WHERE id=?",
                    params![serde_json::to_string(&s.tools)?, self.id],
                )?;
                tx.emit(NewEvent::new(
                    &self.workspace,
                    "mcp_servers",
                    "updated",
                    &self.id,
                    json!({"tools_changed":true}),
                ))?;
            }
            Ok(())
        });
    }
}
