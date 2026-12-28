pub(crate) mod callback;
pub(super) mod http;

use super::{MCP_REQUEST_PREFIX, McpTaskWork};
use crate::devices::{
    Sessions,
    connections::{self, ConnectionGuard},
    model_keys::{Audience, Credential},
};
use axum::http::{HeaderMap, header};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Result, Role, new_id};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{sync::broadcast, time::Instant};

pub(super) struct Client {
    k: Kernel,
    key: Credential,
    member: ConnectionGuard,
    grant: ConnectionGuard,
}

fn auth() -> Error {
    Error::new(Code::AuthRequired, "Use an MCP client key.")
}

fn unavailable() -> Error {
    Error::new(Code::NotFound, "That MCP task or agent is unavailable.")
}

fn check_agent(k: &Kernel, db: &Connection, key: &Credential, agent: &str) -> Result<()> {
    if !key.current(db)? {
        return Err(auth());
    }
    if !key.permits_bot(k, db, agent)? {
        return Err(unavailable());
    }
    Ok(())
}

#[derive(Deserialize)]
struct Agent {
    id: String,
    name: String,
    workspace_id: String,
    state: String,
}

#[derive(Deserialize)]
struct Submitted {
    run_id: String,
}

#[derive(Deserialize)]
struct Run {
    id: String,
    workspace_id: String,
    conversation_id: String,
    actor: Actor,
    agent_id: String,
    turn: u32,
    created_at: i64,
    updated_at: i64,
    waiting: Vec<Value>,
    state: String,
    result: Option<String>,
}

fn task_agent(k: &Kernel, db: &Connection, key: &Credential, id: &str) -> Result<String> {
    let work = k.ext::<McpTaskWork>().ok_or_else(unavailable)?;
    let agent = (work.agent)(db, &key.workspace_id, &key.id, id)?.ok_or_else(unavailable)?;
    check_agent(k, db, key, &agent)?;
    Ok(agent)
}

impl Client {
    pub(super) fn open(k: Kernel, headers: &HeaderMap) -> Result<Self> {
        if headers.get_all(header::AUTHORIZATION).iter().count() != 1 {
            return Err(auth());
        }
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "))
            .ok_or_else(auth)?;
        let key = Credential::admit(&k, token, Audience::Mcp)?.ok_or_else(auth)?;
        if headers.get_all("x-chausar-workspace").iter().any(|ws| ws != key.workspace_id.as_str()) {
            return Err(unavailable());
        }
        Self::connect(k, key)
    }

    fn connect(k: Kernel, key: Credential) -> Result<Self> {
        let member = connections::track(&k, &key.device_id)?;
        let grant = connections::watch(&k, &key.id)?;
        let client = Self { k, key, member, grant };
        client.current()?;
        Ok(client)
    }

    pub(super) fn current(&self) -> Result<()> {
        if self.member.is_cancelled()
            || self.grant.is_cancelled()
            || !self.k.db().read(|db| self.key.current(db))?
        {
            return Err(auth());
        }
        Ok(())
    }

    fn ctx(&self) -> Ctx {
        let actor = Actor::Person { device_id: self.key.device_id.clone(), role: Role::Member };
        self.k.ctx(actor, Some(&self.key.workspace_id)).with_remote_origin(true)
    }

    async fn call<T: DeserializeOwned>(&self, c: &Ctx, op: &str, input: Value) -> Result<T> {
        self.current()?;
        let result = tokio::select! {
            biased;
            _ = self.member.cancelled() => return Err(auth()),
            _ = self.grant.cancelled() => return Err(auth()),
            result = c.call(op, input) => result,
        };
        self.current()?;
        Ok(serde_json::from_value(result?)?)
    }

    pub(super) async fn list(&self) -> Result<Value> {
        let agents: Vec<Agent> = self.call(&self.ctx(), "agents.list", json!({})).await?;
        self.k.db().read(|db| {
            if !self.key.current(db)? {
                return Err(auth());
            }
            let mut assigned = Vec::new();
            for agent in agents {
                if agent.workspace_id == self.key.workspace_id
                    && agent.state == "active"
                    && self.key.permits_bot(&self.k, db, &agent.id)?
                {
                    assigned.push(json!({"id":agent.id, "name":agent.name}));
                }
            }
            Ok(json!({"agents":assigned}))
        })
    }

