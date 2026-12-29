//! Default for new chat messages while an agent is already answering. It never changes a
//! saved profile, reorders an existing queue or grants authority to steer someone else's work.
use chausar_kernel::{Actor, Code, Ctx, Effect, Empty, Error, Op, Result, Setup, base, new_id};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ChatDelivery {
    pub(super) join: bool,
    revision: String,
}

pub(super) fn read(db: &Connection) -> Result<ChatDelivery> {
    // Keep the historical behavior until the owner makes a choice.
    Ok(match base::setting(db, base::CHAT_DELIVERY)? {
        Some(v) => serde_json::from_value(v)?,
        None => ChatDelivery { join: true, revision: "initial".into() },
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("messages.delivery_default", "See when new messages join a reply").ui_only(),
        |c: Ctx, _: Empty| async move { c.read(read) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "messages.set_delivery_default", "Choose when new messages join a reply")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: ChatDelivery| async move {
            if c.actor != Actor::Owner || c.approval().is_some() {
                return Err(Error::new(Code::Denied, "Only the owner can manage agent defaults."));
            }
            c.write(|tx| {
                let old = read(tx)?;
                if old.revision != i.revision {
                    return Err(Error::conflict(
                        "Message delivery changed. Reload the setting before saving.",
                    ));
                }
                if old.join == i.join {
                    return Ok(old);
                }
                let next = ChatDelivery { join: i.join, revision: new_id("delivery") };
                base::set_setting(tx, base::CHAT_DELIVERY, &json!(next))?;
                Ok(next)
            })
        },
    );
}
