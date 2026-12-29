//! Repair a rejected login without deleting the server and its work assignments.
//! The original origin stays fixed. Never follow a redirect with a pairing code.
use super::{Server, ServerEvent, ServerState, differs, load, unreachable};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Code, Ctx, Effect, Error, Op, Result, Secret, Setup};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ServerReconnect {
    id: String,
    /// The exact saved address the owner reviewed.
    url: String,
    code: String,
}

fn changed() -> Error {
    Error::conflict("This server connection changed. Check it again before pairing.")
}

pub(super) fn uncertain() -> Error {
    Error::new(Code::Uncertain, "Chausar could not confirm the new server login.").recovery(
        "Check the connection here. On the server, remove any unused new device before making another code.",
    )
}

pub(super) fn origin(url: &str) -> Result<()> {
    if !reqwest::Url::parse(url)
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.origin().ascii_serialization() == url)
    {
        return Err(Error::invalid(
            "Enter just the server address, without a login, path or invitation link.",
        ));
    }
    chausar_net::secret::may_carry_text(url)
}

pub(super) fn pairing_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .retry(reqwest::retry::never())
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(Error::internal)
}

fn saved(db: &Connection, i: &ServerReconnect) -> Result<Server> {
    db.query_row("SELECT * FROM servers WHERE id=?", [&i.id], load)
        .optional()?
        .filter(|s| s.url == i.url && s.state == ServerState::Refused)
        .ok_or_else(changed)
}

async fn reconnect(c: Ctx, i: ServerReconnect) -> Result<Server> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can reconnect a server."));
    }
    let _busy = crate::moving::Busy::take(&format!("reconnect:{}", i.id)).ok_or_else(changed)?;
    let key = format!("server:{}:token", i.id);
    let vault = c.k.vault();
    let prior = c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        saved(&snapshot, &i)?;
        vault.versioned_in(&snapshot, &key)
    })?;
    let url = &i.url;
    origin(url)?;
    let client = pairing_client()?;
    // An app sign-in request or a role change must never replace a working login.
    if let Some((token, _)) = &prior {
        let response = client
            .post(format!("{url}/api/op/people.me"))
            .header("x-chausar-relay", "local")
            .bearer_auth(token.expose())
            .json(&json!({}))
            .send()
            .await
            .map_err(|e| unreachable(url, e))?;
        if response.status() != reqwest::StatusCode::UNAUTHORIZED {
            return Err(changed());
        }
    }
    let preview: Value = client
        .post(format!("{url}/api/pair/preview"))
        .json(&json!({"code":i.code}))
        .send()
        .await
        .map_err(|e| unreachable(url, e))?
        .json()
        .await
        .map_err(|e| unreachable(url, e))?;
    if preview["error"]["code"] == "rate_limited" {
        return Err(Error::new(Code::RateLimited, "Wait a minute and try again."));
    }
    let review = &preview["ok"];
    let Some(revision) = review["revision"].as_str().filter(|_| review["role"] == "owner") else {
        return Err(Error::invalid(
            "Use a fresh owner code from this server. Member and viewer codes cannot reconnect it.",
        )
        .recovery("On the server, run chausar pair --role owner."));
    };
    let reply = client
        .post(format!("{url}/api/pair"))
        .json(&json!({
            "code":i.code, "revision":revision, "name":"Chausar on another computer", "platform":"engine"
        }))
        .send()
        .await
        .map_err(|_| uncertain())?;
    if reply.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(changed());
    }
    let reply: Value =
        reply.error_for_status().map_err(|_| uncertain())?.json().await.map_err(|_| uncertain())?;
    let joined = &reply["ok"];
    let token = Secret::new(
        joined["token"]
            .as_str()
            .filter(|t| !t.is_empty() && joined["role"] == "owner")
            .ok_or_else(uncertain)?,
    );
    let version = joined["version"].as_str().ok_or_else(uncertain)?;
    // Check the actual issued login and ensure this installation still has
    // each workspace entrusted to it. No workspace data is sent in this check.
    let check = |op: &str| {
        client
            .post(format!("{url}/api/op/{op}"))
            .header("x-chausar-relay", "local")
            .bearer_auth(token.expose())
            .json(&json!({}))
    };
    let who: Value = check("people.me")
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| uncertain())?
        .json()
        .await
        .map_err(|_| uncertain())?;
    if who["ok"]["role"] != "owner" {
        return Err(uncertain());
    }
    let list: Value = check("workspaces.list")
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| uncertain())?
        .json()
        .await
        .map_err(|_| uncertain())?;
    let rooms = list["ok"].as_array().ok_or_else(uncertain)?;
    c.write(|tx| {
        saved(tx, &i)?;
        if vault.revision_in(tx, &key)?.as_ref() != prior.as_ref().map(|(_, revision)| revision) {
            return Err(changed());
        }
        let mut q = tx.prepare("SELECT workspace_id FROM workers WHERE server_id=? AND state='working'")?;
        for ws in q.query_map([&i.id], |r| r.get::<_, String>(0))? {
            let ws = ws?;
            if !rooms.iter().any(|room| room["id"] == ws && room["state"] == "active") {
                return Err(changed());
            }
        }
        vault.put(tx, &key, &token)?;
        tx.execute(
            "UPDATE servers SET version=?,last_ok_at=?,last_error=NULL WHERE id=?",
            params![version, tx.now, i.id],
        )?;
        tx.advance::<super::ServerMachine>(
            &i.id,
            if differs(version) { ServerEvent::VersionDiffers } else { ServerEvent::Answered },
            None,
        )?;
        Ok(tx.query_row("SELECT * FROM servers WHERE id=?", [&i.id], load)?)
    })
    .map_err(|_| uncertain())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "servers.reconnect", "Reconnect a saved server")
            .ui_only()
            .owner_only()
            .timeout(75),
        reconnect,
    );
}
