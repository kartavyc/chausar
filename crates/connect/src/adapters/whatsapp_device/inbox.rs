//! An explicit, owner-initiated import. Browsing returns direct chat identifiers
//! and dates only. Including sent texts requires fresh consent for this chat.
use super::*;
use crate::inbox::ingest;
use chausar_kernel::{
    ById, Ms, NewEvent, Op, SECOND, Tx, new_id,
    rusqlite::{Connection as Db, OptionalExtension, params},
};
use serde::Serialize;
use std::collections::HashSet;

pub(super) const MESSAGE_LIMIT: usize = 100;
const HISTORY_PAGES: usize = 4;

#[derive(Serialize, JsonSchema)]
struct WhatsAppChat {
    chat: String,
    last_at: Ms,
}

#[derive(Serialize, JsonSchema)]
struct WhatsAppChats {
    chats: Vec<WhatsAppChat>,
    complete: bool,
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
    complete: bool,
}

fn direct(chat: &str) -> bool {
    let Some(number) = chat.strip_suffix("@c.us").or_else(|| chat.strip_suffix("@lid")) else {
        return false;
    };
    (5..=20).contains(&number.len()) && number.bytes().all(|c| c.is_ascii_digit())
}

pub(crate) fn still_linked(db: &Db, row: &Connection) -> Result<()> {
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

fn linked_at(db: &Db, id: &str) -> Result<Ms> {
    connection::cursor(db, id)?.and_then(|v| v["linked_at"].as_i64()).ok_or_else(changed)
}

struct HistoryLink {
    row: Connection,
    bridge: Bridge,
    grant: String,
    linked: Ms,
}

impl HistoryLink {
    fn open(ctx: &Ctx, id: &str) -> Result<Self> {
        owner(ctx)?;
        let row = lookup(ctx, id)?;
        if row.state != ConnectionState::Ready || row.orphaned || row.account.is_none() {
            return Err(expired());
        }
        ctx.read(|db| {
            still_linked(db, &row)?;
            let linked = linked_at(db, id)?;
            let (secret, grant) = ctx.k.vault().versioned_in(db, &bridge::key(&row))?.ok_or_else(expired)?;
            let port = row.config["port"].as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(expired)?;
            let bridge = Bridge::new(&row, port, &secret)?;
            Ok(Self { row, bridge, grant, linked })
        })
    }

    fn check(&self, ctx: &Ctx, db: &Db) -> Result<()> {
        if ctx.cancel.is_cancelled() || ctx.k.stopping().is_cancelled() {
            return Err(Error::new(Code::Cancelled, "Stopped."));
        }
        still_linked(db, &self.row)?;
        if linked_at(db, &self.row.id)? != self.linked || Bridge::grant(ctx, db, &self.row)? != self.grant {
            return Err(changed());
        }
        Ok(())
    }

    async fn verify(&self, ctx: &Ctx) -> Result<Identity> {
        ctx.read(|db| self.check(ctx, db))?;
        let result = self.bridge.verify(&self.row).await;
        self.checked(ctx, result)
    }

    fn checked<T>(&self, ctx: &Ctx, result: Result<T>) -> Result<T> {
        ctx.read(|db| self.check(ctx, db))?;
        if let Err(e) = &result
            && e.code == Code::AuthRequired
        {
            ctx.write(|tx| {
                self.check(ctx, tx)?;
                connection::record_problem(tx, &self.row, &e.message, true)
            })?;
        }
        result
    }

    async fn fetch(&self, ctx: &Ctx, chat: Option<&str>, include_sent: bool) -> Result<(Vec<Inbound>, bool)> {
        let phone = format!("{}@c.us", self.verify(ctx).await?.id);
        let through = ctx.k.now();
        // WAHA timestamps are in whole seconds. Exclude the partial second before consent.
        let since = self.linked.div_euclid(SECOND) + 1;
        let until = through.div_euclid(SECOND);
        if since > until {
            return Ok((vec![], true));
        }
        let path = chat.unwrap_or("all").replace('@', "%40");
        let mut items = vec![];
        let mut complete = false;
        let mut anchor = None;
        let mut seen = HashSet::new();
        for index in 0..HISTORY_PAGES {
            // Repeat the previous boundary row. A fixed time window and a small overlap
            // catch shifted pages without dropping other messages from the same second.
            let offset = index * (MESSAGE_LIMIT - 1);
            ctx.read(|db| self.check(ctx, db))?;
            let result = self.bridge.history_page(since, until, &path, include_sent, offset).await;
            let data = self.checked(ctx, result)?;
            self.verify(ctx).await?;
            let rows = data
                .as_array()
                .filter(|items| items.len() <= MESSAGE_LIMIT)
                .ok_or_else(|| unreadable("invalid WhatsApp page size or shape"))?;
            if index > 0 && rows.first().map(page_key) != anchor {
                return Err(unreadable("WhatsApp page boundary shifted"));
            }
            let full = rows.len() == MESSAGE_LIMIT;
            if full || index > 0 {
                check_order(rows)?;
            }
            for row in rows.iter().skip(usize::from(index > 0)) {
                if (full || index > 0) && !seen.insert(page_key(row)) {
                    return Err(unreadable("WhatsApp repeated a row outside the page overlap"));
                }
                items.extend(eligible(row, &phone, chat, include_sent, self.linked, through));
            }
            if !full {
                complete = true;
                break;
            }
            anchor = rows.last().map(page_key);
        }
        items.sort_by_key(|m| m.sent_at);
        Ok((items, complete))
    }
}

fn unreadable(detail: &str) -> Error {
    Error::unavailable("WAHA returned an unreadable message list.").detail(detail)
}

fn page_key(m: &Value) -> String {
    crate::content_hash(&json!([m["id"], m["timestamp"], m["from"], m["to"], m["fromMe"]]))
}

fn check_order(rows: &[Value]) -> Result<()> {
    let mut previous = i64::MAX;
    for row in rows {
        previous = row["timestamp"]
            .as_i64()
            .filter(|time| *time <= previous)
            .ok_or_else(|| unreadable("WhatsApp pages are out of order"))?;
    }
    Ok(())
}

fn eligible(
    m: &Value,
    phone: &str,
    chat: Option<&str>,
    include_sent: bool,
    linked: Ms,
    through: Ms,
) -> Option<Inbound> {
    let from = m["from"].as_str()?;
    let mid = m["id"].as_str()?;
    let body = m["body"].as_str()?;
    let seconds = m["timestamp"].as_i64()?;
    let sent_at = seconds.checked_mul(SECOND)?;
    // fromMe alone does not establish which conversation the text belongs to.
    let (peer, ours) = match (m["fromMe"].as_bool(), m["to"].as_str()) {
        (Some(true), Some(to)) if include_sent && from == phone => (to, true),
        (Some(false), _) if m["to"].is_null() || m["to"] == phone => (from, false),
        _ => return None,
    };
    if !direct(peer)
        || peer == phone
        || chat.is_some_and(|wanted| peer != wanted)
        || (!m["chatId"].is_null() && m["chatId"] != peer)
        || m["hasMedia"] != false
        || !m["media"].is_null()
        || !m["participant"].is_null()
        || (!m["isGroup"].is_null() && m["isGroup"] != false)
        || seconds <= linked.div_euclid(SECOND)
        || sent_at > through
        || body.trim().is_empty()
        || body.len() > 65536
        || !valid_id(mid)
    {
        return None;
    }
    text_message(m, phone, peer, ours, mid, body, sent_at)
}

pub(super) fn text_message(
    m: &Value,
    phone: &str,
    peer: &str,
    ours: bool,
    mid: &str,
    body: &str,
    sent_at: Ms,
) -> Option<Inbound> {
    let address = peer.strip_suffix("@c.us").map(|n| format!("+{n}")).unwrap_or_else(|| peer.to_owned());
    let mut meta = json!({"untrusted":true});
    // Some replies carry only the stanza id of a serialized WAHA message.
    if mid.starts_with("true_") || mid.starts_with("false_") {
        let stanza = mid.strip_prefix(&format!("{ours}_{peer}_")).filter(|s| valid_id(s))?;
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
    Some(Inbound {
        external_id: external(peer, mid),
        thread: peer.to_owned(),
        from: address,
        ours,
        meta,
        text: body.into(),
        sent_at,
        ..Default::default()
    })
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
            let link = HistoryLink::open(&ctx, &i.id)?;
            let (items, complete) = link.fetch(&ctx, None, false).await?;
            ctx.read(|db| link.check(&ctx, db))?;
            let mut seen = HashSet::new();
            let chats = items
                .into_iter()
                .rev()
                .filter(|m| seen.insert(m.thread.clone()))
                .map(|m| WhatsAppChat { chat: m.thread, last_at: m.sent_at })
                .collect();
            Ok::<_, Error>(WhatsAppChats { chats, complete })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "connections.whatsapp_import", "Add a direct WhatsApp chat to Inbox")
            .ui_only(),
        |ctx: Ctx, i: WhatsAppImport| async move {
            let link = HistoryLink::open(&ctx, &i.id)?;
            if !direct(&i.chat) {
                return Err(Error::invalid("Choose a direct WhatsApp chat."));
            }
            let (items, complete) = link.fetch(&ctx, Some(&i.chat), i.include_sent).await?;
            // An accepted reply must be recorded before its echo can be filed as manual.
            let _guard = crate::poll::hub(&ctx)?.sign_in_lock(&link.row.id).lock_owned().await;
            link.verify(&ctx).await?;
            let (sent, incoming): (Vec<_>, Vec<_>) = items.into_iter().partition(|m| m.ours);
            ctx.write(|tx| {
                link.check(&ctx, tx)?;
                let mut filed = ingest::file(tx, &link.row, &incoming)?;
                file_sent(tx, &link.row, &i.chat, &sent, &mut filed)?;
                Ok(WhatsAppImported {
                    added: filed.new_messages.len(),
                    duplicates: filed.duplicates,
                    complete,
                })
            })
        },
    );
}
