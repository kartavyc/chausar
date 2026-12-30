//! One guarded request and a shared daily reservation for background work.
use super::*;
use crate::brain;
use chausar_providers::runtime::PromptGuard;

/// Authorize the exact pinned client and reserve its maximum price in one write
/// transaction. The reservation survives cancellation, timeout and crashes.
pub(crate) async fn sample(
    c: &Ctx,
    thought: brain::Think,
    expected: &str,
    work: &str,
    valid: impl FnOnce(&Tx) -> Result<bool>,
) -> Result<Option<brain::Thought>> {
    match sample_on(c, thought, expected, work, None, valid).await? {
        Sample::Skipped => Ok(None),
        Sample::Sent(answer) => Ok(answer),
    }
}

/// The same request for a memory review, on the separate AI if the owner agreed to one.
/// `thought.choice` still names the AI that gave the replies.
pub(crate) async fn sample_memory(
    c: &Ctx,
    thought: brain::Think,
    expected: &str,
    work: &str,
    valid: impl Fn(&Connection) -> Result<bool> + Send + Sync + 'static,
) -> Result<Sample> {
    let agent = thought.agent_id.clone().unwrap_or_default();
    let valid = std::sync::Arc::new(valid);
    let guard: PromptGuard = {
        let (c, work, expected, valid) = (c.clone(), work.to_owned(), expected.to_owned(), valid.clone());
        std::sync::Arc::new(move || {
            let ws = c.workspace()?;
            if !c.cancel.is_cancelled()
                && c.read(|db| Ok(valid(db)? && memory_allowed(db, &c, ws, &agent, &work, &expected)?))?
            {
                Ok(())
            } else {
                Err(Error::conflict("These replies changed or a review has started. Check the chat again."))
            }
        })
    };
    sample_on(c, thought, expected, work, Some(guard), |tx| valid(tx)).await
}

/// A sent request with an unusable answer still consumes the receipt.
pub(crate) enum Sample {
    Skipped,
    Sent(Option<brain::Thought>),
}

async fn sample_on(
    c: &Ctx,
    mut thought: brain::Think,
    expected: &str,
    work: &str,
    guard: Option<PromptGuard>,
    valid: impl FnOnce(&Tx) -> Result<bool>,
) -> Result<Sample> {
    let memory = guard.is_some();
    let ws = c.workspace()?;
    let Some(agent) = thought.agent_id.as_deref() else { return Ok(Sample::Skipped) };
    // A bounded text request has exactly two messages, even for structured reviews.
    if let Some(schema) = &thought.schema {
        thought.prompt.push_str(&format!("\n\nAnswer with one JSON object matching this schema:\n{schema}"));
    }
    let Some((r, utc, reserved)) = c.write(|tx| {
        if c.cancel.is_cancelled() || !valid(tx)? {
            return Ok(None);
        }
        let Some((p, r)) = current(tx, c, ws, agent, work, expected, tx.now)? else { return Ok(None) };
        // The caller pins the account and model that last handled the source.
        let Ok(limit) = u64::try_from(p.daily_limit.minor) else { return Ok(None) };
        if !source_matches(&r, &thought.choice) {
            return Ok(None);
        }
        let bytes = thought.prompt.len().saturating_add(thought.system.len());
        let automatic = memory && p.memory_ai.as_ref().is_some_and(|m| m.lower_cost);
        let original = r.model.as_ref().and_then(|model| r.runtime.review_cost_bound(model, bytes, tx.now));
        let r = if memory {
            let Some(r) = memory_client(tx, c, ws, &p, r, tx.now)? else { return Ok(None) };
            r
        } else {
            r
        };
        let Some(model) = r.model.as_deref() else { return Ok(None) };
        let Some(reserved) = r.runtime.review_cost_bound(model, bytes, tx.now) else { return Ok(None) };
        let Some(hub) = c.k.ext::<ProviderHub>() else { return Ok(None) };
        if automatic && original.is_none_or(|cost| cost <= reserved) {
            return Ok(None);
        }
        if !hub.review_available(tx, &r, tx.now)? {
            return Ok(None);
        }
        if p.reserve_percent > 0
            && hub.review_plan_remaining(tx, &r, tx.now)?.is_none_or(|left| left <= p.reserve_percent)
        {
            return Ok(None);
        }
        let mut usage = day(tx, ws, tx.now)?;
        if usage.micros.saturating_add(reserved) > limit * 10_000 {
            return Ok(None);
        }
        usage.micros += reserved;
        set_day(tx, ws, &usage)?;
        Ok(Some((r, usage.utc, reserved)))
    })?
    else {
        return Ok(Sample::Skipped);
    };

    let (answer, cost) = brain::background_guarded(c, thought, r.clone(), guard).await?;
    if let Some(cost) = cost {
        c.write(|tx| {
            let mut usage = day(tx, ws, tx.now)?;
            if usage.utc == utc {
                usage.micros = usage.micros.saturating_sub(reserved).saturating_add(cost);
                set_day(tx, ws, &usage)?;
            }
            Ok(())
        })?;
    }
    Ok(Sample::Sent(
        (answer.by.provider.as_deref() == Some(&r.provider_id)
            && r.model
                .as_deref()
                .zip(answer.by.model.as_deref())
                .is_some_and(|(selected, answered)| r.runtime.review_model_matches(selected, answered)))
        .then_some(answer),
    ))
}
