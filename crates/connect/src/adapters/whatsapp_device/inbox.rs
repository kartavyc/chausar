//! An explicit, owner-initiated import. Browsing returns direct chat identifiers
//! and dates only. Including sent texts requires fresh consent for this chat.
use super::*;
use crate::inbox::ingest;
use chausar_kernel::{
    ById, Ms, NewEvent, Op, SECOND, Tx, new_id,
    rusqlite::{OptionalExtension, params},
};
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
    #[serde(default)]
    include_sent: bool,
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

async fn fetch(
    ctx: &Ctx,
    id: &str,
    selection: Option<&WhatsAppImport>,
) -> Result<(Connection, Vec<Inbound>)> {
    owner(ctx)?;
    let row = lookup(ctx, id)?;
    if row.state != ConnectionState::Ready || row.orphaned || row.account.is_none() {
        return Err(expired());
    }
    let chat = selection.map(|i| i.chat.as_str());
    let include_sent = selection.is_some_and(|i| i.include_sent);
    if chat.is_some_and(|s| !direct(s)) {
        return Err(Error::invalid("Choose a direct WhatsApp chat."));
    }
    let linked = ctx
        .read(|db| connection::cursor(db, id))?
        .and_then(|v| v["linked_at"].as_i64())
        .ok_or_else(changed)?;
    let bridge = Bridge::load(ctx, &row)?.ok_or_else(expired)?;
    let read = async {
        let phone = format!("{}@c.us", bridge.verify(&row).await?.id);
        ctx.read(|db| still_linked(db, &row))?;
        // WAHA timestamps are in whole seconds. Exclude the partial second before consent.
        let path = chat.unwrap_or("all").replace('@', "%40");
        let data = bridge.messages(linked / SECOND + 1, &path, include_sent).await?;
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
            // fromMe alone does not establish which conversation the text belongs to.
            let (peer, ours) = match (m["fromMe"].as_bool(), m["to"].as_str()) {
                (Some(true), Some(to)) if include_sent && from == phone => (to, true),
                (Some(false), _) if m["to"].is_null() || m["to"] == phone => (from, false),
                _ => continue,
            };
            if !direct(peer)
                || peer == phone
                || chat.is_some_and(|wanted| peer != wanted)
                || (!m["chatId"].is_null() && m["chatId"] != peer)
                || m["hasMedia"] != false
                || !m["media"].is_null()
                || !m["participant"].is_null()
                || (!m["isGroup"].is_null() && m["isGroup"] != false)
                || sent_at <= linked
                || sent_at > ctx.k.now()
                || body.trim().is_empty()
                || body.len() > 65536
                || !valid_id(mid)
            {
                continue;
            }
            let address =
                peer.strip_suffix("@c.us").map(|n| format!("+{n}")).unwrap_or_else(|| peer.to_owned());
            let mut meta = json!({"untrusted":true});
            // Some replies carry only the stanza id of a serialized WAHA message.
            if mid.starts_with("true_") || mid.starts_with("false_") {
                let Some(stanza) = mid.strip_prefix(&format!("{ours}_{peer}_")).filter(|s| valid_id(s))
                else {
                    continue;
                };
                meta["whatsapp_stanza"] = json!(external(peer, stanza));
            }
            if !ours {
                let quote = &m["replyTo"];
                // Never copy quoted bodies or fall back to chronology for an unknown quote.
                meta["whatsapp_quote"] = if quote.is_null() && m["hasQuotedMsg"] != true {
                    json!(false)
                } else if let Some(id) = quote["id"].as_str().filter(|s| valid_id(s))
                    && (quote["participant"].is_null()
                        || quote["participant"] == peer
                        || quote["participant"] == phone)
                    && (quote["chatId"].is_null() || quote["chatId"] == peer)
                {
                    if !quote["participant"].is_null() {
                        meta["quote_from_me"] = json!(quote["participant"] == phone);
                    }
                    json!(external(peer, id))
                } else {
                    json!(true)
                };
            }
            items.push(Inbound {
                external_id: external(peer, mid),
                thread: peer.to_owned(),
                from: address,
                ours,
                meta,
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

pub(super) fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 512
}

pub(super) fn external(chat: &str, id: &str) -> String {
    crate::content_hash(&json!([chat, id]))
}

// These are observations of the linked account. They carry no authority, delivery
// state or inbox.received event, and cannot create a contact or reopen a thread.
fn file_sent(
    tx: &Tx,
    row: &Connection,
    chat: &str,
    sent: &[Inbound],
    filed: &mut ingest::Filed,
) -> Result<()> {
    if sent.is_empty() {
        return Ok(());
    }
    let ws = &row.workspace_id;
    let Some(thread) = tx.query_row(
        "SELECT id FROM inbox_threads WHERE workspace_id=? AND channel=? AND connection_id=? AND external_thread=? AND group_chat=0",
        params![ws, ID, row.id, chat], |r| r.get::<_, String>(0),
    ).optional()? else { return Ok(()) };
    let source = ingest::source(row);
    let mut latest = None;
    for m in sent {
        let id = new_id("msg");
        if tx.execute(
            "INSERT OR IGNORE INTO inbox_seen(workspace_id,source,external_id,message_id,at) VALUES(?,?,?,?,?)",
            params![ws, source, m.external_id, id, tx.now],
        )? == 0 {
            filed.duplicates += 1;
            continue;
        }
        tx.execute(
            "INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,text,attachments,external_id,sent_at,received_at,meta)
             VALUES(?,?,?,'out','linked_device',?,'[]',?,?,?,?)",
            params![id, ws, thread, m.text, m.external_id, m.sent_at, tx.now, m.meta.to_string()],
        )?;
        latest = Some(m.sent_at);
        filed.new_messages.push(id);
    }
    if let Some(at) = latest {
        tx.execute(
            "UPDATE inbox_threads SET last_message_at=max(last_message_at,?) WHERE id=?",
            params![at, thread],
        )?;
        tx.emit(NewEvent::new(ws, "inbox", "linked_context_added", &thread, json!({})))?;
    }
    Ok(())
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
            let (row, items) = fetch(&ctx, &i.id, Some(&i)).await?;
            // An accepted reply must be recorded before its echo can be filed as manual.
            let _guard = crate::poll::hub(&ctx)?.sign_in_lock(&row.id).lock_owned().await;
            let (sent, incoming): (Vec<_>, Vec<_>) = items.into_iter().partition(|m| m.ours);
            ctx.write(|tx| {
                still_linked(tx, &row)?;
                let mut filed = ingest::file(tx, &row, &incoming)?;
                file_sent(tx, &row, &i.chat, &sent, &mut filed)?;
                Ok(WhatsAppImported { added: filed.new_messages.len(), duplicates: filed.duplicates })
            })
        },
    );
}
