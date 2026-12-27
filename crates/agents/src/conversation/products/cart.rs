//! Quantities belong to the authenticated reader and to this conversation.
//! No listing or image is copied out of the message that supplied it.

use super::{ProductCard, ProductSource, product};
use crate::conversation;
use chausar_kernel::forget::Who;
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const MAX_ITEMS: u32 = 50;
const MAX_QUANTITY: u32 = 99;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ThreadCart {
    conversation_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CartQuantity {
    source: ProductSource,
    expected_quantity: u32,
    quantity: u32,
}

#[derive(Serialize, JsonSchema)]
struct CartEntry {
    product: ProductCard,
    quantity: u32,
}

fn reader(c: &Ctx) -> Result<String> {
    match &c.actor {
        Actor::Person { device_id, .. } => Ok(format!("device:{device_id}")),
        Actor::Owner => match c.protected_device() {
            Some(id) => Ok(format!("device:{id}")),
            None if !c.is_paired() => Ok("owner".into()),
            None => Err(Error::new(Code::Denied, "Reconnect this device to use the thread cart.")),
        },
        _ => Err(Error::new(Code::Denied, "Only a person can use the thread cart.")),
    }
}

fn entries(db: &Connection, ws: &str, chat: &str, reader: &str) -> Result<Vec<CartEntry>> {
    let mut q = db.prepare_cached(
        "SELECT ci.message_id, ci.version, ci.part, ci.line, ci.item, ci.quantity, m.updated_at
         FROM conversation_cart_items ci JOIN messages m ON m.id=ci.message_id
         WHERE ci.conversation_id=?1 AND ci.reader=?2 ORDER BY m.seq, ci.part, ci.line, ci.item",
    )?;
    let mut rows = q.query(params![chat, reader])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let source = ProductSource {
            block: super::ProductBlockSource {
                conversation_id: chat.into(),
                message_id: r.get(0)?,
                updated_at: r.get(6)?,
                part: r.get::<_, u32>(2)? as usize,
                line: r.get::<_, u32>(3)? as usize,
            },
            version: r.get(1)?,
            item: r.get::<_, u32>(4)? as usize,
        };
        match product(db, ws, &source) {
            Ok(p) => out.push(CartEntry { product: p.card(source), quantity: r.get(5)? }),
            Err(e) if matches!(e.code, Code::Conflict | Code::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

fn set_quantity(c: &Ctx, tx: &Tx, ws: &str, reader: &str, i: CartQuantity) -> Result<Vec<CartEntry>> {
    let source = &i.source;
    let chat = &source.block.conversation_id;
    conversation::in_workspace(tx, ws, chat)?;
    c.k.check_agent_access(tx, &c.actor, ws, chat, AgentLevel::Chat)?;
    let listing = product(tx, ws, source)?;
    if i.quantity > 0 && listing.in_stock == Some(false) {
        return Err(Error::invalid("This product is out of stock."));
    }
    if i.quantity > MAX_QUANTITY || i.expected_quantity > MAX_QUANTITY {
        return Err(Error::invalid("Choose a quantity from 0 to 99."));
    }
    let key = params![
        chat,
        reader,
        source.block.message_id,
        source.version,
        source.block.part as i64,
        source.block.line as i64,
        source.item as i64
    ];
    let where_item = "conversation_id=?1 AND reader=?2 AND message_id=?3 AND version=?4 AND part=?5 AND line=?6 AND item=?7";
    let current: u32 = tx
        .query_row(&format!("SELECT quantity FROM conversation_cart_items WHERE {where_item}"), key, |r| {
            r.get(0)
        })
        .optional()?
        .unwrap_or(0);
    if current == i.quantity {
        return entries(tx, ws, chat, reader);
    }
    if current != i.expected_quantity {
        return Err(Error::conflict("The cart quantity changed. Check the cart and try again."));
    }
    if i.quantity == 0 {
        tx.execute(&format!("DELETE FROM conversation_cart_items WHERE {where_item}"), key)?;
    } else {
        if current == 0 {
            let count: u32 = tx.query_row(
                "SELECT count(*) FROM conversation_cart_items WHERE conversation_id=? AND reader=?",
                params![chat, reader],
                |r| r.get(0),
            )?;
            if count >= MAX_ITEMS {
                return Err(Error::conflict("Remove an item before adding another to this cart."));
            }
        }
        tx.execute(
            "INSERT INTO conversation_cart_items(conversation_id,reader,message_id,version,part,line,item,quantity)
             VALUES (?,?,?,?,?,?,?,?) ON CONFLICT DO UPDATE SET quantity=excluded.quantity",
            params![chat, reader, source.block.message_id, source.version, source.block.part as i64, source.block.line as i64,
                source.item as i64, i.quantity],
        )?;
    }
    entries(tx, ws, chat, reader)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.cart", "Read your thread cart").ui_only(),
        |c: Ctx, i: ThreadCart| async move {
            let ws = c.workspace()?;
            let reader = reader(&c)?;
            c.read(|db| {
                conversation::in_workspace(db, ws, &i.conversation_id)?;
                c.k.check_agent_access(db, &c.actor, ws, &i.conversation_id, AgentLevel::View)?;
                entries(db, ws, &i.conversation_id, &reader)
            })
        },
    );
    s.ops.add(
        Op::write("conversations.cart_quantity", "Change a quantity in your thread cart")
            .ui_only()
            .for_team(),
        |c: Ctx, i: CartQuantity| async move {
            let ws = c.workspace()?;
            let reader = reader(&c)?;
            c.write(|tx| set_quantity(&c, tx, ws, &reader, i))
        },
    );
}

pub(crate) fn forget(tx: &Tx, ws: &str, who: &Who) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT DISTINCT reader FROM conversation_cart_items ci
         JOIN conversations c ON c.id=ci.conversation_id WHERE c.workspace_id=?",
    )?;
    let readers = q.query_map([ws], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for reader in readers {
        if reader.strip_prefix("device:").is_some_and(|id| who.is(id)) {
            tx.execute(
                "DELETE FROM conversation_cart_items WHERE reader=? AND conversation_id IN
                 (SELECT id FROM conversations WHERE workspace_id=?)",
                params![reader, ws],
            )?;
        }
    }
    Ok(())
}
