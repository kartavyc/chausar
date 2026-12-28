//! The host owner approves one receiver for one local MCP credential. The client
//! must still opt in per task. Only an opaque enrollment ID travels with a run.
use super::{Client, Credential, McpTaskWork, check_agent, unavailable};
use crate::devices::{connections, model_keys};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{
    Code, Ctx, DONE, Done, Effect, Error, Event, Kernel, NewJob, Op, Result, Secret, Setup, Subscriber, Tx,
    Vault, new_id,
};
use chausar_net::{Guard, Url};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

mod delivery;
#[cfg(test)]
mod tests;

const JOB: &str = "kernel.task_callback";
const ENABLE: &str = "devices.mcp_callback_enable";
const DISABLE: &str = "devices.mcp_callback_disable";
const TIMEOUT: Duration = Duration::from_secs(15);
const MARKER: &str = ":callback:";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Enable {
    key_id: String,
    callback_url: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Disable {
    key_id: String,
}

fn destination(raw: &str) -> Result<Url> {
    let invalid = || {
        Error::invalid("Use a public HTTPS address on port 443 without credentials, a query or a fragment.")
    };
    if raw.len() > 2048
        || !raw.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://"))
        || raw.as_bytes().get(8) == Some(&b'/')
        || raw.contains(['\\', '@'])
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(invalid());
    }
    let url = Url::parse(raw).map_err(|_| invalid())?;
    let host = url.host_str().ok_or_else(invalid)?.trim_matches(['[', ']']).trim_end_matches('.');
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
        || host.parse().map_or_else(
            |_| {
                !host.contains('.')
                    || host.ends_with(".localhost")
                    || host.ends_with(".local")
                    || host.ends_with(".internal")
            },
            chausar_net::blocked,
        )
    {
        return Err(invalid());
    }
    Ok(url)
}

fn address(id: &str) -> String {
    format!("mcp_callback:{id}:address")
}
fn signing_key(id: &str) -> String {
    format!("mcp_callback:{id}:signature")
}

fn owner(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can manage MCP client keys."));
    }
    c.workspace()
}

fn active(db: &Connection, ws: &str) -> Result<()> {
    if !db.prepare_cached("SELECT 1 FROM workspaces WHERE id=? AND state='active'")?.exists([ws])?
        || chausar_kernel::hold::is_held(db, ws)?
    {
        return Err(unavailable());
    }
    Ok(())
}

fn enable(c: &Ctx, input: Enable) -> Result<Done> {
    let ws = owner(c)?;
    let url = destination(&input.callback_url)?;
    let id = new_id("cb");
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| Error::internal("callback entropy unavailable"))?;
    let secret = Secret::new(format!("whsec_{}", hex::encode(bytes)));
    c.write(|tx| {
        active(tx, ws)?;
        let key = model_keys::mcp_credential(tx, &input.key_id, ws)?.ok_or_else(unavailable)?;
        if tx.execute(
            "INSERT INTO mcp_callbacks(id,key_id,workspace_id) VALUES(?,?,?) ON CONFLICT(key_id) DO NOTHING",
            params![id, key.id, ws],
        )? == 0
        {
            return Err(Error::conflict(
                "Turn off task callbacks for this key before choosing a new address.",
            ));
        }
        c.k.vault().put(tx, &address(&id), &Secret::new(url.to_string()))?;
        c.k.vault().put(tx, &signing_key(&id), &secret)?;
        model_keys::changed(tx, "callback_enabled", &key.id)?;
        Ok(DONE)
    })
}

pub(crate) fn revoke(tx: &Tx, key: &str) -> Result<()> {
    let id: Option<String> = tx
        .query_row("DELETE FROM mcp_callbacks WHERE key_id=? RETURNING id", [key], |r| r.get(0))
        .optional()?;
    if let Some(id) = id {
        Vault::remove_named(tx, &address(&id))?;
        Vault::remove_named(tx, &signing_key(&id))?;
        model_keys::changed(tx, "callback_disabled", key)?;
    }
    Ok(())
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, ENABLE, "Allow task callbacks for an MCP client key")
            .describe("Share output and questions from opted-in tasks and their follow-ups with this address until access ends.")
            .ui_only().owner_only(),
        |c: Ctx, i: Enable| async move { enable(&c, i) },
    );
    s.ops.add(
        Op::new(Effect::Admin, DISABLE, "Turn off task callbacks for an MCP client key")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: Disable| async move {
            let ws = owner(&c)?;
            let id: Option<String> = c.write(|tx| {
                let id = tx
                    .query_row(
                        "SELECT id FROM mcp_callbacks WHERE key_id=? AND workspace_id=?",
                        params![i.key_id, ws],
                        |r| r.get(0),
                    )
                    .optional()?;
                if id.is_some() {
                    revoke(tx, &i.key_id)?;
                }
                Ok(id)
            })?;
            if let Some(id) = id
                && let Some(sessions) = c.k.ext::<crate::devices::Sessions>()
            {
                sessions.drop_device(&id);
            }
            Ok(DONE)
        },
    );
    s.subscribe(JOB, &["runs"], Watch);
    s.job(JOB, delivery::Deliver);
}

