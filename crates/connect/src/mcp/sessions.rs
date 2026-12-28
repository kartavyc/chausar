//! A named account is its own installation. Only an OAuth grant can carry
//! server-side state between runs. Never use an address or a label as identity.
#[cfg(test)]
mod tests;

use super::*;
use chausar_kernel::{Actor, Event, Kernel, Subscriber};

const IDLE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Hash, PartialEq, Eq)]
enum Scope {
    OAuth,
    Agent(String, String),
    Workflow(String, String),
    Direct(String),
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) struct Key {
    workspace: String,
    pub(super) server: String,
    epoch: i64,
    family: String,
    scope: Scope,
}

impl Key {
    pub(super) fn new(actor: &Actor, s: &McpServer) -> Self {
        let scope = match actor {
            _ if s.signed_in && matches!(s.transport, Transport::Http { .. }) => Scope::OAuth,
            Actor::Agent { agent_id, run_id } => Scope::Agent(agent_id.clone(), run_id.clone()),
            Actor::Workflow { workflow_id, run_id, .. } => {
                Scope::Workflow(workflow_id.clone(), run_id.clone())
            }
            // Keep explicit checks and direct owner calls apart from every run.
            _ => Scope::Direct(actor.to_string()),
        };
        Self {
            workspace: s.workspace_id.clone(),
            server: s.id.clone(),
            family: s.account_of.as_ref().unwrap_or(&s.id).clone(),
            epoch: s.event_epoch,
            scope,
        }
    }

    fn run(&self) -> Option<(&'static str, &str)> {
        match &self.scope {
            Scope::Agent(_, id) => Some(("runs", id)),
            Scope::Workflow(_, id) => Some(("workflow_runs", id)),
            _ => None,
        }
    }

    pub(super) fn in_family(&self, s: &McpServer) -> bool {
        self.workspace == s.workspace_id && &self.family == s.account_of.as_ref().unwrap_or(&s.id)
    }

    pub(super) fn current(&self, s: &McpServer) -> bool {
        self.workspace == s.workspace_id && self.server == s.id && self.epoch == s.event_epoch
    }
}

// Vault revisions are process-local and never appear on the wire. A raw bearer
// token in the Vault without an OAuth registration is still run-scoped.
#[derive(PartialEq, Eq)]
pub(super) struct Revisions {
    token: Option<String>,
    fields: Vec<Option<String>>,
}

pub(super) fn revisions(ctx: &Ctx, s: &McpServer) -> Result<Revisions> {
    ctx.read(|db| {
        let revision = |suffix: &str| -> Result<_> {
            Ok(ctx.k.vault().versioned_in(db, &format!("mcp:{}:{suffix}", s.id))?.map(|(_, v)| v))
        };
        let (token, kind, fields) = match &s.transport {
            Transport::Stdio { env, .. } => (None, "env", env),
            Transport::Http { headers, .. } => (revision("token")?, "header", headers),
        };
        let fields = fields.keys().map(|k| revision(&format!("{kind}:{k}"))).collect::<Result<_>>()?;
        Ok(Revisions { token, fields })
    })
}

impl Revisions {
    pub(super) fn confirm_token(&mut self, ctx: &Ctx, s: &McpServer, token: &Secret) -> Result<()> {
        self.token = Some(ctx.read(|db| {
            let grant: Option<String> = db
                .query_row(
                    "SELECT oauth FROM mcp_servers WHERE id=? AND event_epoch=?",
                    params![s.id, s.event_epoch],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten();
            let Some(grant) =
                grant.and_then(|raw| serde_json::from_str::<crate::mcp_oauth::Stored>(&raw).ok())
            else {
                return Err(s.require_sign_in());
            };
            let (saved, version) = ctx
                .k
                .vault()
                .versioned_in(db, &format!("mcp:{}:token", s.id))?
                .ok_or_else(|| s.require_sign_in())?;
            let Transport::Http { url, .. } = &s.transport else { return Err(s.require_sign_in()) };
            if saved.expose() != token.expose()
                || !url::Url::parse(url).is_ok_and(|u| u.as_str() == grant.resource)
            {
                return Err(s.require_sign_in());
            }
            Ok(version)
        })?);
        Ok(())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.client.service().close_question();
        self.client.cancellation_token().cancel();
    }
}

// A suspended run can finish elsewhere. Never interrupt an outstanding call,
// including an owner question or a request kept alive by progress.
impl Manager {
    pub(super) fn start_reaper(&self, ctx: &Ctx) {
        self.reaper.get_or_init(|| {
            let running = Arc::downgrade(&self.running);
            let stop = ctx.k.stopping();
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = stop.cancelled() => {},
                        _ = tokio::time::sleep(Duration::from_secs(30)) => {},
                    }
                    let Some(running) = running.upgrade() else { return };
                    let mut pool = running.lock().await;
                    if stop.is_cancelled() {
                        pool.clear();
                        return;
                    }
                    pool.retain(|key, r| !key.idle(r) && !r.client.is_transport_closed());
                }
            });
        });
    }
}

impl Key {
    pub(super) fn idle(&self, r: &Running) -> bool {
        !matches!(self.scope, Scope::OAuth)
            && Arc::strong_count(&r.client) == 1
            && r.client.service().idle_for() >= IDLE
    }
}

pub(super) struct Cleanup;

#[async_trait::async_trait]
impl Subscriber for Cleanup {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = e.workspace_id.as_deref() else { return Ok(()) };
        // A rejected credential can revoke a binding outside the pool, for
        // example during event polling. Ignore failures from an older grant.
        if e.topic == "mcp_servers" && e.kind == "state" && e.data["to"] == "failed" {
            let Some(hub) = k.ext::<Hub>() else { return Ok(()) };
            let mut pool = hub.mcp.running.lock().await;
            let epoch: Option<i64> = k.db().read(|db| {
                Ok(db
                    .query_row(
                        "SELECT event_epoch FROM mcp_servers WHERE id=? AND workspace_id=?",
                        params![e.entity_id, ws],
                        |r| r.get(0),
                    )
                    .optional()?)
            })?;
            pool.retain(|key, _| key.server != e.entity_id || Some(key.epoch) == epoch);
            return Ok(());
        }
        let held = e.topic == "holds" && e.kind == "held";
        if !held
            && (e.kind != "state"
                || !matches!(
                    e.data["to"].as_str(),
                    Some("done" | "stopped" | "failed" | "blocked" | "over_budget" | "cancelled")
                ))
        {
            return Ok(());
        }
        let Some(hub) = k.ext::<Hub>() else { return Ok(()) };
        // A retry can already have opened a new connection by the time the
        // previous attempt's event is delivered.
        hub.mcp.running.lock().await.retain(|key, active| {
            key.workspace != ws
                || (!held && key.run() != Some((e.topic.as_str(), e.entity_id.as_str())))
                || active.opened_after >= e.seq
        });
        Ok(())
    }
}
