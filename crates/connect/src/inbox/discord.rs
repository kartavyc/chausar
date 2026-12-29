//! Two-party consent for Discord. Pending requests keep only the provider's scope IDs.
//! The settings namespace is local to this engine and unavailable through settings.get/set.
mod review;

use super::*;
use crate::adapters::chat::discord::{self, Departure, MODE, Scope};
use crate::connection::{self, Connection as Account, ConnectionState};
use crate::connector::Inbound;
use chausar_kernel::rusqlite::Connection as Db;
use chausar_kernel::{Code, Ctx, DAY, DONE, Done, Effect, MINUTE, NewEvent, Op, Tx, base, new_id};
use serde_json::json;

const PREFIX: &str = "account:discord_access:";
const MAX_SCOPES: i64 = 100;

#[derive(Debug, Deserialize, Serialize)]
struct Grant {
    id: String,
    binding: String,
    scope: Scope,
    requested_at: Ms,
    approved_at: Option<Ms>,
    agent_id: Option<String>,
}

fn prefix(c: &Account) -> String {
    format!("{PREFIX}{}:{}:", c.workspace_id, c.id)
}

fn key(c: &Account, s: &Scope) -> String {
    format!("{}{}:{}:{}", prefix(c), s.guild_id.as_deref().unwrap_or("dm"), s.channel_id, s.sender_id)
}

fn load(db: &Db, key: &str) -> Result<Option<Grant>> {
    base::setting(db, key)?.map(serde_json::from_value).transpose().map_err(Into::into)
}

fn save(tx: &Tx, key: &str, grant: &Grant) -> Result<()> {
    tx.execute(
        "INSERT INTO settings(key,value,updated_at) VALUES (?,?,?)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",
        params![key, serde_json::to_string(grant)?, tx.now],
    )?;
    Ok(())
}

fn ping(tx: &Tx, c: &Account) -> Result<()> {
    tx.emit(NewEvent::new(&c.workspace_id, "discord_access", "changed", &c.id, json!({})))?;
    Ok(())
}

fn account_revision(ctx: &Ctx, db: &Db, c: &Account) -> Result<Option<String>> {
    if c.connector != "discord"
        || c.state != ConnectionState::Ready
        || c.orphaned
        || !c.account.as_ref().is_some_and(|a| discord::valid_id(&a.id))
    {
        return Ok(None);
    }
    Ok(discord::revision(ctx, db, &c.id)?.map(|cred| {
        crate::content_hash(&json!([c.workspace_id, c.id, c.account, c.belongs_to, c.config, cred]))
    }))
}

fn active(db: &Db, ws: &str, id: &str) -> bool {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents WHERE id=? AND workspace_id=? AND state='active' AND hidden=0)",
        params![id, ws],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

fn sender_blocked(db: &Db, ws: &str, sender: &str) -> Result<bool> {
    Ok(db.prepare_cached(
        "SELECT 1 FROM inbox_identities i JOIN inbox_people p ON p.id=i.person_id AND p.workspace_id=i.workspace_id
         WHERE i.workspace_id=? AND i.channel='discord' AND i.address=?
           AND (p.opted_out_at IS NOT NULL OR (p.forgotten_at IS NOT NULL AND p.lifted_at IS NULL))",
    )?.exists(params![ws, sender])?)
}

fn owner(ctx: &Ctx) -> Result<()> {
    if !ctx.is_host_owner() || ctx.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner on this server can manage Discord access."));
    }
    Ok(())
}

fn changed() -> Error {
    Error::new(Code::Conflict, "Discord access changed. Check it again before continuing.")
}

