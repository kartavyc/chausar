//! An explicit, owner-initiated import. Browsing returns direct chat identifiers
//! and dates only. Only the selected sender's new text enters the regular Inbox.
use super::*;
use crate::inbox::ingest;
use chausar_kernel::{ById, Ms, Op, SECOND};
use serde::Serialize;
use std::collections::HashSet;

#[derive(Serialize, JsonSchema)]
struct WhatsAppChat {
    chat: String,
    last_at: Ms,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WhatsAppImport {
    id: String,
    chat: String,
}

#[derive(Serialize, JsonSchema)]
struct WhatsAppImported {
    added: usize,
    duplicates: usize,
}

fn direct(chat: &str) -> bool {
    let Some(number) = chat.strip_suffix("@c.us").or_else(|| chat.strip_suffix("@lid")) else {
        return false;
    };
    (5..=20).contains(&number.len()) && number.bytes().all(|c| c.is_ascii_digit())
}

fn still_linked(db: &chausar_kernel::rusqlite::Connection, row: &Connection) -> Result<()> {
    let current = connection::get(db, &row.workspace_id, &row.id)?;
    if current.connector != ID
        || current.state != ConnectionState::Ready
        || current.orphaned
        || current.updated_at != row.updated_at
        || current.account != row.account
        || current.config != row.config
    {
        return Err(changed());
    }
    Ok(())
}

async fn fetch(ctx: &Ctx, id: &str, chat: Option<&str>) -> Result<(Connection, Vec<Inbound>)> {
    owner(ctx)?;
    let row = lookup(ctx, id)?;
    if row.state != ConnectionState::Ready || row.orphaned || row.account.is_none() {
        return Err(expired());
    }
    if chat.is_some_and(|s| !direct(s)) {
        return Err(Error::invalid("Choose a direct WhatsApp chat."));
    }
    let linked = ctx
        .read(|db| connection::cursor(db, id))?
        .and_then(|v| v["linked_at"].as_i64())
        .ok_or_else(changed)?;
    let bridge = Bridge::load(ctx, &row)?.ok_or_else(expired)?;
    let read = async {
        bridge.verify(&row).await?;
        ctx.read(|db| still_linked(db, &row))?;
        // WAHA timestamps are in whole seconds. Exclude the partial second before consent.
        let path = chat.unwrap_or("all").replace('@', "%40");
        let data = bridge.messages(linked / SECOND + 1, &path).await?;
        let messages = data
            .as_array()
            .filter(|items| items.len() <= 100)
            .ok_or_else(|| Error::unavailable("WAHA returned an unreadable message list."))?;
        bridge.verify(&row).await?;
        let mut items = vec![];
        for m in messages {
            let (Some(from), Some(mid), Some(body), Some(sent_at)) = (
                m["from"].as_str(),
                m["id"].as_str(),
                m["body"].as_str(),
                m["timestamp"].as_i64().and_then(|s| s.checked_mul(SECOND)),
            ) else {
                continue;
            };
            if !direct(from)
                || chat.is_some_and(|wanted| from != wanted)
                || m["fromMe"] != false
                || m["hasMedia"] != false
                || !m["participant"].is_null()
                || sent_at <= linked
                || sent_at > ctx.k.now()
                || body.trim().is_empty()
                || body.len() > 65536
                || mid.is_empty()
                || mid.len() > 512
            {
                continue;
            }
            let address =
                from.strip_suffix("@c.us").map(|n| format!("+{n}")).unwrap_or_else(|| from.to_owned());
            items.push(Inbound {
                external_id: crate::content_hash(&json!([from, mid])),
                thread: from.to_owned(),
                from: address,
                text: body.into(),
                sent_at,
                ..Default::default()
            });
        }
        items.sort_by_key(|m| m.sent_at);
        Ok::<_, Error>(items)
    }
    .await;
    if let Err(e) = &read
        && e.code == Code::AuthRequired
    {
        ctx.write(|tx| {
            still_linked(tx, &row)?;
            connection::record_problem(tx, &row, &e.message, true)
        })?;
    }
    Ok((row, read?))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Fetch, "connections.whatsapp_chats", "List recent direct WhatsApp chats").ui_only(),
        |ctx: Ctx, i: ById| async move {
            let (row, items) = fetch(&ctx, &i.id, None).await?;
            ctx.read(|db| still_linked(db, &row))?;
            let mut seen = HashSet::new();
            Ok::<_, Error>(
                items
                    .into_iter()
                    .rev()
                    .filter(|m| seen.insert(m.thread.clone()))
                    .map(|m| WhatsAppChat { chat: m.thread, last_at: m.sent_at })
                    .collect::<Vec<_>>(),
            )
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "connections.whatsapp_import", "Add a direct WhatsApp chat to Inbox")
            .ui_only(),
        |ctx: Ctx, i: WhatsAppImport| async move {
            let (row, items) = fetch(&ctx, &i.id, Some(&i.chat)).await?;
            ctx.write(|tx| {
                still_linked(tx, &row)?;
                let filed = ingest::file(tx, &row, &items)?;
                Ok(WhatsAppImported { added: filed.new_messages.len(), duplicates: filed.duplicates })
            })
        },
    );
}