pub(super) fn check_grant(db: &Connection, key: &Credential, id: &str) -> Result<()> {
    active(db, &key.workspace_id)?;
    if !key.current(db)?
        || !db
            .prepare_cached("SELECT 1 FROM mcp_callbacks WHERE id=? AND workspace_id=? AND key_id=?")?
            .exists(params![id, key.workspace_id, key.id])?
    {
        return Err(unavailable());
    }
    Ok(())
}

pub(super) fn secret(client: &Client, id: &str) -> Result<Secret> {
    client.k.db().read(|db| {
        check_grant(db, &client.key, id)?;
        client.k.vault().versioned_in(db, &signing_key(id))?.map(|(s, _)| s).ok_or_else(unavailable)
    })
}

fn approved(client: &Client, agent: &str, url: &Url) -> Result<String> {
    client.k.db().read(|db| {
        check_agent(&client.k, db, &client.key, agent)?;
        active(db, &client.key.workspace_id)?;
        let id: String = db
            .query_row(
                "SELECT id FROM mcp_callbacks WHERE workspace_id=? AND key_id=?",
                params![client.key.workspace_id, client.key.id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(unavailable)?;
        if client.k.vault().versioned_in(db, &address(&id))?.is_none_or(|(s, _)| s.expose() != url.as_str()) {
            return Err(unavailable());
        }
        Ok(id)
    })
}

pub(super) async fn authorize(client: &Client, agent: &str, raw: &str) -> Result<String> {
    let url = destination(raw)?;
    let id = approved(client, agent, &url)?;
    // No DNS, even for validation, until both the credential and the exact URL match.
    if !matches!(
        tokio::time::timeout(TIMEOUT, chausar_net::resolve(&url, &Guard::default())).await,
        Ok(Ok(_))
    ) {
        return Err(Error::invalid("The task callback address could not be verified."));
    }
    Ok(id)
}

pub(super) fn bind(request: &mut String, id: &str) {
    request.push_str(MARKER);
    request.push_str(id);
}

pub(super) fn binding(db: &Connection, ws: &str, run: &str) -> Result<Option<String>> {
    let request: Option<String> = db.prepare_cached(
        "SELECT key FROM runs WHERE id=? AND workspace_id=? AND key GLOB 'model-client:mcp:*:callback:cb_*'",
    )?.query_row(params![run, ws], |r| r.get(0)).optional()?;
    Ok(request.and_then(|s| s.rsplit_once(MARKER).map(|(_, id)| id.to_owned())))
}

fn wake(run: &str) -> String {
    format!("{JOB}:{run}")
}

// The run creation event commits together with its binding. Replaying that event
// after a crash neither loses the subscription nor creates another delivery.
struct Watch;
#[async_trait::async_trait]
impl Subscriber for Watch {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = &e.workspace_id else { return Ok(()) };
        if k.ext::<McpTaskWork>().is_none() {
            return Ok(());
        }
        let run = &e.entity_id;
        let Some(id) = k.db().read(|db| binding(db, ws, run))? else { return Ok(()) };
        k.db().write(|tx| {
            if tx
                .prepare_cached("SELECT 1 FROM mcp_callbacks WHERE id=? AND workspace_id=?")?
                .exists(params![id, ws])?
            {
                let key = wake(run);
                tx.enqueue(NewJob::new(ws, JOB, json!(run)).dedupe(&key))?;
                tx.wake_jobs(&key)?;
            }
            Ok(())
        })
    }
}

fn resume(c: &Ctx, run: &str) -> Result<(Client, String, connections::ConnectionGuard)> {
    let ws = c.workspace()?;
    let (key, id) = c.read(|db| {
        let id = binding(db, ws, run)?.ok_or_else(unavailable)?;
        let key_id: String = db
            .query_row(
                "SELECT key_id FROM mcp_callbacks WHERE id=? AND workspace_id=?",
                params![id, ws],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(unavailable)?;
        let key = model_keys::mcp_credential(db, &key_id, ws)?.ok_or_else(unavailable)?;
        Ok((key, id))
    })?;
    let guard = connections::watch(&c.k, &id)?;
    let client = Client::connect(c.k.clone(), key)?;
    c.read(|db| check_grant(db, &client.key, &id))?;
    Ok((client, id, guard))
}
