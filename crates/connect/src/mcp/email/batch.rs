//! A Composio call has one receipt and one decision. Inspect the supported
//! outgoing actions locally, without ever resolving or invoking a child tool.
use super::{BATCH, McpServer, McpTool, SEND, addresses, binding};
use crate::mcp::{output_schema::Schema, result::fits_json, slug};
use chausar_kernel::policy::{self, Autonomy, Question, Rule};
use chausar_kernel::shown::{Shown, input_in_words, mark};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, Result, rusqlite::Connection};
use serde_json::{Map, Value, json};

const OUTLOOK: &str = "OUTLOOK_SEND_EMAIL";
const SLACK: &str = "SLACK_SEND_MESSAGE";
const POST: &str = "TWITTER_CREATION_OF_A_POST";
const MAX_ACTIONS: usize = 12;
const MAX_BYTES: usize = 64 * 1024;

pub(in crate::mcp) fn invalid() -> Error {
    Error::invalid("Chausar cannot check every action in this batch.")
        .recovery("Request smaller batches or use the individual tools.")
}

fn denied() -> Error {
    Error::new(Code::Denied, "This piece of work may not use that tool.")
}

struct Action<'a> {
    name: &'a str,
    rows: Vec<Shown>,
    recipients: Vec<String>,
}

fn identifier(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        !s.is_empty() && s.len() <= 256 && !s.contains(char::is_whitespace) && mark(s).is_none()
    })
}

fn action(item: &Value) -> Option<Action<'_>> {
    let name = item["tool_slug"].as_str()?;
    let args = item["arguments"].as_object()?;
    if item.as_object()?.len() != 2 {
        return None;
    }
    let mut rows = vec![];
    let mut recipients = vec![];
    let mut rest = args.clone();
    let body = match name {
        SEND | OUTLOOK => {
            let alias = if name == SEND { "recipient_email" } else { "to_email" };
            let to = if args.contains_key(alias) { alias } else { "to" };
            for (key, label) in [(to, "To"), ("cc", "Cc"), ("bcc", "Bcc")] {
                if key != to && args.get(key).is_none_or(|v| v.as_array().is_some_and(Vec::is_empty)) {
                    continue;
                }
                let value = rest.remove(key)?;
                let list = value.as_array().map_or_else(|| std::slice::from_ref(&value), Vec::as_slice);
                if recipients.len() + list.len() > 50 {
                    return None;
                }
                rows.push(Shown::new(label, addresses(&value)?));
                for address in list {
                    recipients.push(address.as_str()?.to_owned());
                }
            }
            if let Some(value) = rest.remove("subject") {
                let subject = value.as_str()?;
                if subject.contains(char::is_control) {
                    return None;
                }
                rows.push(Shown::new("Subject", subject));
            }
            "body"
        }
        SLACK => {
            let channel = rest.remove("channel")?;
            if !identifier(&channel) || channel.as_str()?.contains([',', ';']) {
                return None;
            }
            recipients.push(channel.as_str()?.to_owned());
            rows.push(Shown::new("Chat channel", channel.as_str()?));
            "text"
        }
        POST => "text",
        _ => return None,
    };
    let value = rest.remove(body)?;
    let text = value.as_str()?;
    if text.trim().is_empty()
        || !rest.iter().all(|(key, v)| match (name, key.as_str()) {
            (SEND | OUTLOOK, "cc" | "bcc") | (OUTLOOK, "attachments") => {
                v.as_array().is_some_and(Vec::is_empty)
            }
            (SEND | OUTLOOK, "is_html") => v == false,
            (SEND | OUTLOOK, "user_id") => v == "me",
            (SEND, "thread_id") | (SLACK, "thread_ts") | (POST, "reply_in_reply_to_tweet_id") => {
                identifier(v)
            }
            _ => false,
        })
    {
        return None;
    }
    rows.push(Shown::new("Message", text));
    rows.extend(options(rest));
    Some(Action { name, rows, recipients })
}

fn options(mut fields: Map<String, Value>) -> Vec<Shown> {
    if let Some(session) = fields.get_mut("session_id") {
        *session = json!("[redacted]");
    }
    // Keep empty lists and literal booleans unambiguous.
    for v in fields.values_mut() {
        if !v.is_string() {
            *v = Value::String(v.to_string());
        }
    }
    input_in_words(&Value::Object(fields))
}

