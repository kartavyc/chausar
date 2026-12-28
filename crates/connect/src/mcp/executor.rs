//! The approval covers the original call. Only a separate owner request can
//! look up paths. Neither descriptions nor the peer's name grant permission.
use super::{
    Client, McpServer, McpTool, Transport, current_catalog, dispatch, email, get, hub, output_schema::Schema,
    result, routing,
};
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::shown::{Shown, input_in_words, mark};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, Op, Result, Setup, tool_choice::changed};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExecutorReview {
    id: String,
    seen: String,
}

#[derive(Serialize, JsonSchema)]
struct ExecutorDescription {
    path: String,
    description: Option<String>,
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Fetch, "mcp.executor_describe", "Look up Executor actions").ui_only().owner_only(),
        describe,
    );
}

// Apply the stricter review to the wire shape even if a gateway changes
// its advertised identity or the owner has hidden the metadata tool.
fn gateway(s: &McpServer, t: &McpTool) -> bool {
    let Transport::Http { url, .. } = &s.transport else { return false };
    t.name == "call"
        && t.input_schema["properties"].get("calls").is_some()
        && (url.trim_end_matches('/') == "https://mcp.executor.sh/mcp"
            || s.tools.iter().chain(&s.withheld).chain(&s.not_offered).any(|t| t.name == "describe"))
}

fn executor_peer(client: &Client) -> bool {
    client
        .peer_info()
        .is_some_and(|p| p.server_info.as_ref().is_some_and(|i| i.name.eq_ignore_ascii_case("executor")))
}

fn paths(input: &Value) -> Option<Vec<&str>> {
    if input.as_object()?.len() != 1 || !result::fits_json(input, 64 * 1024) {
        return None;
    }
    let calls = input.get("calls")?;
    let actions = calls.as_array().map_or_else(|| std::slice::from_ref(calls), Vec::as_slice);
    if !(1..=100).contains(&actions.len()) {
        return None;
    }
    actions
        .iter()
        .map(|item| {
            let path = item["path"].as_str()?;
            if item.as_object()?.len() != 2
                || !item["input"].is_object()
                || path.len() > 512
                || !path.starts_with("tools.")
                || path.split('.').any(|part| {
                    part.is_empty()
                        || !part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                })
            {
                return None;
            }
            Some(path)
        })
        .collect()
}

fn reader(s: &McpServer) -> Option<&McpTool> {
    s.tools.iter().find(|t| {
        t.name == "describe"
            && t.classified
            && matches!(t.effect, Effect::Read | Effect::Fetch)
            && t.hint.as_deref() != Some("destructive")
            && t.access_id.as_deref().is_some_and(|a| !a.is_empty())
    })
}

fn rows(db: &Connection, s: &McpServer, t: &McpTool, input: &Value) -> Result<Vec<Shown>> {
    if !s.available()
        || s.reconnect_epoch.is_some()
        || !gateway(s, t)
        || t.effect != Effect::Send
        || t.access_id.as_deref().is_none_or(str::is_empty)
        || !Schema::new(&t.input_schema).is_some_and(|schema| schema.accepts(input))
    {
        return Err(email::batch::invalid());
    }
    let paths = paths(input).ok_or_else(email::batch::invalid)?;
    let mut lines = vec![
        Shown::new("Server", &s.title),
        Shown { digest: Some(email::binding(db, s, t)?), ..Shown::new("MCP action", &t.name) },
    ];
    let digest = if let Some(tool) = reader(s) {
        Some(crate::content_hash(&json!([email::binding(db, s, tool)?, tool.output_schema])))
    } else {
        None
    };
    for path in paths {
        lines.push(Shown { digest: digest.clone(), ..Shown::new("Batch action", path) });
    }
    lines.extend(input_in_words(input));
    Ok(lines)
}

pub(super) fn review(ctx: &Ctx, s: &McpServer, t: &McpTool, input: &Value, facts: &mut Facts) -> bool {
    if !gateway(s, t) {
        return false;
    }
    facts.effect = Some(Effect::Admin);
    match ctx.read(|db| rows(db, s, t, input)) {
        Ok(lines) => facts.shown = lines,
        Err(error) => {
            facts.unread = Some(error);
            facts.shown = vec![Shown::new("MCP action", &t.name)];
        }
    }
    true
}

fn check(db: &Connection, s: &McpServer, req: &Approval) -> Result<()> {
    let tool = s.tools.iter().find(|t| t.tool == req.tool).ok_or_else(changed)?;
    let lines = rows(db, s, tool, &req.input)?;
    if req.workspace_id != s.workspace_id
        || req.effect != Effect::Admin
        || req.facts.bound.is_none()
        || req.facts.object_id != tool.access_id
        || lines.len() > req.facts.shown.len()
        || lines.iter().zip(&req.facts.shown).any(|(a, b)| {
            a.label != b.label || a.text != b.text || a.digest != b.digest || a.written != b.written
        })
    {
        return Err(changed());
    }
    Ok(())
}

// A queued SDK request must still match the approved wire arguments and
// installation at handoff, including when a workflow resumes after a wait.
pub(super) fn pending(
    ctx: &Ctx,
    s: &McpServer,
    t: &McpTool,
    args: &Map<String, Value>,
    client: &Client,
) -> Result<dispatch::Pending> {
    if t.name != "call" || !matches!(ctx.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
        return Ok(dispatch::Pending::new(ctx, s, t));
    }
    // A newly listed catalogue may have lost describe between the approved
    // job's check and this connection. Never downgrade that review to a plain call.
    if !gateway(s, t) {
        if ctx.agreed()?.is_some_and(|f| f.shown.iter().any(|r| !r.written && r.label == "Batch action")) {
            return Err(changed());
        }
        return Ok(dispatch::Pending::new(ctx, s, t));
    }
    if !executor_peer(client) {
        return Err(changed());
    }
    let id = ctx.approval().ok_or_else(changed)?.to_owned();
    let (ws, server, tool, input) =
        (s.workspace_id.clone(), s.id.clone(), t.tool.clone(), Value::Object(args.clone()));
    let guarded = ctx.clone().with_write_check(move |db| {
        let req = approval::get(db, &id)?;
        if req.state != ApprovalState::Approved || req.tool != tool || req.input != input {
            return Err(changed());
        }
        check(db, &get(db, &ws, &server)?, &req)
    });
    Ok(dispatch::Pending::new(&guarded, s, t))
}

