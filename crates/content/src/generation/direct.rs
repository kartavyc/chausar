//! Direct screens can disappear before the engine answers. Rebuild the same order key
//! from the reviewed request and the last resolved purchase. No browser journal of
//! prompts, credentials or spending decisions. A lookup never queues work.
use super::{
    GenerateInput, Generation, GenerationState, Quote, load, not_connected, pin, provider, quote, recovery,
};
use crate::{assets, store};
use chausar_kernel::{
    Actor, Code, Ctx, Error, Op, Result, Setup,
    rusqlite::{Connection, OptionalExtension, params},
};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Serialize, JsonSchema)]
struct GenerationReview {
    previous: Option<Generation>,
    /// Only for a new, separately confirmed purchase. Absent while the last order is open.
    order_key: Option<String>,
}

pub(super) fn changed() -> Error {
    Error::conflict("The order details changed. Check the pictures, account and price again.")
}

pub(super) fn is_direct(key: &str) -> bool {
    key.starts_with("direct:")
}

fn person(c: &Ctx) -> Result<()> {
    if !matches!(c.actor, Actor::Owner | Actor::Person { .. }) {
        return Err(Error::new(Code::Denied, "Only a person can check a direct media order."));
    }
    Ok(())
}

pub(super) fn stored(c: &Ctx, key: &str) -> Result<String> {
    person(c)?;
    Ok(pin::digest(&[c.actor.to_string(), key.into()]))
}

// The account binding includes the workspace, connection, credential revision and server.
// Use the resolved model so an explicit choice and the same default find the same order.
fn prepare(
    db: &Connection,
    c: &Ctx,
    i: &GenerateInput,
    q: &Quote,
    account: &str,
) -> Result<(GenerationReview, String, Value)> {
    person(c)?;
    let ws = c.workspace()?;
    let mut request = i.clone();
    request.model = Some(q.model.clone());
    request.expected_quote = None;
    request.confirm_cost = false;
    request.order_key = None;
    let mut sources = Vec::new();
    for id in &i.refs {
        let asset = assets::get(db, ws, id)?;
        if asset.kind != assets::AssetKind::Image || asset.state != assets::AssetState::Active {
            return Err(changed());
        }
        sources.push((asset.mime, asset.sha256));
    }
    let identity = pin::digest(&[
        c.actor.to_string(),
        ws.into(),
        account.into(),
        serde_json::to_string(&request)?,
        serde_json::to_string(q)?,
        serde_json::to_string(&sources)?,
    ]);
    // Use insertion order, including when two requests share the same clock tick.
    let previous = db
        .query_row(
            "SELECT * FROM content_generations WHERE workspace_id=? AND by=? AND provider=?
             AND model=? AND prompt=? AND json_extract(input,'$._direct')=?
             ORDER BY rowid DESC LIMIT 1",
            params![ws, c.actor.to_string(), q.provider, q.model, i.prompt, identity],
            load,
        )
        .optional()?;
    let resolved = previous.as_ref().is_none_or(|g| match g.state {
        GenerationState::Done | GenerationState::Failed | GenerationState::Cancelled => true,
        GenerationState::Uncertain => g.charge.is_some(),
        _ => false,
    });
    let order_key = resolved.then(|| {
        let last = previous.as_ref().map(|g| g.id.clone()).unwrap_or_default();
        format!("direct:{}", pin::digest(&[identity.clone(), last]))
    });
    Ok((GenerationReview { previous, order_key }, identity, json!(sources)))
}

fn check(c: &Ctx, i: GenerateInput) -> Result<GenerationReview> {
    person(c)?;
    let ws = c.workspace()?;
    c.read(|db| {
        let db = &db.unchecked_transaction()?;
        if let Some(key) = i.order_key.as_deref() {
            // An exact status check still works after disconnecting the provider or
            // archiving a picture. Never replace a missing order with an older one.
            let previous = db
                .query_row(
                    "SELECT * FROM content_generations WHERE workspace_id=? AND by=? AND order_key=?
                     AND json_extract(input,'$._direct') IS NOT NULL",
                    params![ws, c.actor.to_string(), stored(c, key)?],
                    load,
                )
                .optional()?;
            return Ok(GenerationReview { previous, order_key: None });
        }
        let q = quote(&i)?;
        if !q.paid || i.expected_quote.as_ref() != Some(&q) {
            return Err(changed());
        }
        let p = provider(&q.provider)?;
        let account = recovery::account(db, &c.k, ws, &p)?.ok_or_else(|| not_connected(i.kind, Some(&p)))?;
        Ok(prepare(db, c, &i, &q, &account.binding)?.0)
    })
}

// Inside the same write as the reservation, after checking for a committed duplicate.
pub(super) fn bind(
    db: &Connection,
    c: &Ctx,
    i: &GenerateInput,
    q: &Quote,
    key: &str,
    input: &mut Value,
) -> Result<()> {
    let (review, identity, sources) = prepare(db, c, i, q, input["_account"].as_str().ok_or_else(changed)?)?;
    if review.order_key.as_deref() != Some(key) {
        return Err(changed());
    }
    input["_direct"] = json!(identity);
    input["_sources"] = sources;
    Ok(())
}

// Compare the bytes that will actually leave, even if the file was replaced after checkout.
pub(super) fn check_sources(saved: &Value, refs: &[(String, Vec<u8>)]) -> Result<()> {
    if let Some(expected) = saved.get("_sources") {
        let actual: Vec<_> = refs.iter().map(|(mime, bytes)| (mime, store::sha256(bytes))).collect();
        if expected != &json!(actual) {
            return Err(changed());
        }
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("content.generation_review", "Check a direct media order").ui_only().for_team(),
        |c: Ctx, i: GenerateInput| async move { check(&c, i) },
    );
}
