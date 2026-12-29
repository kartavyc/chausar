//! A scheduled read that checkpoints its opaque cursor with the resulting run.

use super::{Routine, RoutineBody, RoutineCheck, checker, get};
use crate::machines::RoutineState;
use chausar_kernel::mcp_events::{
    Batch, DueWatch, EventAccess, LOOKBACK_DAYS, MAX_EVENTS, McpEventWatch, POLL, PollAt, Progress,
    progress_key, watch_key,
};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Ms, Result, Secret, Tx};
use serde_json::{Map, Value, json};

impl RoutineBody {
    pub(crate) fn event_watch(&self) -> Option<&McpEventWatch> {
        self.check.as_ref()?.mcp_event.as_ref()
    }
}

pub(crate) fn lines(ctx: &Ctx, db: &Connection, body: &RoutineBody) -> Vec<String> {
    let destination = body.event_watch().and_then(|watch| {
        let destination = ctx.k.ext::<chausar_kernel::mcp_events::EventDestination>()?;
        (destination.0)(db, ctx.workspace().ok()?, watch).ok()
    });
    body.lines_for(destination.as_deref())
}

pub(super) fn validate(body: &RoutineBody, check: &RoutineCheck, watch: &McpEventWatch) -> Result<()> {
    let digest = |value: &str| value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit());
    if body.schedule.at.is_some() {
        return Err(Error::invalid("Choose a repeating schedule to check for MCP events."));
    }
    if check.query.is_some()
        || check.op.is_some()
        || !check.input.is_empty()
        || !check.relative_dates.is_empty()
        || check.look_at.is_some()
        || !check.filter.is_empty()
        || check.only_if != super::OnlyIf::Changed
    {
        return Err(Error::invalid("An MCP event must be the routine's only check."));
    }
    if watch.server_id.is_empty()
        || watch.server_id.len() > 128
        || watch.name.is_empty()
        || watch.name.len() > 256
        || watch.name.chars().any(char::is_control)
        || !digest(&watch.definition)
        || !digest(&watch.connection)
        || serde_json::to_vec(&watch.arguments)?.len() > 8 * 1024
    {
        return Err(Error::invalid("Choose a discovered MCP event and check its arguments."));
    }
    fn has_secret(fields: &Map<String, Value>) -> bool {
        fields.iter().any(|(key, value)| chausar_kernel::shown::secret_field(key) || secret(value))
    }
    fn secret(value: &Value) -> bool {
        match value {
            Value::Object(fields) => has_secret(fields),
            Value::Array(items) => items.iter().any(secret),
            _ => false,
        }
    }
    if has_secret(&watch.arguments) {
        return Err(Error::invalid("Save credentials in the MCP connection before choosing an event."));
    }
    Ok(())
}

pub(super) fn resolve(ctx: &Ctx, db: &Connection, slot: &PollAt) -> Result<DueWatch> {
    let refuse = || Error::new(Code::NotAllowedNow, "Only a due routine can poll for MCP events.");
    if !matches!(
        &ctx.actor,
        Actor::Workflow { workflow_id, run_id, step: Some(step), .. }
            if workflow_id == &slot.id && run_id == &format!("check:{}", slot.id) && step == "check"
    ) {
        return Err(refuse());
    }
    let r = get(db, ctx.workspace()?, &slot.id)?;
    let now = ctx.k.now();
    if !matches!(r.state, RoutineState::Active | RoutineState::Failing)
        || r.next_at != Some(slot.at)
        || now < slot.at
        || r.body.ends_at.is_some_and(|end| now >= end)
    {
        return Err(refuse());
    }
    Ok(DueWatch { watch: r.body.event_watch().cloned().ok_or_else(refuse)?, anchor: r.anchor })
}

