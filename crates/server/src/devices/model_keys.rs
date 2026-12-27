//! A model API key delegates chat as one current reader, in one workspace, with named bots.

use super::{Sessions, hash, random_bytes, task_people};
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

pub(crate) const PREFIX: &str = "cmk_";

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
    workspace_id: String,
    bot_ids: BTreeSet<String>,
    created_at: i64,
    revoked_at: Option<i64>,
    reader_grant_active: bool,
}

#[derive(Clone)]
pub(crate) struct Credential {
    pub(crate) id: String,
    pub(crate) device_id: String,
    pub(crate) workspace_id: String,
    pub(crate) bot_ids: BTreeSet<String>,
    reader_grant: String,
}

fn credential(row: &Row<'_>) -> Result<Credential> {
    Ok(Credential {
        id: row.get("id")?,
        device_id: row.get("device_id")?,
        workspace_id: row.get("workspace_id")?,
        bot_ids: serde_json::from_str(&row.get::<_, String>("bot_ids")?)?,
        reader_grant: row.get("reader_grant")?,
    })
}

fn grant(db: &Connection, device: &str, ws: &str) -> Result<Option<String>> {
    let reader = task_people::model_grant(db, device, ws)?;
    // A restored home gets a new lineage, so previously revoked keys cannot come back.
    let lineage = chausar_kernel::mark::lineage(db)?;
    Ok(reader.zip(lineage).map(|(reader, lineage)| hash(&format!("{lineage}\0{reader}"))))
}

impl Credential {
    pub(crate) fn admit(k: &Kernel, token: &str) -> Result<Option<Self>> {
        if !token.strip_prefix(PREFIX).is_some_and(|s| {
            s.len() == 43 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        }) {
            return Ok(None);
        }
        k.db().read(|db| {
            let mut q = db.prepare_cached(
                "SELECT id,device_id,workspace_id,bot_ids,reader_grant
                 FROM model_client_keys WHERE token_hash=? AND revoked_at IS NULL",
            )?;
            let mut rows = q.query([hash(token)])?;
            let Some(row) = rows.next()? else { return Ok(None) };
            let credential = credential(row)?;
            Ok(credential.reader_current(db)?.then_some(credential))
        })
    }

    fn reader_current(&self, db: &Connection) -> Result<bool> {
        Ok(grant(db, &self.device_id, &self.workspace_id)?.as_deref() == Some(self.reader_grant.as_str()))
    }

    pub(crate) fn current(&self, db: &Connection) -> Result<bool> {
        let live: bool = db
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM model_client_keys WHERE id=? AND revoked_at IS NULL)",
            )?
            .query_row([&self.id], |r| r.get(0))?;
        Ok(live && self.reader_current(db)?)
    }

    pub(crate) fn permits_bot(&self, k: &Kernel, db: &Connection, bot: &str) -> Result<bool> {
        Ok(self.bot_ids.contains(bot)
            && k.scope_in(db, &self.device_id, &self.workspace_id)?
                .is_none_or(|s| s.level(bot) >= AgentLevel::Chat))
    }
}

fn host(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() {
        return Err(Error::new(
            Code::Denied,
            "Only the owner on this computer can manage model client keys.",
        ));
    }
    Ok(())
}

fn changed(tx: &Tx, kind: &str, id: &str) -> Result<()> {
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "model_client_keys".into(),
        kind: kind.into(),
        entity_id: id.into(),
        data: serde_json::json!({}),
    })?;
    Ok(())
}

fn issue(c: &Ctx, i: Issue) -> Result<Issued> {
    let name = i.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Error::invalid("Choose a name of up to 80 characters."));
    }
    if i.bot_ids.is_empty() {
        return Err(Error::invalid("Choose at least one bot for this model client key."));
    }
    let id = new_id("mkey");
    let key = Secret::new(format!(
        "{PREFIX}{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes::<32>()),
    ));
    c.write(|tx| {
        chausar_kernel::base::workspace(tx, &i.workspace_id)?;
        let reader_grant = grant(tx, &i.device_id, &i.workspace_id)?
            .ok_or_else(|| Error::invalid("Choose a connected member device with access to this workspace."))?;
        let validate = c.k.ext::<AgentInWorkspace>();
        let scope = c.k.scope_in(tx, &i.device_id, &i.workspace_id)?;
        for bot in &i.bot_ids {
            let exists = validate.as_ref().map(|f| (f.0)(tx, &i.workspace_id, bot)).transpose()?.unwrap_or(false);
            if !exists || scope.as_ref().is_some_and(|s| s.level(bot) < AgentLevel::Chat) {
                return Err(Error::invalid("Choose bots this member can chat with in this workspace."));
            }
        }
        tx.execute(
            "INSERT INTO model_client_keys(id,name,device_id,workspace_id,bot_ids,reader_grant,token_hash,created_at)
             VALUES(?,?,?,?,?,?,?,?)",
            params![id, name, i.device_id, i.workspace_id, serde_json::to_string(&i.bot_ids)?,
                reader_grant, hash(key.expose()), tx.now],
        )?;
        changed(tx, "issued", &id)?;
        Ok(())
    })?;
    Ok(Issued { id, key })
}

fn list(db: &Connection) -> Result<Vec<Listed>> {
    let mut q = db.prepare(
        "SELECT id,name,device_id,workspace_id,bot_ids,reader_grant,created_at,revoked_at
                            FROM model_client_keys ORDER BY created_at DESC, id",
    )?;
    let mut rows = q.query([])?;
    let mut list = Vec::new();
    while let Some(row) = rows.next()? {
        let entry = credential(row)?;
        let reader_grant_active = entry.reader_current(db)?;
        list.push(Listed {
            id: entry.id,
            name: row.get("name")?,
            device_id: entry.device_id,
            workspace_id: entry.workspace_id,
            bot_ids: entry.bot_ids,
            created_at: row.get("created_at")?,
            revoked_at: row.get("revoked_at")?,
            reader_grant_active,
        });
    }
    Ok(list)
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.ops.add(
        Op::new(Effect::Admin, "devices.model_key_issue", "Issue a model client key").ui_only(),
        |c: Ctx, i: Issue| async move {
            host(&c)?;
            issue(&c, i)
        },
    );
    s.ops.add(
        Op::read("devices.model_keys", "List model client keys").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            host(&c)?;
            c.read(list)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.model_key_revoke", "Revoke a model client key").ui_only(),
        move |c: Ctx, i: Revoke| {
            let sessions = sessions.clone();
            async move {
                host(&c)?;
                let revoked = c.write(|tx| {
                    let count = tx.execute(
                        "UPDATE model_client_keys SET revoked_at=? WHERE id=? AND revoked_at IS NULL",
                        params![tx.now, i.id],
                    )?;
                    if count > 0 {
                        changed(tx, "revoked", &i.id)?;
                    }
                    Ok(count > 0)
                })?;
                if revoked {
                    sessions.drop_device(&i.id);
                }
                Ok(DONE)
            }
        },
    );
}