fn pending_review(db: &Connection, ctx: &Ctx, review: &ExecutorReview) -> Result<(McpServer, Approval)> {
    let ws = ctx.workspace()?;
    let req = approval::get(db, &review.id)?;
    if req.workspace_id != ws
        || req.state != ApprovalState::Pending
        || req.expires_at <= ctx.k.now()
        || req.facts.bound.as_ref() != Some(&review.seen)
    {
        return Err(changed());
    }
    let id: String = db
        .query_row(
            "SELECT data->>'$.source_id' FROM events WHERE workspace_id=? AND entity_id=?
         AND topic='approvals' AND kind='created' AND data->>'$.source_id' IS NOT NULL",
            params![ws, review.id],
            |r| r.get(0),
        )
        .map_err(|_| changed())?;
    let server = get(db, ws, &id)?;
    check(db, &server, &req)?;
    Ok((server, req))
}

async fn describe(ctx: Ctx, review: ExecutorReview) -> Result<Vec<ExecutorDescription>> {
    if !ctx.is_host_owner() {
        return Err(Error::new(Code::Denied, "This piece of work may not use that tool."));
    }
    let (s, req) = ctx.read(|db| pending_review(db, &ctx, &review))?;
    let tool = reader(&s).ok_or_else(changed)?;
    if !matches!(s.transport, Transport::Http { legacy_sse: false, .. })
        || routing::parameters(&s, &tool.input_schema, None)?.is_some()
        || routing::parameters(
            &s,
            &s.tools.iter().find(|t| t.tool == req.tool).ok_or_else(changed)?.input_schema,
            None,
        )?
        .is_some()
    {
        return Err(changed());
    }
    let paths = paths(&req.input).ok_or_else(changed)?;
    let mut unique = vec![];
    for path in &paths {
        if !unique.contains(path) {
            unique.push(*path);
        }
    }
    let original = ctx.clone();
    let ctx = ctx.with_write_check(move |db| pending_review(db, &original, &review).map(|_| ()));
    let hub = hub(&ctx)?;
    let client = hub.mcp.client(&ctx, &s).await?;
    if !executor_peer(&client) {
        return Err(changed());
    }
    current_catalog(&ctx, &hub, &s, &client).await?;
    let version = client.service().watch.version();
    let schema = result::schema(tool)?;
    let input_schema = Schema::new(&tool.input_schema).ok_or_else(changed)?;
    let key = super::sessions::Key::new(&ctx.actor, &s);
    // Metadata cannot solicit another form or collect values from the owner.
    let _metadata = client.service().other();
    let mut found = BTreeMap::new();
    for group in unique.chunks(20) {
        ctx.before_acting()?;
        let input = json!({"paths":group});
        if !input_schema.accepts(&input) {
            return Err(changed());
        }
        let Value::Object(args) = input else { return Err(changed()) };
        let request = CallToolRequestParams::new("describe").with_arguments(args);
        let pending = dispatch::Pending::new(&ctx, &s, tool);
        let response = routing::call(&client, &ctx, &s, tool, request, None, &pending).await;
        if let Some(error) = pending.rejection() {
            return Err(error);
        }
        let reply = response.map_err(|_| changed())?;
        result::check(&reply, schema.as_ref())?;
        found.extend(parse(reply, group).ok_or_else(email::batch::invalid)?);
        let same_client = hub
            .mcp
            .running
            .lock()
            .await
            .get(&key)
            .is_some_and(|r| Arc::ptr_eq(&client, &r.client) && r.listed == Some(version));
        if !same_client || version != client.service().watch.version() || ctx.cancel.is_cancelled() {
            return Err(changed());
        }
        ctx.before_acting()?;
    }
    Ok(paths
        .into_iter()
        .map(|path| ExecutorDescription { path: path.to_owned(), description: found[path].clone() })
        .collect())
}

fn parse(reply: CallToolResult, group: &[&str]) -> Option<BTreeMap<String, Option<String>>> {
    if reply.is_error == Some(true) {
        return None;
    }
    let value = if let Some(value) = reply.structured_content {
        value
    } else {
        let [part] = reply.content.as_slice() else { return None };
        let text = &part.as_text()?.text;
        if text.len() > 96 * 1024 {
            return None;
        }
        serde_json::from_str(text).ok()?
    };
    if !result::safe_structured(&value) || !value["missing"].as_array()?.is_empty() {
        return None;
    }
    let items = value["items"].as_array()?;
    if items.len() != group.len() {
        return None;
    }
    let mut found = BTreeMap::new();
    for item in items {
        let path = item["path"].as_str()?;
        let description = match item.get("description") {
            None => None,
            Some(value) => {
                let text = value.as_str()?;
                if text.trim().is_empty()
                    || text.len() > 1024
                    || text.chars().any(char::is_control)
                    || mark(text).is_some()
                {
                    return None;
                }
                Some(text.to_owned())
            }
        };
        if !group.contains(&path) || found.insert(path.to_owned(), description).is_some() {
            return None;
        }
    }
    Some(found)
}