fn parse(input: &Value) -> Option<(Vec<Shown>, Vec<Action<'_>>)> {
    let tools = input["tools"].as_array()?;
    if !(1..=MAX_ACTIONS).contains(&tools.len()) || !fits_json(input, MAX_BYTES) {
        return None;
    }
    let mut rest = Map::new();
    for (key, v) in input.as_object()? {
        match key.as_str() {
            "tools" => continue,
            "session_id" if identifier(v) => (),
            "sync_response_to_workbench" if v.is_boolean() => (),
            "current_step" | "current_step_metric" | "thought" if v.is_string() => (),
            _ => return None,
        }
        rest.insert(key.clone(), v.clone());
    }
    Some((options(rest), tools.iter().map(action).collect::<Option<_>>()?))
}

// Proposed destinations can block an action. They never establish an account
// or authorize this call via a standing recipient grant.
pub(in crate::mcp) fn inspect(
    ctx: &Ctx,
    db: &Connection,
    server: &McpServer,
    tool: &McpTool,
    input: &Value,
    authors: &[String],
) -> Result<Vec<Shown>> {
    if !server.available()
        || tool.name != BATCH
        || tool.effect != Effect::Send
        || tool.hint.is_some()
        || tool.access_id.as_deref().is_none_or(str::is_empty)
    {
        return Err(invalid());
    }
    let (options, actions) = parse(input).ok_or_else(invalid)?;
    if !Schema::new(&tool.input_schema).is_some_and(|s| s.accepts(input)) {
        return Err(invalid());
    }
    let mut rows = vec![
        Shown::new("Server", &server.title),
        Shown { digest: Some(binding(db, server, tool)?), ..Shown::new("MCP action", BATCH) },
    ];
    rows.extend(options);
    for action in actions {
        let canonical = format!("mcp.{}.{}", server.name, slug(action.name));
        let nested = server.tools.iter().find(|t| t.name == action.name);
        server.ensure_chosen(&canonical)?;
        if server.tools.iter().any(|t| t.tool == canonical && t.name != action.name)
            || server.withheld.iter().chain(&server.not_offered).any(|t| t.name == action.name)
            || nested.is_none() && (server.selection.is_some() || server.offered.is_some())
        {
            return Err(denied());
        }
        let target = nested.map_or(canonical.as_str(), |t| t.tool.as_str());
        if ctx.actor.reach().and_then(|r| r.tools.as_ref()).is_some_and(|tools| {
            !tools.iter().any(|p| {
                p == "*"
                    || p == target
                    || p.strip_suffix(".*").is_some_and(|prefix| {
                        target.strip_prefix(prefix).is_some_and(|tail| tail.starts_with('.'))
                    })
            })
        }) {
            return Err(denied());
        }
        let effect = if action.name == POST { Effect::Publish } else { Effect::Send };
        let mut facts = Facts {
            connector: Some("mcp".into()),
            recipients: action.recipients,
            object_id: tool.access_id.clone(),
            ..Default::default()
        };
        if let Some(t) = nested {
            if (t.effect != Effect::Send && t.effect != effect) || t.hint.is_some() {
                return Err(invalid());
            }
            facts.object_ids.push(t.access_id.clone().filter(|id| !id.is_empty()).ok_or_else(invalid)?);
        }
        if matches!(ctx.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
            // A wrapper denial still applies to a single Bcc. Check the provider
            // name and the workspace tool identity even without a standalone tool.
            let mut check = |name: &str, effect| -> Result<()> {
                facts.effect = Some(effect);
                let q = Question {
                    workspace_id: &server.workspace_id,
                    agent_id: ctx.actor.agent_id(),
                    workflow_id: ctx.actor.workflow_id(),
                    authors,
                    tool: name,
                    usual: effect,
                    effect,
                    facts: &facts,
                    autonomy: Autonomy::Suggest,
                    timezone: "UTC",
                };
                let d = policy::recheck(db, ctx.k.now(), &q)?;
                if d.rule == Rule::Deny {
                    return Err(Error::new(Code::Denied, d.because));
                }
                Ok(())
            };
            for name in [tool.tool.as_str(), target, action.name] {
                check(name, Effect::Send)?;
                if effect == Effect::Publish {
                    check(name, effect)?;
                }
            }
        }
        rows.push(Shown {
            digest: nested.map(|t| binding(db, server, t)).transpose()?,
            ..Shown::new("Batch action", action.name)
        });
        rows.extend(action.rows);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests;
