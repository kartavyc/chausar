//! A local opt-in for one approved membership. Keep no second archive of messages.
//! Event numbers order arrivals and decisions even within one poll or clock tick.
use super::*;
use chausar_kernel::{Effect, base};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TelegramGroupHistory {
    id: String,
    revision: String,
    enabled: bool,
}

#[derive(Serialize, Deserialize)]
struct Choice {
    workspace: String,
    connection: String,
    seq: i64,
    enabled: bool,
    device: Option<String>,
    grant_hash: Option<String>,
}

// Reserved from settings.get/set. Changing connections.config would break direct pairing.
fn key(id: &str) -> String {
    format!("account:telegram_history:{id}")
}

pub(super) fn clear(tx: &Tx, id: &str) -> Result<()> {
    tx.execute("DELETE FROM settings WHERE key=?", [key(id)])?;
    Ok(())
}

pub(super) fn load(ctx: &Ctx, db: &Db, g: &mut TelegramGroup) -> Result<()> {
    let Some(value) = base::setting(db, &key(&g.id))? else { return Ok(()) };
    let choice: Choice = serde_json::from_value(value)?;
    g.history_revision = choice.seq;
    g.history = choice.enabled
        && choice.workspace == ctx.workspace()?
        && choice.connection == g.connection_id
        && stands(ctx, db, choice.device, choice.grant_hash)?;
    Ok(())
}

fn set(ctx: &Ctx, i: TelegramGroupHistory) -> Result<TelegramGroup> {
    owner(ctx)?;
    if ctx.approval().is_some() {
        return Err(assist::changed());
    }
    let ws = ctx.workspace()?;
    ctx.write(|tx| {
        let issuer = Issuer::of(ctx, tx)?;
        let g = membership(ctx, tx, &i.id)?;
        if g.state != TelegramGroupState::Approved || g.revision != i.revision {
            return Err(assist::changed());
        }
        if g.history == i.enabled {
            return Ok(g);
        }
        let seq = tx.emit(NewEvent::new(
            ws,
            "inbox",
            "telegram_history_changed",
            &g.id,
            json!({"thread_id":g.thread_id,"enabled":i.enabled}),
        ))?;
        let (device, grant_hash) = issuer_fields(issuer.as_ref());
        let choice = Choice {
            workspace: ws.into(),
            connection: g.connection_id,
            seq,
            enabled: i.enabled,
            device: device.map(str::to_owned),
            grant_hash,
        };
        tx.execute(
            "INSERT INTO settings(key,value,updated_at) VALUES(?,?,?)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",
            params![key(&i.id), serde_json::to_string(&choice)?, tx.now],
        )?;
        membership(ctx, tx, &i.id)
    })
}

/// The same live route must exist for every quote. Ignore unaddressed posts, imports,
/// other senders, files and transcriptions. The two sequence bounds exclude messages
/// from before the latest opt-in and later arrivals while this review was queued.
pub(super) fn quotes(db: &Db, ws: &str, g: &TelegramGroup, message: &str, seq: i64) -> Result<Vec<Value>> {
    let mut q = db.prepare_cached(
        "WITH recent AS (
           SELECT seq,json_extract(data,'$.message_id') AS message
           FROM events INDEXED BY events_entity
           WHERE workspace_id=?1 AND entity_id=?2 AND topic='inbox' AND kind='telegram_routed'
             AND seq>?4 AND seq<?5 ORDER BY seq DESC LIMIT 200
         )
         SELECT substr(m.text,1,320)
         FROM recent e JOIN inbox_telegram_routes r ON r.message_id=e.message
           AND r.recipient=?2 AND r.sender=?2 AND r.workspace_id=?1
         JOIN inbox_messages m ON m.id=r.message_id AND m.workspace_id=?1
         JOIN inbox_messages current ON current.id=?3 AND current.workspace_id=?1
         JOIN events arrival ON arrival.seq=?5 AND arrival.workspace_id=?1 AND arrival.entity_id=?2
           AND arrival.topic='inbox' AND arrival.kind='telegram_routed'
           AND json_extract(arrival.data,'$.message_id')=current.id
         WHERE m.id!=?3 AND m.direction='in' AND m.thread_id=?6
           AND m.identity_id=current.identity_id AND m.attachments='[]' AND trim(m.text)!=''
           AND m.sent_at BETWEEN current.sent_at-?7 AND current.sent_at
           AND m.received_at BETWEEN current.received_at-?7 AND current.received_at
         ORDER BY e.seq DESC LIMIT 10",
    )?;
    let mut rows = q.query(params![ws, g.id, message, g.history_revision, seq, g.thread_id, 15 * MINUTE])?;
    let mut quotes = Vec::new();
    while let Some(row) = rows.next()? {
        let quote: String = row.get(0)?;
        quotes.push(json!({"quote":quote,"untrusted":true}));
    }
    quotes.reverse();
    Ok(quotes)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "inbox.telegram_group_history", "Change Telegram group history")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: TelegramGroupHistory| async move { set(&ctx, i) },
    );
}
