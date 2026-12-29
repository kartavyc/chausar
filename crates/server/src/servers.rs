//! Other engines this one knows: a VPS, a second computer. A "server" is an address plus a
//! device token kept in the vault. Everything about it (health, resources, logs, work) is asked
//! of that engine through the same operations, so each engine stays independent: one can be
//! upgraded, stopped or moved without the others.

mod reconnect;

use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{
    Actor, ById, Code, Ctx, DONE, Done, Effect, Empty, Error, Op, Result, Secret, Setup, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

chausar_kernel::machine! {
    /// Another engine of the owner's, as this one last found it.
    ServerMachine: "server" on "servers";
    states ServerState {
        Answering = "answering" ("It answers, with the same version as this computer."),
        NotAnswering = "not_answering" ("Nothing answered the last time it was asked."),
        OtherVersion = "other_version" ("It answers, with another version than this computer."),
        Refused = "refused" ("It answers, and no longer accepts this computer.")
    }
    events ServerEvent { Answered = "answered", NoAnswer = "no_answer", VersionDiffers = "version_differs", Refuses = "refuses" }
    Answering: NoAnswer => NotAnswering, VersionDiffers => OtherVersion, Refuses => Refused;
    NotAnswering: Answered => Answering, VersionDiffers => OtherVersion, Refuses => Refused;
    OtherVersion: Answered => Answering, NoAnswer => NotAnswering, Refuses => Refused;
    Refused: Answered => Answering, NoAnswer => NotAnswering, VersionDiffers => OtherVersion;
}

/// This engine's version; another engine with a different one is shown as such.
pub use chausar_kernel::VERSION;
/// Whether another engine runs another version. Only the plain version counts: what follows `+`
/// only says which build it is.
pub(crate) fn differs(theirs: &str) -> bool {
    chausar_kernel::plain_version(theirs) != chausar_kernel::plain_version(VERSION)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub url: String,
    pub version: Option<String>,
    pub added_at: i64,
    /// When it last answered.
    pub last_ok_at: Option<i64>,
    /// What went wrong the last time, in plain words.
    pub last_error: Option<String>,
    pub state: ServerState,
    /// What is wrong now, in plain words, and the one thing to do about it. Empty while it answers.
    pub problem: Option<String>,
    pub next_step: Option<String>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ServerAdd {
    pub name: String,
    /// `https://chausar.example.org` or `http://127.0.0.1:4681`.
    pub url: String,
    /// A pairing code made on that engine (`chausar pair` there, or Settings, Devices).
    #[serde(default)]
    pub code: Option<String>,
    /// Or a token already issued by it.
    #[serde(default)]
    pub token: Option<String>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ServerCall {
    pub id: String,
    pub op: String,
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub workspace: Option<String>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ServerLogs {
    pub id: String,
    #[serde(default)]
    pub lines: Option<usize>,
}
pub use crate::moving::{MoveWorkspace, Moved};
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct LogsInput {
    #[serde(default)]
    pub lines: Option<usize>,
}

pub(crate) fn load(r: &chausar_kernel::rusqlite::Row) -> chausar_kernel::rusqlite::Result<Server> {
    Ok(said(Server {
        id: r.get("id")?,
        name: r.get("name")?,
        url: r.get("url")?,
        version: r.get("version")?,
        added_at: r.get("added_at")?,
        last_ok_at: r.get("last_ok_at")?,
        last_error: r.get("last_error")?,
        state: chausar_kernel::db::enum_col(r, "state")?,
        problem: None,
        next_step: None,
    }))
}
/// The problem and next step for its state, in plain words.
fn said(mut s: Server) -> Server {
    let told = match s.state {
        ServerState::Answering => Told { problem: None, next_step: None },
        ServerState::NotAnswering => Told {
            problem: Some(match &s.last_error {
                Some(e) => e.clone(),
                None => "It is not answering.".into(),
            }),
            next_step: Some("Check that Chausar is running there (chausar status on that computer) and that its address or tunnel still works, then check again.".into()),
        },
        ServerState::OtherVersion => Told {
            problem: Some(format!("It runs version {}, and this computer runs {VERSION}.", s.version.as_deref().unwrap_or("unknown"))),
            next_step: Some("Update the older one: chausar deploy for a server, or update this app.".into()),
        },
        ServerState::Refused => Told {
            problem: Some("It no longer accepts this computer.".into()),
            next_step: Some("On the server, run chausar pair --role owner. Reconnect here with the new code.".into()),
        },
    };
    s.problem = told.problem;
    s.next_step = told.next_step;
    s
}
/// What is wrong and what to do, as the screen shows them.
struct Told {
    problem: Option<String>,
    next_step: Option<String>,
}
/// What happened when it was last asked.
pub(crate) enum Heard {
    Answered,
    NoAnswer(String),
    Refused,
}
/// Write down what was heard, changing its state through its machine only when it changed.
pub(crate) fn heard(k: &chausar_kernel::Kernel, id: &str, h: Heard) {
    heard_for(k, id, h, None);
}

// A late reply from a replaced login must not mark the new one refused.
fn heard_for(k: &chausar_kernel::Kernel, id: &str, h: Heard, revision: Option<&str>) {
    let r = k.db().write(|tx| {
        if revision.is_some()
            && k.vault().revision_in(tx, &format!("server:{id}:token"))?.as_deref() != revision
        {
            return Ok(());
        }
        let Some((state, version)): Option<(String, Option<String>)> = tx
            .query_row("SELECT state, version FROM servers WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?
        else {
            return Ok(());
        };
        let (to, event, why) = match &h {
            Heard::Answered if version.as_deref().is_some_and(differs) => {
                (ServerState::OtherVersion, ServerEvent::VersionDiffers, None)
            }
            Heard::Answered => (ServerState::Answering, ServerEvent::Answered, None),
            Heard::NoAnswer(why) => (ServerState::NotAnswering, ServerEvent::NoAnswer, Some(why.as_str())),
            Heard::Refused => (ServerState::Refused, ServerEvent::Refuses, None),
        };
        match &h {
            Heard::NoAnswer(why) => {
                tx.execute("UPDATE servers SET last_error=? WHERE id=?", params![why, id])?;
            }
            _ => {
                tx.execute(
                    "UPDATE servers SET last_ok_at=?, last_error=NULL WHERE id=?",
                    params![tx.now, id],
                )?;
            }
        }
        if state != to.as_str() {
            tx.advance::<ServerMachine>(id, event, why)?;
        }
        Ok(())
    });
    if let Err(e) = r {
        tracing::warn!(error = ?e, server = %id, "could not write down how another engine answered");
    }
}
/// Why a request did not get through, in plain words.
pub(crate) fn why_not(e: &reqwest::Error) -> String {
    let told = if e.is_timeout() {
        Told { problem: Some("It took too long to answer.".into()), next_step: None }
    } else if e.is_connect() {
        Told { problem: Some("Nothing answers at its address.".into()), next_step: None }
    } else {
        Told { problem: Some("It could not be reached.".into()), next_step: None }
    };
    told.problem.unwrap_or_default()
}
fn owner(c: &Ctx) -> Result<()> {
    match c.actor {
        Actor::Owner | Actor::System { .. } => Ok(()),
        _ => Err(Error::new(Code::Denied, "Only the owner can manage servers.")),
    }
}
pub(crate) fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .redirect(chausar_net::secret::redirects())
        .build()
        .unwrap_or_default()
}
pub(crate) fn unreachable(url: &str, e: impl std::fmt::Display) -> Error {
    Error::unavailable(format!("Chausar at {url} is not answering."))
        .recovery("Check that it is running and reachable from here (chausar status on that machine).")
        .detail(e)
}

/// One call to another engine with its stored token.
pub async fn remote_call(c: &Ctx, id: &str, op: &str, input: Value, ws: Option<&str>) -> Result<Value> {
    chausar_kernel::saved_signins::check_indirect(op, &input)?;
    let s: Server = c.read(|db| {
        db.query_row("SELECT * FROM servers WHERE id=?", [id], load)
            .optional()?
            .ok_or_else(|| Error::not_found("server", id))
    })?;
    chausar_net::secret::may_carry_text(&s.url)?;
    let Some((token, revision)) = c.read(|db| c.k.vault().versioned_in(db, &format!("server:{id}:token")))?
    else {
        heard(&c.k, id, Heard::Refused);
        return Err(Error::new(Code::AuthRequired, format!("Chausar has no way to sign in to {}.", s.name))
            .recovery("On the server, run chausar pair --role owner. Reconnect here with the new code."));
    };
    let record = |h| heard_for(&c.k, id, h, Some(&revision));
    // Even when the other engine is on loopback an engine relay is never
    // the person at its screen. Paired device authority still applies.
    let mut req = client()
        .post(format!("{}/api/op/{op}", s.url))
        .header("x-chausar-relay", if c.is_host_owner() { "local" } else { "remote" })
        .bearer_auth(token.expose())
        .json(&input);
    if let Some(w) = ws {
        req = req.header("x-chausar-workspace", w);
    }
    let res = req.send().await;
    let body: Value = match res {
        Ok(r) => match r.json().await {
            Ok(v) => v,
            Err(e) => {
                record(Heard::NoAnswer(
                    Told {
                        problem: Some("It answered with something that is not Chausar.".into()),
                        next_step: None,
                    }
                    .problem
                    .unwrap_or_default(),
                ));
                return Err(unreachable(&s.url, e));
            }
        },
        Err(e) => {
            record(Heard::NoAnswer(why_not(&e)));
            return Err(unreachable(&s.url, e));
        }
    };
    if let Some(ok) = body.get("ok") {
        record(Heard::Answered);
        return Ok(ok.clone());
    }
    let e: Error = body
        .get("error")
        .cloned()
        .and_then(|e| serde_json::from_value(e).ok())
        .unwrap_or_else(|| Error::internal(body.to_string()));
    // A connector that needs sign-in can also return auth_required. Only
    // authentication checks establish that the saved login itself was refused.
    record(
        if e.code == Code::AuthRequired
            && matches!(op, "system.health" | "system.resources" | "people.me" | "workspaces.list")
        {
            Heard::Refused
        } else {
            Heard::Answered
        },
    );
    Err(e)
}

/// The local owner may hold only a member login on the other engine.
/// Always ask that engine again before showing or starting owner work.
pub(super) async fn remote_role(c: &Ctx, id: &str) -> Result<chausar_kernel::Role> {
    let me = remote_call(c, id, "people.me", json!({}), None).await?;
    serde_json::from_value(me["role"].clone())
        .map_err(|_| Error::unavailable("Check your access on the server and update Chausar there."))
}

pub fn register(s: &mut Setup) {
    reconnect::register(s);
    s.machine::<ServerMachine>();
    s.machine::<crate::moving::MoveMachine>();
    s.machine::<crate::workers::WorkerMachine>();
    let o = &mut s.ops;
    o.add(
        Op::new(Effect::Admin, "servers.add", "Add another Chausar")
            .describe("Connect to another engine (a server, another computer) with a pairing code made there.")
            .ui_only(),
        |c: Ctx, i: ServerAdd| async move {
            owner(&c)?;
            let url = i.url.trim().trim_end_matches('/').to_string();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err(Error::invalid("The address must start with http:// or https://."));
            }
            // The pairing code and the token that comes back open the whole engine.
            reconnect::origin(&url)?;
            let pairing = reconnect::pairing_client()?;
            let health: Value = pairing
                .get(format!("{url}/health"))
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(|e| unreachable(&url, e))?
                .json()
                .await
                .map_err(|e| unreachable(&url, e))?;
            if health["ok"] != true || !health["version"].is_string() {
                return Err(Error::unavailable("It answered with something that is not Chausar.")
                    .recovery("Check the server address or tunnel before entering another code."));
            }
            let issued = i.token.is_none();
            let token = match (i.token, i.code) {
                (Some(t), _) => t,
                (None, Some(code)) => {
                    let r: Value = pairing
                        .post(format!("{url}/api/pair"))
                        .json(&json!({ "code": code, "name": "Chausar on another computer", "platform": "engine" }))
                        .send()
                        .await
                        .map_err(|_| reconnect::uncertain())?
                        .json()
                        .await
                        .map_err(|_| reconnect::uncertain())?;
                    match r.pointer("/ok/token").and_then(Value::as_str) {
                        Some(t) => t.to_string(),
                        None => {
                            return Err(r.get("error").cloned().and_then(|e| serde_json::from_value(e).ok()).unwrap_or_else(|| Error::invalid("That code did not work.")));
                        }
                    }
                }
                (None, None) => return Err(Error::invalid("Give a pairing code made on that engine.")),
            };
            let id = new_id("srv");
            let version = health.get("version").and_then(Value::as_str).map(str::to_string);
            let vault = c.k.vault().clone();
            c.write(|tx| {
                vault.put(tx, &format!("server:{id}:token"), &Secret::new(token))?;
                tx.execute(
                    "INSERT INTO servers(id,name,url,version,added_at,last_ok_at,state,updated_at) VALUES(?,?,?,?,?,?,'answering',?)",
                    params![id, i.name.trim(), url, version, tx.now, tx.now, tx.now],
                )?;
                if version.as_deref().is_some_and(differs) {
                    tx.advance::<ServerMachine>(&id, ServerEvent::VersionDiffers, None)?;
                }
                Ok(tx.query_row("SELECT * FROM servers WHERE id=?", [&id], load)?)
            }).map_err(|e| if issued { reconnect::uncertain() } else {e})
        },
    );
    o.add(
        Op::read("servers.list", "List other engines").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            owner(&c)?;
            c.read(|db| {
                let mut q = db.prepare("SELECT * FROM servers ORDER BY added_at")?;
                Ok(q.query_map([], load)?.collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?)
            })
        },
    );
    o.add(
        Op::new(Effect::Admin, "servers.remove", "Forget another engine").ui_only(),
        |c: Ctx, i: ById| async move {
            owner(&c)?;
            let vault = c.k.vault().clone();
            c.write(|tx| {
                let busy: i64 = tx.query_row(
                    "SELECT count(*) FROM workers WHERE server_id=? AND state NOT IN ('back','not_given')",
                    [&i.id],
                    |r| r.get(0),
                )?;
                if busy > 0 {
                    return Err(Error::new(
                        Code::NotAllowedNow,
                        "Work of yours runs there, so it was not removed.",
                    )
                    .recovery("Take that work back first, then remove it."));
                }
                vault.remove_prefix(tx, &format!("server:{}:", i.id))?;
                tx.execute("DELETE FROM workers WHERE server_id=?", [&i.id])?;
                Ok(tx.execute("DELETE FROM servers WHERE id=?", [&i.id])?)
            })?;
            Ok::<Done, Error>(DONE)
        },
    );
    o.add(
        Op::read("servers.health", "Check another engine")
            .describe("Whether another engine answers, its version and health, and its CPU, memory and disk.")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: ById| async move {
            owner(&c)?;
            let role = remote_role(&c, &i.id).await?;
            if role != chausar_kernel::Role::Owner {
                return Ok(json!({"role":role,"health":null,"resources":null}));
            }
            let health = remote_call(&c, &i.id, "system.health", json!({}), None).await?;
            if let Some(v) = health.get("version").and_then(Value::as_str) {
                let v = v.to_string();
                let _ = c
                    .write(|tx| Ok(tx.execute("UPDATE servers SET version=? WHERE id=?", params![v, i.id])?));
                heard(&c.k, &i.id, Heard::Answered);
            }
            let resources = match remote_call(&c, &i.id, "system.resources", json!({}), None).await {
                Ok(v) => Some(v),
                Err(e) if matches!(e.code, Code::Unavailable | Code::AuthRequired) => return Err(e),
                Err(_) => None,
            };
            Ok(json!({ "role":role, "health": health, "resources": resources }))
        },
    );
    o.add(
        Op::read("servers.logs", "Recent log lines of another engine").ui_only().owner_only(),
        |c: Ctx, i: ServerLogs| async move {
            owner(&c)?;
            remote_call(&c, &i.id, "system.logs", json!({ "lines": i.lines }), None).await
        },
    );
    o.add(
        Op::new(Effect::Act, "servers.call", "Use an operation on another engine")
            .describe("Call any operation on another engine, with the authority that engine gave this one.")
            .ui_only()
            .timeout(600),
        |c: Ctx, i: ServerCall| async move {
            owner(&c)?;
            remote_call(&c, &i.id, &i.op, i.input, i.workspace.as_deref()).await
        },
    );
    crate::moving::register(o);
    crate::workers::register(o);
    o.add(
        Op::read("system.logs", "Recent engine log lines")
            .describe("The last lines of this engine's log, with secrets already removed.")
            .ui_only(),
        |c: Ctx, i: LogsInput| async move {
            owner(&c)?;
            let path = c.k.home().root().join("logs").join("engine.log");
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let all: Vec<&str> = text.lines().collect();
            let n = i.lines.unwrap_or(200).min(5000);
            Ok(all[all.len().saturating_sub(n)..].iter().map(|s| s.to_string()).collect::<Vec<_>>())
        },
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_plain_version_counts() {
        let v = super::VERSION;
        assert!(!super::differs(v));
        assert!(!super::differs(&format!("{v}+abc1234")));
        assert!(super::differs("0.0.1+abc1234"));
    }
}
