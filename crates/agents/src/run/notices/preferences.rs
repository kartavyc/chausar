//! A channel's shared default and each reader's independent choice.
use chausar_kernel::people::{agents::AgentLevel, nothing_here};
use chausar_kernel::{Actor, ById, Ctx, Error, Op, Result, Setup};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ChannelAlertMode {
    Default,
    Finished,
    Quiet,
}

#[derive(Serialize, JsonSchema)]
struct ChannelAlertPreference {
    mode: ChannelAlertMode,
    default_quiet: bool,
    revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChannelAlertChange {
    id: String,
    mode: ChannelAlertMode,
    revision: String,
}

fn reader(c: &Ctx, db: &Connection) -> Result<String> {
    match &c.actor {
        Actor::Owner => Ok("owner".into()),
        Actor::Person { .. } => crate::conversation::read_key(c, db)?.ok_or_else(nothing_here),
        _ => Err(nothing_here()),
    }
}

fn current(c: &Ctx, db: &Connection, id: &str, reader: &str) -> Result<ChannelAlertPreference> {
    let ws = c.workspace()?;
    c.k.check_agent_access(db, &c.actor, ws, id, AgentLevel::View)?;
    let (mode, quiet, shared_revision, saved_revision) = db
        .prepare_cached(
            "SELECT coalesce(p.mode,'default') AS mode, c.channel_quiet, c.channel_revision, coalesce(p.revision,'')
             FROM conversations c LEFT JOIN channel_alert_preferences p ON p.conversation_id=c.id AND p.reader=?3
             WHERE c.workspace_id=?1 AND c.id=?2 AND c.kind='group' AND c.channel_id IS NULL
               AND c.parent_id IS NULL AND c.state<>'archived' AND c.origin<>'history_import'",
        )?
        .query_row(params![ws, id, reader], |r| {
            Ok((chausar_kernel::enum_col(r, "mode")?, r.get(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
        })
        .optional()?
        .ok_or_else(nothing_here)?;
    if crate::queue::openai::private_chat(db, id)? {
        return Err(nothing_here());
    }
    // Even an unset choice is bound to this reader's grant and the shared default they saw.
    let revision = hex::encode(Sha256::digest(
        format!("{ws}\0{id}\0{reader}\0{shared_revision}\0{saved_revision}").as_bytes(),
    ));
    Ok(ChannelAlertPreference { mode, default_quiet: quiet, revision })
}

fn save(c: &Ctx, change: ChannelAlertChange) -> Result<ChannelAlertPreference> {
    c.write(|tx| {
        let reader = reader(c, tx)?;
        let previous = current(c, tx, &change.id, &reader)?;
        if previous.revision != change.revision {
            return Err(Error::conflict("Your channel alert settings changed. Review them and try again."));
        }
        if previous.mode == change.mode {
            return Ok(previous);
        }
        tx.execute(
            "INSERT INTO channel_alert_preferences (conversation_id,reader,mode,revision) VALUES (?1,?2,?3,?4)
             ON CONFLICT(conversation_id,reader) DO UPDATE SET mode=excluded.mode,revision=excluded.revision",
            params![change.id, reader, chausar_kernel::enum_str(&change.mode)?, uuid::Uuid::new_v4().simple().to_string()],
        )?;
        // Changing a private preference emits no shared event.
        current(c, tx, &change.id, &reader)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.channel_alerts", "See your channel alert settings").ui_only(),
        |c: Ctx, i: ById| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                current(&c, &snapshot, &i.id, &reader(&c, &snapshot)?)
            })
        },
    );
    s.ops.add(
        Op::write("conversations.set_channel_alerts", "Save your channel alert settings")
            .ui_only()
            .for_team(),
        |c: Ctx, i: ChannelAlertChange| async move { save(&c, i) },
    );
}