    pub(super) async fn submit(
        &self,
        agent: String,
        message: String,
        allow_questions: bool,
    ) -> Result<String> {
        Ok(self.start(agent, message, None, allow_questions).await?.run_id)
    }

    async fn start(
        &self,
        agent: String,
        message: String,
        grant: Option<String>,
        allow_questions: bool,
    ) -> Result<Submitted> {
        self.k.db().read(|db| check_agent(&self.k, db, &self.key, &agent))?;
        // Only a new submission can opt this one request into ordinary questions.
        let request_id = new_id(if allow_questions { "interactive" } else { "req" });
        let mut request = format!("{MCP_REQUEST_PREFIX}{}:{request_id}", self.key.id);
        if let Some(id) = &grant {
            callback::bind(&mut request, id);
        }
        let (k, key, target) = (self.k.clone(), self.key.clone(), agent.clone());
        let ctx = self.ctx().with_model_request(request).with_write_check(move |db| {
            check_agent(&k, db, &key, &target)?;
            if let Some(id) = &grant {
                callback::check_grant(db, &key, id)?;
            }
            Ok(())
        });
        self.call(&ctx, "messages.send", json!({"to":[agent], "text":message})).await
    }

    async fn run(&self, id: &str) -> Result<Run> {
        let agent = self.k.db().read(|db| task_agent(&self.k, db, &self.key, id))?;
        let ctx = self.ctx();
        let run: Run = self.call(&ctx, "runs.get", json!({"id":id})).await?;
        if run.id != id
            || run.actor != ctx.actor
            || run.workspace_id != self.key.workspace_id
            || run.agent_id != agent
            || self.k.db().read(|db| task_agent(&self.k, db, &self.key, id))? != agent
        {
            return Err(unavailable());
        }
        Ok(run)
    }

    pub(super) fn can_follow(&self) -> bool {
        // This request already holds a connection guard for the issuing key.
        self.k.ext::<Sessions>().is_some_and(|s| s.count(&self.key.id) <= 20)
    }

    // Both transports subscribe before the first read. Events only wake an
    // authorized reread, including after lag or a quiet interval.
    async fn next_snapshot(
        &self,
        changes: &mut broadcast::Receiver<Arc<chausar_kernel::Event>>,
        run: &Run,
        deadline: Option<Instant>,
    ) -> Result<http::Snapshot> {
        let stopping = self.k.stopping();
        let refresh = Instant::now() + Duration::from_secs(3);
        let wake = deadline.map_or(refresh, |end| end.min(refresh));
        loop {
            tokio::select! {
                biased;
                _ = self.member.cancelled() => return Err(auth()),
                _ = self.grant.cancelled() => return Err(auth()),
                _ = stopping.cancelled() => return Err(unavailable()),
                _ = tokio::time::sleep_until(wake) => {},
                event = changes.recv() => match event {
                    Ok(e) if e.entity_id != run.id
                        && e.data["conversation_id"] != run.conversation_id
                        && e.entity_id != self.key.device_id => continue,
                    Err(broadcast::error::RecvError::Closed) => return Err(unavailable()),
                    _ => {}
                }
            }
            return self.snapshot(&run.id).await;
        }
    }

    pub(super) async fn get(&self, run_id: &str, wait_seconds: u64) -> Result<Value> {
        let deadline = Instant::now() + Duration::from_secs(wait_seconds);
        let mut changes = self.k.db().watch();
        let mut task = self.snapshot(run_id).await?;
        while task.view["status"] == "working" && Instant::now() < deadline {
            task = self.next_snapshot(&mut changes, &task.run, Some(deadline)).await?;
        }

        // Preserve the MCP final-text contract. Never expose a partial reply,
        // internal question ID, callback details or provider error.
        let run = task.run;
        let mut result = json!({
            "run_id":run.id, "state":run.state,
            "result":if run.state == "done" { run.result } else { None },
            "status":task.view["status"], "revision":task.view["revision"],
        });
        for field in ["question", "options", "multiple"] {
            if let Some(value) = task.view.get(field) {
                result[field] = value.clone();
            }
        }
        Ok(result)
    }
}
