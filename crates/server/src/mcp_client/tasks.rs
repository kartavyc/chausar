use super::{MCP_REQUEST_PREFIX, McpTaskWork};
use crate::devices::{
    connections::{self, ConnectionGuard},
    model_keys::{Audience, Credential},
};
use axum::http::{HeaderMap, header};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Result, Role, new_id};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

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
    state: String,
    result: Option<String>,
}

impl Client {
    pub(super) fn open(k: Kernel, headers: &HeaderMap) -> Result<Self> {
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "))
            .ok_or_else(auth)?;
        let key = Credential::admit(&k, token, Audience::Mcp)?.ok_or_else(auth)?;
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

    pub(super) async fn submit(&self, agent: String, message: String) -> Result<Value> {
        self.k.db().read(|db| check_agent(&self.k, db, &self.key, &agent))?;
        let request = format!("{MCP_REQUEST_PREFIX}{}:{}", self.key.id, new_id("req"));
        let (k, key, target) = (self.k.clone(), self.key.clone(), agent.clone());
        let ctx = self
            .ctx()
            .with_model_request(request)
            .with_write_check(move |db| check_agent(&k, db, &key, &target));
        let sent: Submitted = self.call(&ctx, "messages.send", json!({"to":[agent], "text":message})).await?;
        Ok(json!({"run_id":sent.run_id}))
    }

    pub(super) async fn get(&self, run_id: String) -> Result<Value> {
        let work = self.k.ext::<McpTaskWork>().ok_or_else(unavailable)?;
        let check = || {
            self.k.db().read(|db| {
                if !self.key.current(db)? {
                    return Err(auth());
                }
                let agent = (work.agent)(db, &self.key.workspace_id, &self.key.id, &run_id)?
                    .ok_or_else(unavailable)?;
                check_agent(&self.k, db, &self.key, &agent)
            })
        };
        check()?;
        let mut run: Run = self.call(&self.ctx(), "runs.get", json!({"id":run_id})).await?;
        check()?;
        if run.state != "done" {
            run.result = None;
        }
        Ok(json!({"run_id":run.id, "state":run.state, "result":run.result}))
    }
}