/// Keep disconnect, repair, identity changes and agent removal from reviving an old grant.
/// TEMP triggers run on the single writer and need no schema change.
pub(crate) fn revocations(tx: &Tx) -> Result<()> {
    tx.execute_batch(
        "CREATE TEMP TRIGGER IF NOT EXISTS discord_connection_changed
         AFTER UPDATE OF state,account,config,belongs_type,belongs_id,orphaned,workspace_id,connector ON main.connections
         WHEN OLD.connector='discord' AND (NEW.state<>'ready' OR OLD.account IS NOT NEW.account
           OR OLD.config IS NOT NEW.config OR OLD.belongs_type IS NOT NEW.belongs_type OR OLD.belongs_id IS NOT NEW.belongs_id
           OR NEW.orphaned OR OLD.workspace_id IS NOT NEW.workspace_id OR OLD.connector IS NOT NEW.connector)
         BEGIN DELETE FROM settings WHERE substr(key,1,length('account:discord_access:'||OLD.workspace_id||':'||OLD.id||':'))
           = 'account:discord_access:'||OLD.workspace_id||':'||OLD.id||':'; END;
         CREATE TEMP TRIGGER IF NOT EXISTS discord_connection_deleted AFTER DELETE ON main.connections
         WHEN OLD.connector='discord'
         BEGIN DELETE FROM settings WHERE substr(key,1,length('account:discord_access:'||OLD.workspace_id||':'||OLD.id||':'))
           = 'account:discord_access:'||OLD.workspace_id||':'||OLD.id||':'; END;
         CREATE TEMP TRIGGER IF NOT EXISTS discord_contact_stopped
         AFTER UPDATE OF opted_out_at,forgotten_at ON main.inbox_people
         WHEN NEW.opted_out_at IS NOT NULL OR NEW.forgotten_at IS NOT OLD.forgotten_at
         BEGIN DELETE FROM settings WHERE substr(key,1,length('account:discord_access:'||OLD.workspace_id||':'))
           = 'account:discord_access:'||OLD.workspace_id||':' AND json_extract(value,'$.scope.sender_id') IN
           (SELECT address FROM inbox_identities WHERE channel='discord' AND workspace_id=OLD.workspace_id AND person_id=OLD.id); END;
         CREATE TEMP TRIGGER IF NOT EXISTS discord_sender_removed AFTER DELETE ON main.inbox_identities
         WHEN OLD.channel='discord'
         BEGIN DELETE FROM settings WHERE substr(key,1,length('account:discord_access:'||OLD.workspace_id||':'))
           = 'account:discord_access:'||OLD.workspace_id||':' AND json_extract(value,'$.scope.sender_id')=OLD.address; END;
         CREATE TEMP TRIGGER IF NOT EXISTS discord_sender_changed
         AFTER UPDATE OF person_id,address,channel,workspace_id ON main.inbox_identities
         WHEN OLD.channel='discord' AND (NEW.person_id IS NOT OLD.person_id OR NEW.address IS NOT OLD.address
           OR NEW.channel IS NOT OLD.channel OR NEW.workspace_id IS NOT OLD.workspace_id)
         BEGIN DELETE FROM settings WHERE substr(key,1,length('account:discord_access:'||OLD.workspace_id||':'))
           = 'account:discord_access:'||OLD.workspace_id||':' AND json_extract(value,'$.scope.sender_id')=OLD.address; END;",
    )?;
    let agents: bool = tx.query_row(
        "SELECT count(*)=4 FROM pragma_table_info('agents') WHERE name IN ('id','workspace_id','state','hidden')",
        [], |r| r.get(0),
    )?;
    if agents {
        tx.execute_batch(
            "CREATE TEMP TRIGGER IF NOT EXISTS discord_agent_changed AFTER UPDATE OF state,hidden,workspace_id ON main.agents
             WHEN NEW.state<>'active' OR NEW.hidden OR NEW.workspace_id IS NOT OLD.workspace_id
             BEGIN DELETE FROM settings WHERE substr(key,1,length('account:discord_access:'||OLD.workspace_id||':'))
               = 'account:discord_access:'||OLD.workspace_id||':' AND json_extract(value,'$.agent_id')=OLD.id; END;
             CREATE TEMP TRIGGER IF NOT EXISTS discord_agent_deleted AFTER DELETE ON main.agents
             BEGIN DELETE FROM settings WHERE substr(key,1,length('account:discord_access:'||OLD.workspace_id||':'))
               = 'account:discord_access:'||OLD.workspace_id||':' AND json_extract(value,'$.agent_id')=OLD.id; END;",
        )?;
    }
    Ok(())
}

fn departure(tx: &Tx, c: &Account, event: Departure) -> Result<()> {
    let prefix = prefix(c);
    let removed = match event {
        Departure::Guild(id) => tx.execute(
            "DELETE FROM settings WHERE substr(key,1,length(?1))=?1 AND json_extract(value,'$.scope.guild_id')=?2",
            params![prefix, id],
        )?,
        Departure::Channel(id) => tx.execute(
            "DELETE FROM settings WHERE substr(key,1,length(?1))=?1 AND json_extract(value,'$.scope.channel_id')=?2",
            params![prefix, id],
        )?,
        Departure::MissingGuilds(ids) => tx.execute(
            "DELETE FROM settings WHERE substr(key,1,length(?1))=?1 AND json_extract(value,'$.scope.guild_id') IS NOT NULL
             AND json_extract(value,'$.scope.guild_id') NOT IN (SELECT value FROM json_each(?2))",
            params![prefix, serde_json::to_string(&ids)?],
        )?,
    };
    if removed > 0 {
        ping(tx, c)?;
    }
    Ok(())
}

