//! A retry carries the same key. Two deliberate purchases can have identical prompts.
//! The lookup, limits, generation, job and any approval result commit together.
use super::{
    GenerateInput, GenerateOutcome, Generation, JOB, Provider, Quote, chat, direct, get, not_connected, pin,
    recovery, review, spend,
};
use chausar_kernel::{
    Ctx, Error, NewEvent, NewJob, Result, Tx, json_col, new_id,
    rusqlite::{OptionalExtension, params},
};
use serde_json::{Value, json};

fn key(c: &Ctx, key: Option<&str>) -> Result<Option<String>> {
    let Some(key) = key else {
        // A workflow can lose the reply after this transaction but before it
        // journals the step. Its tag includes the loop pass. A different pass
        // or run is a new order, even with identical words. Never infer an
        // identity for a direct or agent request from the prompt alone.
        return Ok(c.actor.step().map(|tag| {
            pin::digest(&[
                "workflow-media".into(),
                c.actor.to_string(),
                c.actor.run_id().unwrap_or_default().into(),
                tag.into(),
            ])
        }));
    };
    let uuid = uuid::Uuid::parse_str(key).map_err(|_| Error::invalid("Use a UUID for the order key."))?;
    Ok(Some(pin::digest(&[
        c.actor.to_string(),
        c.actor.run_id().unwrap_or_default().into(),
        uuid.to_string(),
    ])))
}

fn existing(
    tx: &Tx,
    ws: &str,
    key: &str,
    input: &GenerateInput,
    account: &Value,
    quote: &Quote,
) -> Result<Option<Generation>> {
    let saved: Option<(String, Value)> = tx
        .query_row(
            "SELECT id,input FROM content_generations WHERE workspace_id=? AND order_key=?",
            [ws, key],
            |r| Ok((r.get(0)?, json_col(r, "input")?)),
        )
        .optional()?;
    let Some((id, saved)) = saved else { return Ok(None) };
    let order = get(tx, ws, &id)?;
    if &saved["_account"] != account
        || &order.quote != quote
        || &serde_json::from_value::<GenerateInput>(saved)? != input
    {
        return Err(Error::conflict(
            "This order key was already used for a different request, price or account.",
        )
        .recovery("Check the original order in Content under Generations."));
    }
    Ok(Some(order))
}

pub(super) fn place(
    c: &Ctx,
    ws: &str,
    mut i: GenerateInput,
    p: &Provider,
    q: &Quote,
) -> Result<GenerateOutcome> {
    let supplied = i.order_key.take();
    let direct_key = supplied.as_deref().filter(|k| direct::is_direct(k));
    let key = if !q.paid {
        None
    } else if let Some(k) = direct_key {
        i.model = Some(q.model.clone());
        Some(direct::stored(c, k)?)
    } else {
        key(c, supplied.as_deref())?
    };
    let mut input = serde_json::to_value(&i)?;
    let outcome = |generation| GenerateOutcome {
        needs_confirmation: false,
        quote: q.clone(),
        generation: Some(generation),
    };
    c.write_with_approval_result("content.generate", |tx| {
        let run = c.actor.run_id();
        chat::may_order(c, tx)?;
        if p.paid {
            let account =
                recovery::account(tx, &c.k, ws, p)?.ok_or_else(|| not_connected(i.kind, Some(p)))?;
            input["_account"] = json!(account.binding);
            review::bind(c, tx, ws, q, i.kind, &mut input)?;
            if let Some(key) = &key
                && let Some(g) = existing(tx, ws, key, &i, &input["_account"], q)?
            {
                return Ok(outcome(g));
            }
            if let Some(key) = direct_key {
                direct::bind(tx, c, &i, q, key, &mut input)?;
            }
        }
        let units = spend::reserve(tx, ws, run, &i, q)?;
        let id = new_id("gen");
        let job = tx.enqueue(
            NewJob::new(ws, JOB, json!({"generation_id": id}))
                .attempts(4)
                .dedupe(format!("content-gen:{id}")),
        )?;
        tx.execute(
            "INSERT INTO content_generations(
                id,workspace_id,kind,provider,model,prompt,input,quote,state,asset_ids,
                by,created_at,updated_at,job_id,paid_run,paid_units,order_key)
             VALUES(?,?,?,?,?,?,?,?,'queued','[]',?,?,?,?,?,?,?)",
            params![
                id,
                ws,
                chausar_kernel::enum_str(&i.kind)?,
                q.provider,
                q.model,
                i.prompt,
                input.to_string(),
                serde_json::to_string(q)?,
                tx.actor(),
                tx.now,
                tx.now,
                job,
                run,
                units,
                key
            ],
        )?;
        tx.emit(NewEvent::new(ws, "content", "generation_created", &id, json!({"provider": q.provider})))?;
        Ok(outcome(get(tx, ws, &id)?))
    })
}
