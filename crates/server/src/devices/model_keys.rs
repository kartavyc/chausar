//! Client keys delegate text-only work as one current reader, in one workspace, with named agents.

use super::{Reach, Sessions, hash, key_requests, random_bytes, task_people};
use crate::script_access::Policy;
use base64::Engine;
use chausar_kernel::people::agents::{AgentInWorkspace, AgentLevel};
use chausar_kernel::rusqlite::{Connection, Row, params};
use chausar_kernel::{
    Code, Ctx, DONE, Effect, Empty, Error, Kernel, NewEvent, Op, Result, Secret, Setup, Tx, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, Serializer};
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(crate) enum Audience {
    Model,
    Mcp,
}

impl Audience {
    fn name(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Mcp => "mcp",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Model => "cmk_",
            Self::Mcp => "cmcp_",
        }
    }
}

pub(crate) fn scoped_token(token: &str) -> bool {
    [Audience::Model, Audience::Mcp].into_iter().any(|audience| token.starts_with(audience.prefix()))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Issue {
    name: String,
    device_id: String,
    workspace_id: String,
    bot_ids: BTreeSet<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Revoke {
    id: String,
    /// Desktop Settings revokes only within its open workspace.
    workspace_id: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct Issued {
    id: String,
    #[schemars(with = "String")]
    #[serde(serialize_with = "expose_once")]
    key: Secret,
}

fn expose_once<S: Serializer>(key: &Secret, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(key.expose())
}

#[derive(Serialize, JsonSchema)]
struct Listed {
    id: String,
    name: String,
    device_id: String,
    device_name: String,
    workspace_id: String,
    bot_ids: BTreeSet<String>,
    created_at: i64,
    revoked_at: Option<i64>,
    reader_grant_active: bool,
    callback_enabled: bool,
}

#[derive(Clone, Default)]
pub(crate) struct ClientEndpoints {
    pub(crate) mcp: Option<String>,
    pub(crate) model: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct ClientKeyGroup {
    endpoint: Option<String>,
    keys: Vec<Listed>,
}

#[derive(Serialize, JsonSchema)]
struct ClientKeyReader {
    id: String,
    name: String,
    /// None means the device has chat access without a per-agent restriction.
    chat_agents: Option<Vec<String>>,
}

#[derive(Serialize, JsonSchema)]
struct ClientKeySettings {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scripts_off: Vec<String>,
    requests_per_hour: u32,
    /// Requests one key can make in a rolling minute, including reads.
    requests_per_minute: u32,
    /// Keys the owner can have at once, of both kinds and in every workspace.
    key_limit: u32,
    /// Keys not yet revoked, of both kinds and in every workspace.
    keys_in_use: u32,
    mcp: ClientKeyGroup,
    model: ClientKeyGroup,
    readers: Vec<ClientKeyReader>,
}

#[derive(Clone)]
pub(crate) struct Credential {
    pub(crate) id: String,
    pub(crate) device_id: String,
    pub(crate) workspace_id: String,
    pub(crate) bot_ids: BTreeSet<String>,
    reader_grant: String,
    audience: Audience,
}

fn credential(row: &Row<'_>, audience: Audience) -> Result<Credential> {
    Ok(Credential {
        id: row.get("id")?,
        device_id: row.get("device_id")?,
        workspace_id: row.get("workspace_id")?,
        bot_ids: serde_json::from_str(&row.get::<_, String>("bot_ids")?)?,
        reader_grant: row.get("reader_grant")?,
        audience,
    })
}

fn grant(db: &Connection, device: &str, ws: &str) -> Result<Option<String>> {
    let reader = task_people::active_member_grant(db, device, ws)?;
    // A restored home gets a new lineage, so previously revoked keys cannot come back.
    let lineage = chausar_kernel::mark::lineage(db)?;
    Ok(reader.zip(lineage).map(|(reader, lineage)| hash(&format!("{lineage}\0{reader}"))))
}

impl Credential {
    /// Verify a bearer and count its request. Both client APIs enter here.
    pub(crate) fn admit(k: &Kernel, token: &str, audience: Audience) -> Result<Option<Self>> {
        if !token.strip_prefix(audience.prefix()).is_some_and(|s| {
            s.len() == 43 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        }) {
            return Ok(None);
        }
        let credential = k.db().read(|db| {
            let mut q = db.prepare_cached(
                "SELECT id,device_id,workspace_id,bot_ids,reader_grant
                 FROM model_client_keys WHERE token_hash=? AND revoked_at IS NULL AND audience=?",
            )?;
            let mut rows = q.query(params![hash(token), audience.name()])?;
            let Some(row) = rows.next()? else { return Ok(None) };
            let credential = credential(row, audience)?;
            Ok(credential.reader_current(db)?.then_some(credential))
        })?;
        if let Some(credential) = &credential {
            key_requests::admit(k, &credential.id)?;
        }
        Ok(credential)
    }

    fn reader_current(&self, db: &Connection) -> Result<bool> {
        Ok(grant(db, &self.device_id, &self.workspace_id)?.as_deref() == Some(self.reader_grant.as_str()))
    }

    pub(crate) fn current(&self, db: &Connection) -> Result<bool> {
        let live: bool = db
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM model_client_keys WHERE id=? AND revoked_at IS NULL AND audience=?)",
            )?
            .query_row(params![self.id, self.audience.name()], |r| r.get(0))?;
        Ok(live && self.reader_current(db)?)
    }

    pub(crate) fn permits_bot(&self, k: &Kernel, db: &Connection, bot: &str) -> Result<bool> {
        Ok(self.bot_ids.contains(bot)
            && Policy::read(db)?.enabled(bot)
            && k.scope_in(db, &self.device_id, &self.workspace_id)?
                .is_none_or(|s| s.level(bot) >= AgentLevel::Chat))
    }
}

fn host(c: &Ctx, audience: Audience) -> Result<()> {
    if !c.is_host_owner() {
        return Err(Error::new(
            Code::Denied,
            match audience {
                Audience::Model => "Only the owner on this computer can manage model client keys.",
                Audience::Mcp => "Only the owner on this computer can manage MCP client keys.",
            },
        ));
    }
    Ok(())
}

pub(crate) fn changed(tx: &Tx, kind: &str, id: &str) -> Result<()> {
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "model_client_keys".into(),
        kind: kind.into(),
        entity_id: id.into(),
        data: serde_json::json!({}),
    })?;
    Ok(())
}