/// Only called inside the poller's verified write, before we keep any text or file names.
pub(super) fn admit(ctx: &Ctx, tx: &Tx, c: &Account, it: &Inbound) -> Result<Option<String>> {
    let Some(binding) = account_revision(ctx, tx, c)? else { return Ok(None) };
    if !it.meta["discord_departure"].is_null() {
        departure(tx, c, serde_json::from_value(it.meta["discord_departure"].clone())?)?;
        return Ok(None);
    }
    let Some(scope) = Scope::read(it).filter(|s| s.allowed(&c.config)) else { return Ok(None) };
    if it.ours || it.status.is_some() || !discord::valid_id(&it.external_id) || it.sent_at > tx.now + MINUTE {
        return Ok(None);
    }
    let key = key(c, &scope);
    let current = load(tx, &key)?.filter(|g| g.binding == binding);
    let words = it.text.trim();
    let stop = words.eq_ignore_ascii_case("chausar stop") || (!it.group && rules::is_opt_out(words));
    let allow = words.eq_ignore_ascii_case("chausar allow review") && it.attachments.is_empty();
    if stop || allow {
        // Keep only the provider id for replay protection, never the command or any files.
        // An old stop is safe to ignore after newer, explicit consent in the same scope.
        let src = ingest::source(c);
        if it.sent_at <= tx.now - DAY
            || tx.execute(
                "INSERT OR IGNORE INTO inbox_seen(workspace_id,source,external_id,at) VALUES(?,?,?,?)",
                params![c.workspace_id, src, it.external_id, tx.now],
            )? == 0
        {
            return Ok(None);
        }
        if stop {
            if current.is_some_and(|g| it.sent_at >= g.requested_at) {
                tx.execute("DELETE FROM settings WHERE key=?", [&key])?;
                ping(tx, c)?;
            }
            return Ok(None);
        }
        if current.is_some_and(|g| g.agent_id.is_some() || it.sent_at <= g.requested_at)
            || sender_blocked(tx, &c.workspace_id, &scope.sender_id)?
        {
            return Ok(None);
        }
        let prefix = prefix(c);
        tx.execute(
            "DELETE FROM settings WHERE substr(key,1,length(?1))=?1 AND (json_extract(value,'$.binding')<>?2
             OR (json_extract(value,'$.agent_id') IS NULL AND json_extract(value,'$.requested_at')<=?3))",
            params![prefix, binding, tx.now - DAY],
        )?;
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM settings WHERE substr(key,1,length(?1))=?1 AND key<>?2",
            params![prefix, key],
            |r| r.get(0),
        )?;
        if count < MAX_SCOPES {
            save(
                tx,
                &key,
                &Grant {
                    id: new_id("dgr"),
                    binding,
                    scope,
                    requested_at: it.sent_at,
                    approved_at: None,
                    agent_id: None,
                },
            )?;
            ping(tx, c)?;
        }
        return Ok(None);
    }
    let Some(grant) = current else { return Ok(None) };
    if !grant.approved_at.is_some_and(|at| it.sent_at > at)
        || !grant.agent_id.as_deref().is_some_and(|id| active(tx, &c.workspace_id, id))
        || sender_blocked(tx, &c.workspace_id, &scope.sender_id)?
        || tx
            .prepare_cached(
                "SELECT 1 FROM inbox_threads t LEFT JOIN inbox_identities i ON i.id=t.reply_identity
             WHERE t.workspace_id=?1 AND t.connection_id=?2 AND t.channel='discord' AND t.external_thread=?3
               AND (t.group_chat<>?4 OR (NOT ?4 AND (i.address IS NOT ?5 OR i.person_id IS NOT t.person_id
                 OR i.workspace_id IS NOT t.workspace_id OR i.channel IS NOT t.channel)))",
            )?
            .exists(params![c.workspace_id, c.id, scope.channel_id, it.group, scope.sender_id])?
    {
        return Ok(None);
    }
    Ok(Some(grant.id))
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "DiscordAccess")]
struct Access {
    id: String,
    scope: Scope,
    agent_id: Option<String>,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "DiscordBot")]
struct Bot {
    connection_id: String,
    label: String,
    enabled: bool,
    revision: String,
    grants: Vec<Access>,
}