pub(super) async fn look(k: &Kernel, r: &Routine, watch: &McpEventWatch, slot: Ms) -> Result<Option<Batch>> {
    // A policy change blocks the standing watch. A one-time approval for
    // a tick that has already gone by cannot restart it.
    k.db().write_as("system:routines", |tx| check_access(k, tx, r, watch))?;
    let key = watch_key(watch)?;
    if let Some(saved) = k.vault().get(&progress_key(&r.id))? {
        let state: Progress = serde_json::from_str(saved.expose())?;
        if state.watch == key && k.now() < state.after {
            return Ok(None);
        }
    }
    let ctx = checker(k, &r.workspace_id, &r.id, &r.hands);
    let result = ctx.call(POLL, json!({"id":r.id,"at":slot})).await?;
    Ok(Some(serde_json::from_value(result)?))
}

fn check_access(k: &Kernel, tx: &Tx, r: &Routine, watch: &McpEventWatch) -> Result<String> {
    let ctx = checker(k, &r.workspace_id, &r.id, &r.hands);
    let access =
        k.ext::<EventAccess>().ok_or_else(|| Error::unavailable("MCP event checks are unavailable."))?;
    (access.0)(&ctx, tx, watch)
}

/// Bind prior IDs only after the owner's review and a fresh access check under
/// the writer lock. A different watch can never inherit a cursor or poll delay.
pub(crate) fn activate(k: &Kernel, tx: &Tx, r: &Routine) -> Result<()> {
    let Some(watch) = r.body.event_watch() else { return Ok(()) };
    let source = check_access(k, tx, r, watch)?;
    let vault = k.vault();
    let name = progress_key(&r.id);
    let Some(saved) = vault.get_in(tx, &name)? else { return Ok(()) };
    let previous: Progress = serde_json::from_str(saved.expose())?;
    let key = watch_key(watch)?;
    if previous.watch == key {
        return Ok(());
    }
    if previous.source.as_ref() != Some(&source) {
        chausar_kernel::vault::Vault::remove_named(tx, &name)?;
        return Ok(());
    }
    let progress = Progress {
        watch: key,
        source: Some(source),
        seen: previous.seen,
        checked_at: previous.checked_at,
        ..Default::default()
    };
    vault.put(tx, &name, &Secret::new(serde_json::to_string(&progress)?))
}

/// Returns only the new outside data. The reviewed selector, cursor and event
/// IDs never become part of the run's prompt.
pub(super) fn keep(k: &Kernel, tx: &Tx, r: &Routine, batch: Batch) -> Result<Value> {
    let watch = r.body.event_watch().ok_or_else(|| Error::internal("missing event check"))?;
    let source = check_access(k, tx, r, watch)?;
    let key = watch_key(watch)?;
    let vault = k.vault();
    let name = progress_key(&r.id);
    let mut progress = vault
        .get_in(tx, &name)?
        .map(|secret| serde_json::from_str::<Progress>(secret.expose()))
        .transpose()?
        // A save can reorder equivalent JSON fields without pausing. Only
        // the IDs survive here. The cursor and timing come from this poll.
        .filter(|state| state.watch == key || state.source.as_ref() == Some(&source))
        .unwrap_or_default();
    let mut events = vec![];
    for event in batch.events {
        if !progress.seen.contains(&event.key) {
            progress.seen.push(event.key);
            events.push(json!({ "timestamp": event.timestamp, "data": event.data }));
        }
    }
    // A one-minute routine can see far more than 256 IDs before the server's
    // two-day replay window closes. Include both endpoints of the window.
    const LIMIT: usize = (LOOKBACK_DAYS as usize * 24 * 60 + 1) * MAX_EVENTS;
    let drop = progress.seen.len().saturating_sub(LIMIT);
    progress.seen.drain(..drop);
    progress.watch = key;
    progress.source = Some(source);
    progress.cursor = batch.cursor;
    progress.consumed = batch.consumed;
    progress.checked_at = Some(tx.now);
    progress.after = tx.now.saturating_add(batch.delay);
    vault.put(tx, &name, &Secret::new(serde_json::to_string(&progress)?))?;

    if events.is_empty() {
        return Ok(Value::Null);
    }
    Ok(json!({"events":events, "gap":batch.gap}))
}

pub(super) fn missed() -> Error {
    Error::unavailable("Some MCP events may have been missed.")
        .recovery("Some events may be missing. Check the connected app for any work left to do.")
}