fn issue(c: &Ctx, i: Issue, audience: Audience) -> Result<Issued> {
    let name = i.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Error::invalid("Choose a name of up to 80 characters."));
    }
    if i.bot_ids.is_empty() {
        return Err(Error::invalid(match audience {
            Audience::Model => "Choose at least one bot for this model client key.",
            Audience::Mcp => "Choose at least one agent for this MCP client key.",
        }));
    }
    let id = new_id("mkey");
    let key = Secret::new(format!(
        "{}{}",
        audience.prefix(),
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes::<32>()),
    ));
    c.write(|tx| {
        chausar_kernel::base::workspace(tx, &i.workspace_id)?;
        key_requests::check_place(tx)?;
        let reader_grant = grant(tx, &i.device_id, &i.workspace_id)?
            .ok_or_else(|| Error::invalid("Choose a connected member device with access to this workspace."))?;
        let validate = c.k.ext::<AgentInWorkspace>();
        let scope = c.k.scope_in(tx, &i.device_id, &i.workspace_id)?;
        let scripts = Policy::read(tx)?;
        for bot in &i.bot_ids {
            let exists = validate.as_ref().map(|f| (f.0)(tx, &i.workspace_id, bot)).transpose()?.unwrap_or(false);
            if !exists || scope.as_ref().is_some_and(|s| s.level(bot) < AgentLevel::Chat) {
                return Err(Error::invalid("Choose bots this member can chat with in this workspace."));
            }
            scripts.require(bot)?;
        }
        tx.execute(
            "INSERT INTO model_client_keys(id,name,device_id,workspace_id,bot_ids,reader_grant,token_hash,created_at,audience)
             VALUES(?,?,?,?,?,?,?,?,?)",
            params![id, name, i.device_id, i.workspace_id, serde_json::to_string(&i.bot_ids)?,
                reader_grant, hash(key.expose()), tx.now, audience.name()],
        )?;
        changed(tx, "issued", &id)?;
        Ok(())
    })?;
    Ok(Issued { id, key })
}

