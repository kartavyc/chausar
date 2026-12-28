//! The saved team policy follows the destination workspace. A server is shared
//! only when it was installed through a stored owner offer, never by its label
//! or caller-supplied origin. This also covers legacy imports and API bridges.

use super::{Hub, McpServer, dispatch, get, list};
use chausar_kernel::db::Db;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Ctx, Error, Event, Kernel, Result, Subscriber};
use rmcp::transport::Transport;
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::Mutex;

pub(super) fn restricted(db: &Connection, workspace: &str) -> Result<bool> {
    // Connect also runs by itself, without the server module or saved teams.
    if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='restricted_tool_workspaces' AND type='view')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(false);
    }
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM restricted_tool_workspaces WHERE workspace_id=?)",
        [workspace],
        |r| r.get(0),
    )?)
}

fn denied() -> Error {
    Error::new(Code::Denied, "Personal integrations are switched off for this team.")
        .recovery("The owner can allow personal integrations in Settings.")
}

pub(crate) fn require_personal(db: &Connection, workspace: &str) -> Result<()> {
    if restricted(db, workspace)? { Err(denied()) } else { Ok(()) }
}

impl McpServer {
    pub(crate) fn ensure_policy(&self) -> Result<()> {
        if self.restricted { Err(denied()) } else { Ok(()) }
    }
}

/// Refuse before asking the owner to approve a call that the policy blocks.
pub(super) async fn ready(ctx: Ctx, input: Value) -> Result<()> {
    let id = input["id"].as_str().unwrap_or_default();
    ctx.read(|db| get(db, ctx.workspace()?, id)?.ensure_policy())
}

/// A live transport may already be open when the owner changes the policy.
#[derive(Clone)]
pub(crate) struct Live {
    db: Db,
    workspace: String,
    server: String,
}

impl Live {
    pub(crate) fn new(ctx: &Ctx, s: &McpServer) -> Self {
        Self { db: ctx.k.db().clone(), workspace: s.workspace_id.clone(), server: s.id.clone() }
    }

    pub(crate) fn check(&self) -> Result<()> {
        self.db.read(|db| {
            if !restricted(db, &self.workspace)? {
                return Ok(());
            }
            let offered: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM mcp_servers
                 WHERE id=? AND workspace_id=? AND offer_id IS NOT NULL AND state<>'removed')",
                params![self.server, self.workspace],
                |r| r.get(0),
            )?;
            if offered { Ok(()) } else { Err(denied()) }
        })
    }

    pub(super) fn check_send(
        &self,
        handoff: Option<(dispatch::Handoff, rmcp::model::RequestId)>,
    ) -> Result<()> {
        handoff.map_or_else(|| self.check(), |(call, id)| call.check(id))
    }
}

pub(super) struct StopRestricted;

#[async_trait::async_trait]
impl Subscriber for StopRestricted {
    async fn on_event(&self, k: &Kernel, event: &Event) -> Result<()> {
        let Some(ws) = event.workspace_id.as_deref().filter(|_| event.kind == "policy_changed") else {
            return Ok(());
        };
        let Some(hub) = k.ext::<Hub>() else { return Ok(()) };
        let ids = k.db().read(|db| {
            Ok(list(db, ws)?.into_iter().filter(|s| s.restricted).map(|s| s.id).collect::<Vec<_>>())
        })?;
        for id in ids {
            hub.mcp.cancel_sign_in(&id);
            hub.mcp.stop(&id).await;
        }
        Ok(())
    }
}

pub(super) struct Stdio(rmcp::transport::TokioChildProcess, Live, Arc<Mutex<()>>);

impl Stdio {
    pub(super) fn new(transport: rmcp::transport::TokioChildProcess, live: Live) -> Self {
        Self(transport, live, Arc::new(Mutex::new(())))
    }
}

impl Transport<rmcp::RoleClient> for Stdio {
    type Error = std::io::Error;

    fn send(
        &mut self,
        item: rmcp::model::ClientJsonRpcMessage,
    ) -> impl Future<Output = std::io::Result<()>> + Send + 'static {
        let live = self.1.clone();
        let writer = self.2.clone();
        let handoff = dispatch::handoff(&item);
        let send = self.0.send(item);
        async move {
            // The SDK can schedule several writes. Check after earlier messages flush.
            let _writer = writer.lock().await;
            live.check_send(handoff).map_err(std::io::Error::other)?;
            send.await
        }
    }

    async fn receive(&mut self) -> Option<rmcp::model::ServerJsonRpcMessage> {
        self.0.receive().await
    }

    async fn close(&mut self) -> std::io::Result<()> {
        self.0.close().await
    }
}
