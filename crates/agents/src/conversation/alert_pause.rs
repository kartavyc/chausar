//! An exact-chat pause for a single human reader. It shares storage with the
//! channel default override, which still has its own mode and revision.
use super::{Conversation, ConversationState, read_key};
use chausar_kernel::people::{agents::AgentLevel, nothing_here};
use chausar_kernel::{Actor, ById, Ctx, Error, Ms, Op, Result, Setup, new_id};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Serialize, JsonSchema)]
struct ChatAlertPause {
    /// Null follows usual alert settings. Zero is muted. Otherwise a Unix time in milliseconds.
    paused_until: Option<Ms>,
    revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ChatAlertPauseMode {
    Resume,
    Hour,
    Day,
    Mute,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChatAlertPauseChange {
    id: String,
    mode: ChatAlertPauseMode,
    revision: String,
}

fn reader(c: &Ctx, db: &Connection) -> Result<String> {
    match &c.actor {
        Actor::Owner => Ok("owner".into()),
        Actor::Person { .. } => read_key(c, db)?.ok_or_else(nothing_here),
        _ => Err(nothing_here()),
    }
}

fn current(c: &Ctx, db: &Connection, id: &str, reader: &str) -> Result<ChatAlertPause> {
    let ws = c.workspace()?;
    c.k.check_agent_access(db, &c.actor, ws, id, AgentLevel::View)?;
    let (paused_until, saved) = db
        .prepare_cached(
            "SELECT p.paused_until,coalesce(p.pause_revision,'') FROM conversations c
             LEFT JOIN conversations channel ON channel.id=c.channel_id AND channel.workspace_id=c.workspace_id
             LEFT JOIN channel_alert_preferences p ON p.conversation_id=c.id AND p.reader=?3
             WHERE c.workspace_id=?1 AND c.id=?2 AND c.state<>'archived' AND c.origin<>'history_import'
             AND (c.channel_id IS NULL OR channel.state<>'archived')",
        )?
        .query_row(params![ws, id, reader], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))
        .optional()?
        .ok_or_else(nothing_here)?;
    if crate::queue::openai::private_chat(db, id)? {
        return Err(nothing_here());
    }
    let revision = hex::encode(Sha256::digest(format!("{ws}\0{id}\0{reader}\0{saved}")));
    Ok(ChatAlertPause { paused_until, revision })
}

pub(super) fn project(db: &Connection, chat: &mut Conversation, reader: Option<&str>) -> Result<()> {
    if chat.state != ConversationState::Archived && chat.channel_state != Some(ConversationState::Archived) {
        chat.alerts_paused_until = db
            .prepare_cached(
                "SELECT paused_until FROM channel_alert_preferences WHERE conversation_id=? AND reader=coalesce(?,'owner')",
            )?
            .query_row(params![chat.id, reader], |r| r.get(0))
            .optional()?
            .flatten();
    }
    Ok(())
}

pub(crate) fn paused(db: &Connection, id: &str, reader: &str, now: Ms) -> Result<bool> {
    Ok(db
        .prepare_cached(
            "SELECT 1 FROM channel_alert_preferences WHERE conversation_id=?1 AND reader=?2
             AND (paused_until=0 OR paused_until>?3)",
        )?
        .exists(params![id, reader, now])?)
}

fn save(c: &Ctx, change: ChatAlertPauseChange) -> Result<ChatAlertPause> {
    c.write(|tx| {
        let reader = reader(c, tx)?;
        let previous = current(c, tx, &change.id, &reader)?;
        if previous.revision != change.revision {
            return Err(Error::conflict("Your chat alerts changed. Check the current setting and try again."));
        }
        let until = match change.mode {
            ChatAlertPauseMode::Resume => None,
            ChatAlertPauseMode::Hour => Some(tx.now + 3_600_000),
            ChatAlertPauseMode::Day => Some(tx.now + 86_400_000),
            ChatAlertPauseMode::Mute => Some(0),
        };
        if until == previous.paused_until {
            return Ok(previous);
        }
        tx.execute(
            "INSERT INTO channel_alert_preferences(conversation_id,reader,mode,revision,paused_until,pause_revision)
             VALUES (?1,?2,'default','',?3,?4)
             ON CONFLICT(conversation_id,reader) DO UPDATE SET paused_until=excluded.paused_until,
               pause_revision=excluded.pause_revision",
            params![change.id, reader, until, new_id("pause")],
        )?;
        // No shared event or read cursor change is needed to resume a personal alert.
        current(c, tx, &change.id, &reader)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.alert_pause", "See your alert pause for this chat").ui_only(),
        |c: Ctx, i: ById| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                current(&c, &snapshot, &i.id, &reader(&c, &snapshot)?)
            })
        },
    );
    s.ops.add(
        Op::write("conversations.set_alert_pause", "Change your alert pause for this chat")
            .ui_only()
            .for_team(),
        |c: Ctx, i: ChatAlertPauseChange| async move { save(&c, i) },
    );
}
