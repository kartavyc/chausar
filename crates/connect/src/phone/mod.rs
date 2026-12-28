//! One verified Twilio number per workspace. No general Twilio tool,
//! background redial or default account. See docs/phone.md.
mod calls;
mod conversation;
mod media;
mod receipt_recovery;
mod review;
mod twilio;

pub(super) fn routes(k: &chausar_kernel::Kernel) -> axum::Router {
    receipt_recovery::routes(k).merge(conversation::routes(k))
}

use crate::Hub;
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{
    Actor, ById, Code, Ctx, DONE, Done, Effect, Empty, Error, Ms, NewEvent, Op, Result, Secret, Setup, Vault,
    address::Address, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use twilio::Api;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PhoneSetup {
    account: String,
    auth_token: String,
    number: String,
    incoming: bool,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
struct PhoneLine {
    id: String,
    account: String,
    number: String,
    number_sid: String,
    incoming: bool,
    connected_at: Ms,
}

fn owner(c: &Ctx) -> Result<&str> {
    let ws = c.workspace()?;
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can use phone calls."));
    }
    Ok(ws)
}

fn number(s: &str) -> bool {
    s.starts_with('+')
        && s[1..].bytes().all(|b| b.is_ascii_digit())
        && Address::parse(s, Some("call")).is_ok_and(|a| a.text() == s)
}

fn sid(s: &str, prefix: &str) -> bool {
    s.len() == 34 && s.starts_with(prefix) && s[2..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn changed() -> Error {
    Error::conflict("The line or call changed. Check it again.")
}

fn token_name(id: &str) -> String {
    format!("phone:{id}:token")
}

async fn lock(c: &Ctx) -> Result<tokio::sync::OwnedMutexGuard<()>> {
    let hub = c.k.ext::<Hub>().ok_or_else(|| Error::internal("missing hub"))?;
    Ok(hub.refresh_lock(&format!("phone:{}", owner(c)?)).lock_owned().await)
}

fn line(c: &Ctx) -> Result<Option<PhoneLine>> {
    let ws = owner(c)?;
    c.read(|db| {
        let row = db
            .query_row(
                "SELECT id, account, number, number_sid, incoming, connected_at
             FROM phone_lines WHERE workspace_id=?",
                [ws],
                |r| {
                    Ok(PhoneLine {
                        id: r.get(0)?,
                        account: r.get(1)?,
                        number: r.get(2)?,
                        number_sid: r.get(3)?,
                        incoming: r.get(4)?,
                        connected_at: r.get(5)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    })
}

fn load(c: &Ctx, id: &str) -> Result<(PhoneLine, Api)> {
    let l = line(c)?.filter(|l| l.id == id).ok_or_else(changed)?;
    let token = c.k.vault().get(&token_name(&l.id))?.ok_or_else(changed)?;
    let api = Api::new(c, &l.account, token)?;
    Ok((l, api))
}

async fn connect(c: Ctx, i: PhoneSetup) -> Result<PhoneLine> {
    let ws = owner(&c)?;
    let _guard = lock(&c).await?;
    if !sid(&i.account, "AC") || !number(&i.number) || i.auth_token.trim().is_empty() {
        return Err(Error::invalid(
            "Enter the Twilio account SID, auth token and full number starting with +.",
        ));
    }
    if line(&c)?.is_some() {
        return Err(Error::conflict("Disconnect the current phone line first."));
    }
    let token = Secret::new(i.auth_token);
    let api = Api::new(&c, &i.account, token.clone())?;
    let number_sid = api.verify(&i.number, i.incoming).await?;
    let l = PhoneLine {
        id: new_id("phl"),
        account: i.account,
        number: i.number,
        number_sid,
        incoming: i.incoming,
        connected_at: c.k.now(),
    };
    c.write(|tx| {
        tx.execute(
            "INSERT INTO phone_lines(id,workspace_id,account,number,number_sid,incoming,connected_at)
             VALUES(?,?,?,?,?,?,?)",
            params![l.id, ws, l.account, l.number, l.number_sid, l.incoming, l.connected_at],
        )?;
        c.k.vault().put(tx, &token_name(&l.id), &token)?;
        tx.emit(NewEvent::new(ws, "phone", "connected", &l.id, json!({})))?;
        Ok(l)
    })
}

async fn disconnect(c: Ctx, i: ById) -> Result<Done> {
    let ws = owner(&c)?;
    let _guard = lock(&c).await?;
    c.write(|tx| {
        if tx.execute("DELETE FROM phone_lines WHERE workspace_id=? AND id=?", params![ws, i.id])? != 1 {
            return Err(changed());
        }
        Vault::remove_named(tx, &token_name(&i.id))?;
        tx.emit(NewEvent::new(ws, "phone", "disconnected", &i.id, json!({})))?;
        Ok(DONE)
    })?;
    conversation::disconnect(&c, &i.id);
    Ok(DONE)
}

pub(super) fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(Op::read("phone.line", "See the connected phone line").ui_only(), |c: Ctx, _: Empty| async move {
        line(&c)
    });
    o.add(Op::new(Effect::Admin, "phone.connect", "Connect a Twilio phone number").ui_only(), connect);
    o.add(Op::new(Effect::Admin, "phone.disconnect", "Disconnect a phone number").ui_only(), disconnect);
    o.add(Op::new(Effect::Fetch, "phone.recent", "Check recent phone calls").ui_only(), calls::recent);
    o.add(
        Op::write("phone.review", "Review one spoken message and its estimated cost").ui_only(),
        review::review,
    );
    o.add(
        Op::new(Effect::Spend, "phone.speak", "Approve one spoken phone message")
            .ui_only()
            .facts(review::facts),
        review::speak,
    );
    o.add(
        Op::new(Effect::Send, "phone.end", "End this phone call").ui_only().facts(calls::facts),
        calls::end,
    );
    receipt_recovery::register(s);
    media::register(s);
    conversation::register(s);
}
