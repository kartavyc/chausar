//! A connection: one signed-in account of one connector, with its lifecycle.

use crate::connector::Identity;
use crate::manifest::SignInKind;
use chausar_kernel::db::{enum_col, enum_str, json_col};
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{Ctx, Error, Ms, NewEvent, Result, Tx, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

chausar_kernel::machine! {
    /// One signed-in account of a connector.
    ConnectionMachine: "connection" on "connections";
    states ConnectionState {
        New = "new" ("Not signed in yet."),
        SigningIn = "signing_in" ("Waiting for you to finish signing in."),
        Ready = "ready" ("Connected and working."),
        NeedsAttention = "needs_attention" ("Connected, but the last check failed. Repair it or try again."),
        Expired = "expired" ("The sign-in has expired. Sign in again to keep using it."),
        Removed = "removed" final ("Disconnected. Its credentials were deleted."),
    }
    events ConnectionEvent {
        Start = "start", Finish = "finish", Fail = "fail", Problem = "problem", Recover = "recover",
        Expire = "expire", Repair = "repair", Remove = "remove",
    }
    New: Start => SigningIn, Remove => Removed;
    SigningIn: Finish => Ready, Fail => NeedsAttention, Remove => Removed;
    Ready: Problem => NeedsAttention, Expire => Expired, Repair => SigningIn, Remove => Removed;
    NeedsAttention: Recover => Ready, Expire => Expired, Repair => SigningIn, Remove => Removed;
    Expired: Repair => SigningIn, Remove => Removed;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Connection {
    pub id: String,
    pub workspace_id: String,
    pub connector: String,
    pub label: String,
    /// How it was signed in.
    pub method: SignInKind,
    pub state: ConnectionState,
    pub account: Option<Identity>,
    /// What the provider actually granted.
    pub scopes: Vec<String>,
    /// Settings that are not secret: base URL, server names, group rules.
    pub config: Value,
    /// When the current access expires, if it does.
    pub expires_at: Option<Ms>,
    pub last_used_at: Option<Ms>,
    /// Last time a call or check succeeded.
    pub last_ok_at: Option<Ms>,
    pub last_check_at: Option<Ms>,
    /// What went wrong last, in plain words.
    pub problem: Option<String>,
    /// The record this account belongs to, usually a client. Never picked by guessing.
    pub belongs_to: Option<crate::belongs::Belongs>,
    /// The record it belonged to is gone: it sends nothing until a person says whose it is.
    pub orphaned: bool,
    pub created_at: Ms,
    pub updated_at: Ms,
    /// Opaque reference for removal from this owner's list or account review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal_review: Option<String>,
}

pub(crate) fn load(r: &rusqlite::Row) -> rusqlite::Result<Connection> {
    Ok(Connection {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        connector: r.get("connector")?,
        label: r.get("label")?,
        method: enum_col(r, "method")?,
        state: enum_col(r, "state")?,
        account: r.get::<_, Option<String>>("account")?.and_then(|s| serde_json::from_str(&s).ok()),
        scopes: json_col(r, "scopes")?,
        config: json_col(r, "config")?,
        expires_at: r.get("expires_at")?,
        last_used_at: r.get("last_used_at")?,
        last_ok_at: r.get("last_ok_at")?,
        last_check_at: r.get("last_check_at")?,
        problem: r.get("problem")?,
        belongs_to: match (
            r.get::<_, Option<String>>("belongs_id")?,
            r.get::<_, Option<String>>("belongs_type")?,
        ) {
            (Some(id), Some(type_)) => Some(crate::belongs::Belongs {
                type_,
                id,
                title: r.get::<_, Option<String>>("belongs_title")?.unwrap_or_default(),
            }),
            _ => None,
        },
        orphaned: r.get::<_, i64>("orphaned")? != 0,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        removal_review: None,
    })
}

pub fn get(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Connection> {
    c.query_row("SELECT * FROM connections WHERE id=? AND workspace_id=?", params![id, ws], load)
        .optional()?
        .ok_or_else(|| Error::not_found("connection", id))
}
pub fn get_any(c: &rusqlite::Connection, id: &str) -> Result<Connection> {
    c.query_row("SELECT * FROM connections WHERE id=?", [id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("connection", id))
}
pub fn list(c: &rusqlite::Connection, ws: &str, connector: Option<&str>) -> Result<Vec<Connection>> {
    let mut q = c.prepare_cached(
        "SELECT * FROM connections WHERE workspace_id=?1 AND state<>'removed' AND (?2 IS NULL OR connector=?2) ORDER BY created_at DESC",
    )?;
    Ok(q.query_map(params![ws, connector], load)?.collect::<rusqlite::Result<_>>()?)
}
/// The connection to use for a connector: the most recently working one.
pub fn usable(c: &rusqlite::Connection, ws: &str, connector: &str) -> Result<Option<Connection>> {
    Ok(c.query_row(
        "SELECT * FROM connections WHERE workspace_id=? AND connector=? AND state IN ('ready','needs_attention') AND account IS NOT NULL AND belongs_id IS NULL AND orphaned=0 ORDER BY state='ready' DESC, coalesce(last_ok_at,0) DESC LIMIT 1",
        params![ws, connector],
        load,
    )
    .optional()?)
}

pub fn secret_name(id: &str, field: &str) -> String {
    format!("connection:{id}:{field}")
}

pub fn create(
    tx: &Tx,
    ws: &str,
    connector: &str,
    label: &str,
    method: SignInKind,
    config: &Value,
) -> Result<Connection> {
    let id = new_id("con");
    tx.execute(
        "INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,created_at,updated_at) VALUES(?,?,?,?,?,'new','[]',?,?,?)",
        params![id, ws, connector, label, enum_str(&method)?, config.to_string(), tx.now, tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "connections", "created", &id, json!({ "connector": connector })))?;
    get(tx, ws, &id)
}

/// A repair must keep the same account. Use provider IDs, never the display name,
/// an editable alias, or a fingerprint derived from a key which can be rotated.
fn changed_account(c: &Connection, who: &Identity) -> bool {
    let Some(old) = &c.account else { return false };
    if !matches!(
        c.connector.as_str(),
        "gmail"
            | "gcal"
            | "sheets"
            | "outlook"
            | "outlook_calendar"
            | crate::adapters::teams::ID
            | "mail"
            | "github"
            | "notion"
            | "slack"
            | "discord"
            | "whatsapp"
            | "telegram"
            | "lark"
            | "facebook_page"
            | "instagram"
    ) {
        return false;
    }
    let id = old.id.trim();
    if id.is_empty() || matches!(id, "null" | ":") {
        return false;
    }
    if id.contains('@') && old.email.as_deref().is_some_and(|address| address.eq_ignore_ascii_case(id)) {
        return !who.email.as_deref().is_some_and(|address| address.eq_ignore_ascii_case(id));
    }
    id != who.id
}

pub fn checked(ctx: &Ctx, c: &Connection, who: &Identity) -> Result<Connection> {
    let mismatch = Error::new(
        chausar_kernel::Code::AuthRequired,
        "This is a different account. Sign in to the original account or add a separate connection.",
    );
    let problem = mismatch.message.as_str();
    let checked = ctx.write(|tx| {
        let now = get(tx, &c.workspace_id, &c.id)?;
        if now.state != c.state
            || now.updated_at != c.updated_at
            || !matches!(
                now.state,
                ConnectionState::SigningIn | ConnectionState::Ready | ConnectionState::NeedsAttention
            )
        {
            return Err(Error::new(
                chausar_kernel::Code::Conflict,
                "This connection changed during the check. Review it again.",
            ));
        }
        if !changed_account(&now, who) {
            return ready(tx, &now, who, None).map(Some);
        }
        // The sign-in has already written credentials. Commit the block even though
        // the check is going to report an error. Keep the original account for repair.
        tx.execute(
            "UPDATE connections SET problem=?, last_check_at=? WHERE id=?",
            params![problem, tx.now, c.id],
        )?;
        if now.state == ConnectionState::SigningIn {
            tx.advance::<ConnectionMachine>(&c.id, ConnectionEvent::Fail, Some(problem))?;
        }
        tx.advance::<ConnectionMachine>(&c.id, ConnectionEvent::Expire, Some(problem))?;
        for field in ["access_token", "refresh_token", "token", "password"] {
            ctx.k.vault().remove_prefix(tx, &secret_name(&c.id, field))?;
        }
        if now.connector == crate::adapters::lark::ID {
            ctx.k.vault().remove_prefix(tx, &format!("connection:{}:", c.id))?;
        }
        Ok(None)
    })?;
    checked.ok_or(mismatch)
}

/// Signed in and checked: record who, and wake anything waiting for this connector.
pub fn ready(tx: &Tx, c: &Connection, who: &Identity, scopes: Option<&[String]>) -> Result<Connection> {
    tx.execute(
        "UPDATE connections SET account=?, problem=NULL, last_ok_at=?, last_check_at=? WHERE id=?",
        params![serde_json::to_string(who)?, tx.now, tx.now, c.id],
    )?;
    if let Some(s) = scopes {
        tx.execute("UPDATE connections SET scopes=? WHERE id=?", params![serde_json::to_string(s)?, c.id])?;
    }
    let now = get(tx, &c.workspace_id, &c.id)?;
    match now.state {
        ConnectionState::SigningIn => {
            tx.advance::<ConnectionMachine>(&c.id, ConnectionEvent::Finish, None)?;
        }
        ConnectionState::NeedsAttention => {
            tx.advance::<ConnectionMachine>(&c.id, ConnectionEvent::Recover, None)?;
        }
        _ => {}
    }
    tx.wake_jobs(&format!("connection:{}", c.connector))?;
    let now = get(tx, &c.workspace_id, &c.id)?;
    crate::poll::enqueue(tx, &now)?;
    Ok(now)
}

/// Record a failure. `auth` failures move a ready connection to expired; others to attention.
/// Usable for work: ready, or a passing problem on an account that has worked before. A first
/// sign-in that failed never counts, so it is never picked or offered as a choice.
/// Nobody's in particular: the only kind an account may be chosen from by guessing.
pub fn free(c: &Connection) -> bool {
    c.belongs_to.is_none() && !c.orphaned
}

pub fn works(c: &Connection) -> bool {
    matches!(c.state, ConnectionState::Ready | ConnectionState::NeedsAttention) && c.account.is_some()
}

/// Workspace transfers carry the account, but the vault stays on its engine.
/// Check only names, in the same transaction as expiry, so a local repair wins.
pub(crate) fn missing_sign_in(tx: &rusqlite::Connection, hub: &crate::Hub, c: &Connection) -> Result<bool> {
    if !works(c) || c.method == SignInKind::None {
        return Ok(false);
    }
    // An unavailable adapter is not evidence that the owner lost their sign-in.
    let Ok((_, manifest)) = hub.connector(&c.connector) else { return Ok(false) };
    let Some(method) = manifest.sign_in.iter().find(|s| s.kind == c.method) else { return Ok(false) };
    let mut names = tx.prepare_cached("SELECT 1 FROM secrets WHERE name=?")?;
    let mut saved = |field: &str| names.exists([secret_name(&c.id, field)]);
    if matches!(c.method, SignInKind::Oauth | SignInKind::DeviceCode) {
        // The app's client secret or a pending device code alone is not an account grant.
        return Ok(!saved("access_token")? && !saved("refresh_token")?);
    }
    for field in method.fields.iter().filter(|f| f.secret && f.required) {
        if !saved(&field.name)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn expire_if_missing(tx: &Tx, hub: &crate::Hub, c: &Connection) -> Result<bool> {
    if !missing_sign_in(tx, hub, c)? {
        return Ok(false);
    }
    let problem = if c.connector == crate::adapters::whatsapp_device::ID {
        crate::adapters::whatsapp_device::expired().message
    } else {
        "Open Connections and sign in again.".into()
    };
    record_problem(tx, c, &problem, true)?;
    Ok(true)
}

pub fn mark_problem(ctx: &Ctx, id: &str, why: &str, auth: bool) {
    let r = ctx.write(|tx| {
        let c = get_any(tx, id)?;
        record_problem(tx, &c, why, auth)
    });
    if let Err(e) = r {
        tracing::warn!(connection = id, error = ?e, "could not record a connection problem");
    }
}

pub(crate) fn record_problem(tx: &Tx, c: &Connection, why: &str, auth: bool) -> Result<()> {
    let id = &c.id;
    tx.execute("UPDATE connections SET problem=?, last_check_at=? WHERE id=?", params![why, tx.now, id])?;
    let ev = match (c.state, auth) {
        (ConnectionState::Ready | ConnectionState::NeedsAttention, true) => Some(ConnectionEvent::Expire),
        (ConnectionState::Ready, false) => Some(ConnectionEvent::Problem),
        (ConnectionState::SigningIn, _) => Some(ConnectionEvent::Fail),
        _ => None,
    };
    if let Some(ev) = ev {
        tx.advance::<ConnectionMachine>(id, ev, Some(why))?;
        // A failed repair cannot use the previous identity with newly submitted credentials.
        if c.state == ConnectionState::SigningIn && c.account.is_some() {
            tx.advance::<ConnectionMachine>(id, ConnectionEvent::Expire, Some(why))?;
        }
    }
    Ok(())
}

pub fn touch_ok(ctx: &Ctx, id: &str) {
    let _ = ctx.write(|tx| {
        tx.execute(
            "UPDATE connections SET last_used_at=?, last_ok_at=? WHERE id=?",
            params![tx.now, tx.now, id],
        )?;
        Ok(())
    });
}

pub fn set_cursor(tx: &Tx, id: &str, cursor: &Value) -> Result<()> {
    tx.execute("UPDATE connections SET cursor=? WHERE id=?", params![cursor.to_string(), id])?;
    Ok(())
}
pub fn cursor(c: &rusqlite::Connection, id: &str) -> Result<Option<Value>> {
    let s: Option<String> =
        c.query_row("SELECT cursor FROM connections WHERE id=?", [id], |r| r.get(0)).optional()?.flatten();
    Ok(s.and_then(|s| serde_json::from_str(&s).ok()))
}
