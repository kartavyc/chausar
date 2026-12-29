//! Discover pollable event types on an owner-configured MCP HTTP connection.

#[cfg(test)]
mod review_tests;
mod wire;

use super::{McpServer, Transport, get, list, routing};
use chausar_kernel::mcp_events::{
    self, Batch, DueWatch, Event, EventAccess, EventDestination, LOOKBACK_DAYS, MAX_EVENTS, McpEventWatch,
    POLL, PollAt, Progress, ResolveWatch,
};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, ById, Code, Ctx, DAY, Effect, Empty, Error, Facts, Op, Result, Setup, Tx};
use reqwest::header::HeaderMap;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MAX_POLL_PAGES: usize = 4;
const MAX_EVENT_BYTES: usize = 12 * 1024;

#[derive(Debug, Clone, Serialize, JsonSchema)]
struct EventServer {
    id: String,
    title: String,
    address: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
struct EventType {
    name: String,
    title: Option<String>,
    input_schema: Value,
    connection: String,
    definition: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Descriptor {
    name: String,
    title: Option<String>,
    input_schema: Value,
    delivery: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    result_type: String,
    events: Vec<Descriptor>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reply {
    result_type: String,
    events: Vec<WireEvent>,
    cursor: Option<String>,
    #[serde(default)]
    truncated: bool,
    has_more: bool,
    next_poll_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireEvent {
    event_id: String,
    name: String,
    timestamp: String,
    data: Value,
}

fn invalid_reply() -> Error {
    Error::unavailable("The MCP server returned an invalid event response.")
}

fn stale_cursor() -> Error {
    Error::conflict("The MCP server could not continue from the last check.")
        .recovery("Check the connected app for missed events before resuming this routine.")
}

fn valid_cursor(value: &str) -> bool {
    value.len() <= 8192 && !value.trim().is_empty() && !value.chars().any(char::is_control)
}

fn server_changed() -> Error {
    Error::conflict("MCP event access changed. Choose the event again before switching on.")
}

fn address(s: &McpServer) -> Result<&str> {
    s.ensure_policy()?;
    if let Transport::Http { url, legacy_sse: false, .. } = &s.transport
        && s.enabled
        && s.asking.is_none()
        && s.offered.is_none()
        && (s.account_of.is_none() || s.signed_in || s.account_key())
    {
        super::check_transport(&s.transport)?;
        return Ok(url);
    }
    // Offers grant specific tools and do not grant access to events.
    Err(server_changed())
}

fn epoch(db: &Connection, s: &McpServer) -> Result<String> {
    let url = address(s)?;
    let revision: i64 =
        db.query_row("SELECT event_epoch FROM mcp_servers WHERE id=?", [&s.id], |r| r.get(0))?;
    Ok(crate::content_hash(&json!([s.id, revision, url])))
}

fn current(db: &Connection, ws: &str, id: &str, agreed: &str) -> Result<McpServer> {
    let s = get(db, ws, id)?;
    if epoch(db, &s)? != agreed {
        return Err(server_changed());
    }
    Ok(s)
}

fn scope(s: &McpServer, watch: &McpEventWatch) -> Facts {
    Facts {
        connector: Some("mcp".into()),
        account: Some(s.id.clone()),
        object_id: Some(s.id.clone()),
        place: address(s).ok().map(str::to_owned),
        content: mcp_events::watch_key(watch).ok(),
        summary: Some(format!("Read MCP events from {}.", s.title)),
        ..Default::default()
    }
}

fn access(ctx: &Ctx, tx: &Tx, watch: &McpEventWatch) -> Result<McpServer> {
    let s = current(tx, ctx.workspace()?, &watch.server_id, &watch.connection)?;
    mcp_events::permit(ctx, tx, &scope(&s, watch))?;
    Ok(s)
}

// An epoch also changes on a simple off/on cycle. Do not use it as the
// identity of an event stream, or trust the installation ID alone after
// changing accounts. A token refresh retains the grant that owns the stream.
fn source(ctx: &Ctx, tx: &Tx, watch: &McpEventWatch) -> Result<String> {
    let s = access(ctx, tx, watch)?;
    let Transport::Http { url, headers, .. } = &s.transport else {
        return Err(server_changed());
    };
    let vault = ctx.k.vault();
    let revision = |suffix: &str| vault.revision_in(tx, &format!("mcp:{}:{suffix}", s.id));
    let mut fields = BTreeMap::new();
    for name in headers.keys() {
        fields.insert(name, revision(&format!("header:{name}"))?);
    }
    let token =
        if s.signed_in { crate::mcp_oauth::event_grant::source(ctx, tx, &s.id)? } else { revision("token")? };
    let mut identity = json!([
        s.workspace_id,
        s.id,
        s.account_of,
        s.name,
        url,
        s.signed_in,
        token,
        fields,
        watch.name,
        watch.arguments
    ]);
    // Reordering fields in a selector does not select a different stream.
    identity.sort_all_objects();
    Ok(crate::content_hash(&identity))
}

async fn types(
    wire: &wire::Wire<'_>,
    server: &McpServer,
    before: impl Fn() -> Result<()>,
) -> Result<BTreeMap<String, Descriptor>> {
    let capabilities = wire.send("server/discover", json!({}), HeaderMap::new(), &before).await?;
    let supported = capabilities["capabilities"]["extensions"][wire::EXTENSION].is_object();
    let mut found = BTreeMap::new();
    if !supported {
        return Ok(found);
    }
    let mut names = std::collections::BTreeSet::new();
    let mut cursors = std::collections::BTreeSet::new();
    let mut cursor = None;
    for _ in 0..10 {
        let params = cursor.as_ref().map_or_else(|| json!({}), |c| json!({"cursor":c}));
        let raw = wire.send("events/list", params, HeaderMap::new(), &before).await?;
        let page: Page = serde_json::from_value(raw).map_err(|_| invalid_reply())?;
        if page.result_type != "complete"
            || page.events.len() > 200
            || page.next_cursor.as_ref().is_some_and(|c| !valid_cursor(c) || !cursors.insert(c.clone()))
        {
            return Err(invalid_reply());
        }
        for item in page.events {
            if item.name.is_empty()
                || item.name.len() > 256
                || item.name.chars().any(char::is_control)
                || item.title.as_ref().is_some_and(|t| t.len() > 256)
                || !names.insert(item.name.clone())
                || item.delivery.is_empty()
                || !item.input_schema.is_object()
                || item.input_schema.get("properties").is_some_and(|v| !v.is_object())
                || required(&item.input_schema).is_none()
            {
                return Err(invalid_reply());
            }
            if item.delivery.iter().any(|m| m == "poll")
                && routing::offered(server, Some(&item.input_schema))
                && super::result::fits_json(&item.input_schema, 16 * 1024)
                && wire.clean(json!(item.name)) == item.name
            {
                found.insert(item.name.clone(), item);
                // Bound the assembled catalog as well as individual pages.
                if found.len() > 200 {
                    return Err(invalid_reply());
                }
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(found);
        }
    }
    Err(Error::unavailable("The MCP server returned too many event pages."))
}

fn required(schema: &Value) -> Option<Vec<&str>> {
    match schema.get("required") {
        Some(v) => v.as_array()?.iter().map(Value::as_str).collect(),
        None => Some(vec![]),
    }
}

fn definition(item: &Descriptor) -> String {
    crate::content_hash(&json!([item.name, item.input_schema]))
}

fn watched(ctx: &Ctx, db: &Connection, at: &PollAt) -> Result<DueWatch> {
    let resolve = ctx.k.ext::<ResolveWatch>().ok_or_else(server_changed)?;
    (resolve.0)(ctx, db, at)
}

fn selection(ctx: &Ctx, at: &PollAt) -> Result<(DueWatch, McpServer)> {
    let ws = ctx.workspace()?;
    ctx.read(|db| {
        let due = watched(ctx, db, at)?;
        let server = current(db, ws, &due.watch.server_id, &due.watch.connection)?;
        Ok((due, server))
    })
}

async fn poll_review(ctx: Ctx, input: Value) -> Result<Vec<Shown>> {
    let at: PollAt = chausar_kernel::op::parse(input)?;
    let (DueWatch { watch, .. }, server) = selection(&ctx, &at)?;
    let note = "Note";
    // Display the configured selector. The cursor, saved headers and results are never read here.
    let arguments = wire::redact(Value::Object(watch.arguments), &[]);
    Ok(vec![
        Shown::new("MCP connection", format!("{} ({})", server.title, address(&server)?)),
        Shown::new("MCP event", &watch.name),
        Shown::new("Scheduled routine", &at.id),
        Shown::new("MCP event arguments", serde_json::to_string_pretty(&arguments)?),
        Shown::new(
            note,
            format!(
                "Read up to {MAX_EVENTS} events from the last {LOOKBACK_DAYS} days for this scheduled check."
            ),
        ),
    ])
}

async fn poll(ctx: Ctx, at: PollAt) -> Result<Value> {
    let (due, server) = selection(&ctx, &at)?;
    let watch = &due.watch;
    let key = mcp_events::watch_key(watch)?;
    let state = ctx
        .k
        .vault()
        .get(&mcp_events::progress_key(&at.id))?
        .map(|secret| serde_json::from_str::<Progress>(secret.expose()))
        .transpose()?
        .filter(|state| state.watch == key)
        .unwrap_or_default();

    let before = || {
        ctx.write(|tx| {
            if watched(&ctx, tx, &at)? != due {
                return Err(server_changed());
            }
            access(&ctx, tx, watch).map(drop)
        })
    };
    before()?;
    let wire = wire::Wire::new(&ctx, &server, &watch.connection).await?;
    let reviewed = |mut found: BTreeMap<String, Descriptor>| {
        found
            .remove(&watch.name)
            .filter(|item| definition(item) == watch.definition)
            .ok_or_else(server_changed)
    };
    let item = reviewed(types(&wire, &server, before).await?)?;
    if required(&item.input_schema)
        .is_none_or(|keys| keys.iter().any(|key| !watch.arguments.contains_key(*key)))
    {
        return Err(Error::invalid("Fill in the required MCP event arguments."));
    }
    let headers = routing::parameters(&server, &item.input_schema, Some(&watch.arguments))?
        .map_or_else(HeaderMap::new, |p| p.headers().collect());
    let since = ctx.k.now().saturating_sub(LOOKBACK_DAYS * DAY);
    let mut batch = Batch {
        gap: state.checked_at.or((state.after > 0).then_some(state.after)).unwrap_or(due.anchor) < since,
        cursor: state.cursor,
        consumed: state.consumed,
        events: vec![],
        delay: 0,
    };
    if batch.cursor.as_ref().is_some_and(|c| !valid_cursor(c)) {
        return Err(stale_cursor());
    }
    // One scheduled read has one review limit, even if the server sends short
    // pages. Stop at a complete page and resume there on the next due tick.
    let mut remaining = MAX_EVENTS;
    for _ in 0..MAX_POLL_PAGES {
        let result = wire
            .send(
                "events/poll",
                json!({
                    "name": watch.name, "arguments": watch.arguments, "cursor": batch.cursor,
                    "maxEvents": remaining, "maxAgeMs": LOOKBACK_DAYS * DAY,
                }),
                headers.clone(),
                before,
            )
            .await?;
        let reply: Reply = serde_json::from_value(result).map_err(|_| invalid_reply())?;
        if reply.result_type != "complete" || reply.events.len() > remaining {
            return Err(invalid_reply());
        }
        advance(&mut batch, &reply)?;
        batch.gap |= reply.truncated;
        remaining -= reply.events.len();
        for event in reply.events {
            let time = chrono::DateTime::parse_from_rfc3339(&event.timestamp).map_err(|_| invalid_reply())?;
            if event.name != watch.name || event.event_id.trim().is_empty() || event.event_id.len() > 2048 {
                return Err(invalid_reply());
            }
            if time.timestamp_millis() < since {
                batch.gap = true;
                continue;
            }
            let data = wire.clean(event.data);
            if !super::result::fits_json(&data, MAX_EVENT_BYTES) {
                return Err(Error::unavailable("The MCP event payload is too large."));
            }
            batch.events.push(Event {
                key: crate::content_hash(&json!(event.event_id)),
                timestamp: time.to_rfc3339(),
                data,
            });
        }
        // A changed schema or withdrawn grant invalidates the entire read,
        // including pages already in memory. No partial cursor is committed.
        reviewed(types(&wire, &server, before).await?)?;
        if !reply.has_more {
            batch.delay = reply.next_poll_ms.unwrap_or(0).min(DAY as u64) as i64;
            break;
        }
        if remaining == 0 {
            break;
        }
    }
    Ok(serde_json::to_value(batch)?)
}

fn advance(batch: &mut Batch, reply: &Reply) -> Result<()> {
    let idle = !reply.has_more && reply.events.is_empty();
    let Some(next) = &reply.cursor else {
        return if idle && batch.cursor.is_none() { Ok(()) } else { Err(stale_cursor()) };
    };
    if !valid_cursor(next) {
        return Err(stale_cursor());
    }
    if Some(next) == batch.cursor.as_ref() {
        return if idle { Ok(()) } else { Err(stale_cursor()) };
    }
    if batch.consumed.contains(&crate::content_hash(&json!(next))) {
        return Err(stale_cursor());
    }
    if let Some(previous) = batch.cursor.replace(next.clone()) {
        batch.consumed.push(crate::content_hash(&json!(previous)));
        let drop = batch.consumed.len().saturating_sub(32);
        batch.consumed.drain(..drop);
    }
    Ok(())
}

fn owner(ctx: &Ctx) -> Result<()> {
    if matches!(ctx.actor, Actor::Owner | Actor::Person { role: chausar_kernel::Role::Owner, .. }) {
        Ok(())
    } else {
        Err(Error::new(Code::Denied, "Only the owner can discover MCP routine events."))
    }
}

pub(super) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(EventAccess(source)));
    s.provide(std::sync::Arc::new(EventDestination(|db, ws, watch| {
        let s = get(db, ws, &watch.server_id)?;
        Ok(format!("{} ({})", s.title, address(&s)?))
    })));
    s.ops.add(
        Op::read("mcp.event_servers", "List connections for MCP events").ui_only(),
        |ctx: Ctx, _: Empty| async move {
            owner(&ctx)?;
            ctx.read(|db| {
                Ok(list(db, ctx.workspace()?)?
                    .into_iter()
                    .filter_map(|s| {
                        let address = address(&s).ok()?.to_owned();
                        Some(EventServer { id: s.id, title: s.title, address })
                    })
                    .collect::<Vec<_>>())
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "mcp.event_types", "Discover pollable MCP events").ui_only().timeout(20),
        |ctx: Ctx, i: ById| async move {
            owner(&ctx)?;
            let (server, connection) = ctx.read(|db| {
                let s = get(db, ctx.workspace()?, &i.id)?;
                let revision = epoch(db, &s)?;
                Ok((s, revision))
            })?;
            let wire = wire::Wire::new(&ctx, &server, &connection).await?;
            Ok(types(&wire, &server, || Ok(()))
                .await?
                .into_values()
                .map(|item| EventType {
                    definition: definition(&item),
                    title: item.title.as_ref().and_then(|t| wire.clean(json!(t)).as_str().map(str::to_owned)),
                    name: item.name,
                    input_schema: wire.clean(item.input_schema),
                    connection: connection.clone(),
                })
                .collect::<Vec<_>>())
        },
    );
    s.ops.add(
        Op::new(Effect::Fetch, POLL, "Read events for a due routine")
            .timeout(20)
            .facts_in(|ctx, v| async move {
                let facts = || {
                    let at: PollAt = chausar_kernel::op::parse(v)?;
                    let (DueWatch { watch, .. }, server) = selection(&ctx, &at)?;
                    Ok(scope(&server, &watch))
                };
                facts().unwrap_or_else(|e| Facts { unread: Some(e), ..Default::default() })
            })
            .shows_or(poll_review),
        poll,
    );
}