fn list(db: &Connection, audience: Audience, workspace: Option<&str>) -> Result<Vec<Listed>> {
    let mut q = db.prepare(
        "SELECT k.id,k.name,k.device_id,d.name AS device_name,k.workspace_id,k.bot_ids,k.reader_grant,
                k.created_at,k.revoked_at,
                EXISTS(SELECT 1 FROM mcp_callbacks cb WHERE cb.key_id=k.id AND cb.workspace_id=k.workspace_id
                    AND k.audience='mcp' AND k.revoked_at IS NULL) AS callback_enabled
         FROM model_client_keys k JOIN devices d ON d.id=k.device_id
         WHERE k.audience=?1 AND (?2 IS NULL OR k.workspace_id=?2) ORDER BY k.created_at DESC, k.id",
    )?;
    let mut rows = q.query(params![audience.name(), workspace])?;
    let mut list = Vec::new();
    while let Some(row) = rows.next()? {
        let entry = credential(row, audience)?;
        let reader_grant_active = entry.reader_current(db)?;
        list.push(Listed {
            id: entry.id,
            name: row.get("name")?,
            device_id: entry.device_id,
            device_name: row.get("device_name")?,
            workspace_id: entry.workspace_id,
            bot_ids: entry.bot_ids,
            created_at: row.get("created_at")?,
            revoked_at: row.get("revoked_at")?,
            reader_grant_active,
            callback_enabled: reader_grant_active && row.get("callback_enabled")?,
        });
    }
    Ok(list)
}

fn settings(c: &Ctx, reach: &Reach) -> Result<ClientKeySettings> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can manage client keys."));
    }
    let ws = c.workspace()?;
    let endpoints = reach.client_endpoints.read().unwrap_or_else(|p| p.into_inner()).clone();
    c.read(|db| {
        chausar_kernel::base::workspace(db, ws)?;
        let mut q = db.prepare(
            "SELECT id,name FROM devices WHERE role='member' AND revoked_at IS NULL ORDER BY name,id",
        )?;
        let mut rows = q.query([])?;
        let mut readers = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get("id")?;
            if grant(db, &id, ws)?.is_none() {
                continue;
            }
            let chat_agents = c.k.scope_in(db, &id, ws)?.map(|scope| {
                scope
                    .0
                    .into_iter()
                    .filter_map(|(id, level)| (level >= AgentLevel::Chat).then_some(id))
                    .collect()
            });
            readers.push(ClientKeyReader { id, name: row.get("name")?, chat_agents });
        }
        let scripts = Policy::read(db)?;
        let mut scripts_off = Vec::new();
        if scripts.configured() {
            let mut agents = db.prepare_cached("SELECT id FROM agents WHERE workspace_id=? ORDER BY id")?;
            for id in agents.query_map([ws], |row| row.get::<_, String>(0))? {
                let id = id?;
                if !scripts.enabled(&id) {
                    scripts_off.push(id);
                }
            }
        }
        Ok(ClientKeySettings {
            scripts_off,
            requests_per_hour: crate::client_requests::limit(db)?,
            requests_per_minute: key_requests::PER_MINUTE,
            key_limit: key_requests::MAX_KEYS,
            keys_in_use: key_requests::in_use(db)?,
            mcp: ClientKeyGroup { endpoint: endpoints.mcp, keys: list(db, Audience::Mcp, Some(ws))? },
            model: ClientKeyGroup { endpoint: endpoints.model, keys: list(db, Audience::Model, Some(ws))? },
            readers,
        })
    })
}