fn bots(ctx: &Ctx) -> Result<Vec<Bot>> {
    owner(ctx)?;
    let ws = ctx.workspace()?;
    ctx.read(|db| {
        let mut q = db.prepare("SELECT * FROM connections WHERE workspace_id=? AND connector='discord' AND state='ready' ORDER BY label,id")?;
        let mut bots = Vec::new();
        for row in q.query_map([ws], connection::load)? {
            let c = row?;
            let Some(revision) = account_revision(ctx, db, &c)? else { continue };
            let enabled = c.config[MODE] == "scoped";
            let mut grants = Vec::new();
            if enabled {
                let mut q = db.prepare(
                    "SELECT value FROM settings WHERE substr(key,1,length(?1))=?1
                     AND json_extract(value,'$.binding')=?2 AND (json_extract(value,'$.agent_id') IS NOT NULL
                     OR json_extract(value,'$.requested_at')>?3) ORDER BY updated_at DESC, key LIMIT ?4",
                )?;
                let rows = q.query_map(params![prefix(&c),revision,ctx.k.now() - DAY,MAX_SCOPES], |r| {
                    chausar_kernel::db::json_col::<Grant>(r, "value")
                })?;
                for row in rows {
                    let Grant { id, scope, agent_id, .. } = row?;
                    grants.push(Access { id, scope, agent_id });
                }
            }
            bots.push(Bot { connection_id: c.id, label: c.label, enabled, revision, grants });
        }
        Ok(bots)
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "DiscordMode")]
struct Mode {
    connection_id: String,
    revision: String,
    enabled: bool,
}

fn mode(ctx: &Ctx, i: Mode) -> Result<Done> {
    owner(ctx)?;
    let ws = ctx.workspace()?;
    ctx.write(|tx| {
        chausar_kernel::hold::require_running(tx, ws)?;
        let mut c = connection::get(tx, ws, &i.connection_id)?;
        if account_revision(ctx, tx, &c)?.as_deref() != Some(i.revision.as_str()) {
            return Err(changed());
        }
        let next = if i.enabled { "scoped" } else { "off" };
        if c.config[MODE] != next {
            c.config[MODE] = json!(next);
            tx.execute(
                "UPDATE connections SET config=?,cursor=NULL WHERE id=?",
                params![c.config.to_string(), c.id],
            )?;
            if i.enabled {
                crate::poll::enqueue(tx, &c)?;
                tx.execute(
                    "UPDATE jobs SET run_at=min(run_at,?1) WHERE dedupe=?2 AND state='queued'",
                    params![tx.now, format!("poll:{}", c.id)],
                )?;
            }
            ping(tx, &c)?;
        }
        Ok(DONE)
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "DiscordDecide")]
struct Decide {
    connection_id: String,
    grant_id: String,
    scope: Scope,
    decision: Decision,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "DiscordDecision")]
enum Decision {
    Approve { agent_id: String },
    Revoke,
}

fn decide(ctx: &Ctx, i: Decide) -> Result<Done> {
    owner(ctx)?;
    let ws = ctx.workspace()?;
    ctx.write(|tx| {
        let c = connection::get(tx, ws, &i.connection_id)?;
        let Some(binding) = account_revision(ctx, tx, &c)? else { return Err(changed()) };
        if c.config[MODE] != "scoped" || !i.scope.valid() || !i.scope.allowed(&c.config) {
            return Err(changed());
        }
        let key = key(&c, &i.scope);
        let Some(mut grant) = load(tx, &key)?.filter(|g| g.id == i.grant_id && g.binding == binding) else {
            return Err(changed());
        };
        if let Decision::Approve { agent_id: agent } = i.decision {
            chausar_kernel::hold::require_running(tx, ws)?;
            if grant.agent_id.is_some()
                || grant.requested_at <= tx.now - DAY
                || !active(tx, ws, &agent)
                || sender_blocked(tx, ws, &grant.scope.sender_id)?
            {
                return Err(changed());
            }
            grant.id = new_id("dgr");
            grant.agent_id = Some(agent);
            grant.approved_at = Some(tx.now);
            save(tx, &key, &grant)?;
        } else {
            tx.execute("DELETE FROM settings WHERE key=?", [&key])?;
        }
        ping(tx, &c)?;
        Ok(DONE)
    })
}

/// Resolve the same live, two-party grant used by a message review.
pub(super) fn memory_grant(
    ctx: &Ctx,
    db: &Db,
    c: &Account,
    scope: &Scope,
) -> Result<Option<(String, String)>> {
    if c.config[MODE] != "scoped" || !scope.valid() || !scope.allowed(&c.config) {
        return Ok(None);
    }
    let Some(binding) = account_revision(ctx, db, c)? else { return Ok(None) };
    let Some(g) = load(db, &key(c, scope))? else { return Ok(None) };
    if g.binding != binding || g.scope != *scope || g.approved_at.is_none() {
        return Ok(None);
    }
    Ok(g.agent_id.map(|agent| (g.id, agent)))
}

pub(super) use review::enqueue;

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("inbox.discord_access", "Review Discord access").ui_only().owner_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move { bots(&c) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "inbox.discord_access_mode", "Change Discord listening")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: Mode| async move { mode(&c, i) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "inbox.discord_access_decide", "Approve or revoke Discord access")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: Decide| async move { decide(&c, i) },
    );
    review::register(s);
}
