//! Direct pairing proves one Telegram identity. A group requires a separate owner decision
//! for each such identity, on this installation, for this chat (and forum topic) only.
use super::*;
use chausar_kernel::{Empty, new_id};
use rusqlite::Connection as Db;

mod history;
mod routes;
pub(in crate::inbox) use routes::{arrived, departure};

chausar_kernel::machine! {
    TelegramGroupMachine: "inbox_telegram_group" on "inbox_telegram_groups";
    states TelegramGroupState {
        Pending = "pending" ("Waiting for a group decision."),
        Approved = "approved" ("New messages can reach this member's agent."),
        Declined = "declined" final ("The invitation was declined."),
        Left = "left" final ("This member no longer shares group messages."),
    }
    events TelegramGroupAction { Approve = "approve", Decline = "decline", Leave = "leave" }
    Pending: Approve => Approved, Decline => Declined;
    Approved: Leave => Left;
}

#[derive(Serialize, JsonSchema)]
struct TelegramGroup {
    id: String,
    revision: String,
    thread_id: String,
    connection_id: String,
    group_id: String,
    group_name: String,
    member_id: String,
    member_name: String,
    agent_id: String,
    state: TelegramGroupState,
    /// Only this member's own recent messages to this bot in this group or topic.
    history: bool,
    #[serde(skip)]
    history_revision: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TelegramGroupDecision {
    id: String,
    revision: String,
    action: TelegramGroupAction,
}

fn issuer_fields(issuer: Option<&Issuer>) -> (Option<&str>, Option<String>) {
    issuer.map(|i| (i.device.as_str(), crate::content_hash(&json!(i.grant)))).unzip()
}

fn stands(ctx: &Ctx, db: &Db, device: Option<String>, hash: Option<String>) -> Result<bool> {
    let Some(device) = device else { return Ok(hash.is_none()) };
    let Some(owners) = ctx.k.ext::<OwnerDevices>() else { return Ok(false) };
    Ok((owners.0)(db, &device)?.is_some_and(|owner| Some(crate::content_hash(&json!(owner.grant))) == hash))
}

pub(super) fn paired(tx: &Tx, before: &Target, offer: &Offer, token: &str) -> Result<()> {
    let ws = &before.account.workspace_id;
    let t = target(tx, ws, &before.thread.id)?;
    let (device, grant) = issuer_fields(offer.issuer.as_ref());
    tx.execute(
        "INSERT INTO inbox_telegram_pairs(thread_id,workspace_id,connection_id,identity_id,agent_id,stamp,device,grant_hash)
         VALUES(?,?,?,?,?,?,?,?)",
        params![t.thread.id, ws, t.account.id, t.identity_id, offer.agent_id, t.stamp(Some(token)), device, grant],
    )?;
    Ok(())
}

/// Standalone Connect has no agents table. Install these on the kernel's one writer at
/// startup, after every module has migrated. A temporary loss of access ends the proof.
pub(crate) fn revocations(tx: &Tx) -> Result<()> {
    tx.execute_batch(
        "CREATE TEMP TRIGGER IF NOT EXISTS telegram_account_changed
         AFTER UPDATE OF state,account,config,belongs_type,belongs_id,orphaned,workspace_id,connector ON main.connections
         WHEN OLD.connector='telegram' AND
           (NEW.state NOT IN ('ready','needs_attention') OR OLD.account IS NOT NEW.account
            OR OLD.config IS NOT NEW.config OR OLD.belongs_type IS NOT NEW.belongs_type
            OR OLD.belongs_id IS NOT NEW.belongs_id OR NEW.orphaned
            OR OLD.workspace_id IS NOT NEW.workspace_id OR OLD.connector IS NOT NEW.connector)
         BEGIN DELETE FROM inbox_telegram_pairs WHERE connection_id=OLD.id; END;
         CREATE TEMP TRIGGER IF NOT EXISTS telegram_person_stopped
         AFTER UPDATE OF opted_out_at,forgotten_at,lifted_at ON main.inbox_people
         WHEN NEW.opted_out_at IS NOT NULL OR (NEW.forgotten_at IS NOT NULL AND NEW.lifted_at IS NULL)
         BEGIN DELETE FROM inbox_telegram_pairs WHERE identity_id IN
           (SELECT id FROM inbox_identities WHERE person_id=OLD.id); END;
         CREATE TEMP TRIGGER IF NOT EXISTS telegram_history_removed
         AFTER DELETE ON main.inbox_telegram_groups
         BEGIN DELETE FROM settings WHERE key='account:telegram_history:'||OLD.id; END;"
    )?;
    let has_agents: bool = tx.query_row(
        "SELECT count(*)=4 FROM pragma_table_info('agents')
         WHERE name IN ('id','workspace_id','state','hidden')",
        [],
        |r| r.get(0),
    )?;
    if has_agents {
        tx.execute_batch(
            "CREATE TEMP TRIGGER IF NOT EXISTS telegram_agent_removed AFTER DELETE ON main.agents
             BEGIN DELETE FROM inbox_telegram_pairs WHERE agent_id=OLD.id AND workspace_id=OLD.workspace_id; END;
             CREATE TEMP TRIGGER IF NOT EXISTS telegram_agent_changed
             AFTER UPDATE OF state,hidden,workspace_id ON main.agents
             WHEN NEW.state!='active' OR NEW.hidden OR NEW.workspace_id IS NOT OLD.workspace_id
             BEGIN DELETE FROM inbox_telegram_pairs WHERE agent_id=OLD.id AND workspace_id=OLD.workspace_id; END;"
        )?;
    }
    Ok(())
}

fn current(ctx: &Ctx, db: &Db, ws: &str, pair: &str) -> Result<Option<Target>> {
    let Ok(t) = target(db, ws, pair) else { return Ok(None) };
    let Some(agent) = &t.thread.assigned_agent else { return Ok(None) };
    if t.account.connector != "telegram"
        || !agent_works(db, ws, agent)
        || t.account.config["group_mode"] == "off"
        || t.thread.external_thread != t.address
    {
        return Ok(None);
    }
    let Some(token) = crate::adapters::telegram::revision(ctx, db, &t.account.id)? else { return Ok(None) };
    let proof = db
        .query_row(
            "SELECT p.device,p.grant_hash FROM inbox_telegram_pairs p JOIN inbox_people m ON m.id=?1
         WHERE m.workspace_id=?2 AND m.opted_out_at IS NULL AND (m.forgotten_at IS NULL OR m.lifted_at IS NOT NULL)
           AND p.workspace_id=?2 AND p.thread_id=?3
           AND p.identity_id=?4 AND p.connection_id=?5 AND p.agent_id=?6 AND p.stamp=?7",
            params![t.thread.person_id, ws, pair, t.identity_id, t.account.id, agent, t.stamp(Some(&token))],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((device, hash)) = proof else { return Ok(None) };
    Ok(stands(ctx, db, device, hash)?.then_some(t))
}

/// Use the same checks for review, the eventual decision, filing and reading. A member's
/// display name is for the reviewer only. The direct address and account decide identity.
fn groups(ctx: &Ctx, db: &Db, thread: Option<&str>, id: Option<&str>) -> Result<Vec<TelegramGroup>> {
    let ws = ctx.workspace()?;
    let mut q = db.prepare_cached(
        "SELECT g.id,g.thread_id,g.chat,g.topic,coalesce(t.subject,g.chat),g.pair_id,g.state,
                g.device,g.grant_hash,p.connection_id,p.agent_id,coalesce(i.name,i.address)
         FROM inbox_telegram_groups g JOIN inbox_threads t ON t.id=g.thread_id AND t.workspace_id=g.workspace_id
         JOIN inbox_telegram_pairs p ON p.thread_id=g.pair_id AND p.workspace_id=g.workspace_id
         JOIN inbox_identities i ON i.id=p.identity_id AND i.workspace_id=g.workspace_id
         WHERE g.workspace_id=?1 AND (?2 IS NULL OR g.thread_id=?2) AND (?3 IS NULL OR g.id=?3)
           AND t.channel='telegram' AND t.group_chat=1 AND t.external_thread=g.chat
           AND t.connection_id=p.connection_id ORDER BY g.updated_at DESC,g.id"
    )?;
    let mut rows = q.query(params![ws, thread, id])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let pair: String = r.get(5)?;
        let Some(t) = current(ctx, db, ws, &pair)? else { continue };
        if !stands(ctx, db, r.get(7)?, r.get(8)?)? {
            continue;
        }
        let chat: String = r.get(2)?;
        let topic: String = r.get(3)?;
        let mut g = TelegramGroup {
            id: r.get(0)?,
            revision: String::new(),
            thread_id: r.get(1)?,
            connection_id: r.get(9)?,
            group_id: if topic.is_empty() { chat } else { format!("{chat}:{topic}") },
            group_name: r.get(4)?,
            member_id: t.address,
            member_name: r.get(11)?,
            agent_id: r.get(10)?,
            state: enum_col(r, "state")?,
            history: false,
            history_revision: 0,
        };
        if g.state == TelegramGroupState::Approved {
            history::load(ctx, db, &mut g)?;
        }
        g.revision = crate::content_hash(&json!([ws, pair, g, g.history_revision]));
        out.push(g);
    }
    Ok(out)
}

pub(in crate::inbox) fn memory_agent(
    ctx: &Ctx,
    db: &Db,
    id: &str,
    thread: &str,
    sender: &str,
    topic: &str,
) -> Result<Option<String>> {
    Ok(groups(ctx, db, Some(thread), Some(id))?
        .pop()
        .filter(|g| g.state == TelegramGroupState::Approved && g.member_id == sender && g.group_id == topic)
        .map(|g| g.agent_id))
}

fn membership(ctx: &Ctx, db: &Db, id: &str) -> Result<TelegramGroup> {
    groups(ctx, db, None, Some(id))?.pop().ok_or_else(|| Error::not_found("invitation", id))
}

fn decide(ctx: &Ctx, i: TelegramGroupDecision) -> Result<TelegramGroup> {
    owner(ctx)?;
    ctx.write(|tx| {
        let issuer = Issuer::of(ctx, tx)?;
        if membership(ctx, tx, &i.id)?.revision != i.revision {
            return Err(assist::changed());
        }
        tx.advance::<TelegramGroupMachine>(&i.id, i.action, None)?;
        if i.action == TelegramGroupAction::Approve {
            let (device, hash) = issuer_fields(issuer.as_ref());
            tx.execute(
                "UPDATE inbox_telegram_groups SET device=?,grant_hash=? WHERE id=?",
                params![device, hash, i.id],
            )?;
        } else {
            history::clear(tx, &i.id)?;
            tx.execute("DELETE FROM inbox_telegram_routes WHERE sender=?1 OR recipient=?1", [&i.id])?;
        }
        membership(ctx, tx, &i.id)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.machine::<TelegramGroupMachine>();
    s.ops.add(
        Op::read("inbox.telegram_groups", "Review Telegram groups").ui_only().owner_only(),
        |ctx: Ctx, _: Empty| async move {
            owner(&ctx)?;
            ctx.read(|db| {
                Issuer::of(&ctx, db)?;
                groups(&ctx, db, None, None)
            })
        },
    );
    s.ops.add(
        Op::write("inbox.telegram_group_decide", "Approve, decline or leave a Telegram group")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: TelegramGroupDecision| async move { decide(&ctx, i) },
    );
    history::register(s);
    routes::register(s);
}