pub(crate) fn mcp_credential(db: &Connection, id: &str, ws: &str) -> Result<Option<Credential>> {
    let mut q = db.prepare_cached(
        "SELECT id, device_id, workspace_id, bot_ids, reader_grant FROM model_client_keys
         WHERE id=? AND workspace_id=? AND audience='mcp' AND revoked_at IS NULL",
    )?;
    let mut rows = q.query(params![id, ws])?;
    let Some(row) = rows.next()? else { return Ok(None) };
    let key = credential(row, Audience::Mcp)?;
    Ok(key.reader_current(db)?.then_some(key))
}

pub(crate) fn mcp_run_current(tx: &Tx, id: &str, ws: &str, agent: &str) -> Result<bool> {
    let Some(key) = mcp_credential(tx, id, ws)? else { return Ok(false) };
    Ok(key.bot_ids.contains(agent)
        && Policy::read(tx)?.enabled(agent)
        && tx
            .agent_scope(&key.device_id, &key.workspace_id)?
            .is_none_or(|s| s.level(agent) >= AgentLevel::Chat))
}

pub(super) fn revoke(c: &Ctx, tx: &Tx, id: &str, audience: &str, workspace: Option<&str>) -> Result<bool> {
    let count = tx.execute(
        "UPDATE model_client_keys SET revoked_at=?1 WHERE id=?2 AND revoked_at IS NULL AND audience=?3
                         AND (?4 IS NULL OR workspace_id=?4)",
        params![tx.now, id, audience, workspace],
    )?;
    if count > 0 {
        if audience == "mcp" {
            crate::mcp_client::callback::revoke(tx, id)?;
            if let Some(work) = c.k.ext::<crate::McpTaskWork>() {
                (work.revoke)(tx, id)?;
            }
        }
        changed(tx, "revoked", id)?;
    }
    Ok(count > 0)
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>, reach: Arc<Reach>) {
    s.provide(Arc::new(key_requests::KeyRequests::default()));
    s.ops.add(
        Op::read("devices.client_key_settings", "Review client keys in this workspace")
            .ui_only()
            .owner_only(),
        move |c: Ctx, _: Empty| {
            let reach = reach.clone();
            async move { settings(&c, &reach) }
        },
    );
    for audience in [Audience::Model, Audience::Mcp] {
        let (issue_op, list_op, revoke_op) = match audience {
            Audience::Model => (
                Op::new(Effect::Admin, "devices.model_key_issue", "Issue a model client key"),
                Op::read("devices.model_keys", "List model client keys"),
                Op::new(Effect::Admin, "devices.model_key_revoke", "Revoke a model client key"),
            ),
            Audience::Mcp => (
                Op::new(Effect::Admin, "devices.mcp_key_issue", "Issue an MCP client key"),
                Op::read("devices.mcp_keys", "List MCP client keys"),
                Op::new(Effect::Admin, "devices.mcp_key_revoke", "Revoke an MCP client key"),
            ),
        };
        s.ops.add(issue_op.ui_only(), move |c: Ctx, i: Issue| async move {
            host(&c, audience)?;
            issue(&c, i, audience)
        });
        s.ops.add(list_op.ui_only().owner_only(), move |c: Ctx, _: Empty| async move {
            host(&c, audience)?;
            c.read(|db| list(db, audience, None))
        });
        let sessions = sessions.clone();
        s.ops.add(revoke_op.ui_only(), move |c: Ctx, i: Revoke| {
            let sessions = sessions.clone();
            async move {
                host(&c, audience)?;
                if let Some(workspace) = &i.workspace_id
                    && c.workspace()? != workspace
                {
                    return Err(Error::new(Code::NotFound, "That is not in this workspace."));
                }
                let revoked =
                    c.write(|tx| revoke(&c, tx, &i.id, audience.name(), i.workspace_id.as_deref()))?;
                if revoked {
                    sessions.drop_device(&i.id);
                }
                Ok(DONE)
            }
        });
    }
}
