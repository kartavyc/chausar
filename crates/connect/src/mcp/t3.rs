//! An MCP namespace can be reused after removal. Record the installation that
//! actually answered, inside the receipt, and check it on owner card actions.
use super::{Effect, McpServer, McpTool, Transport, Value, json, routing};
use chausar_kernel::{Result, tool_choice::changed};

const PIN: &str = "_chausarT3";
const READ: &str = "t3_thread_read";
const SEND: &str = "t3_thread_send";

fn revision(server: &McpServer) -> Option<String> {
    let Transport::Http { url, headers, legacy_sse: false } = &server.transport else { return None };
    if !server.available()
        || server.reconnect_epoch.is_some()
        || !(server.signed_in || headers.keys().any(|h| h.eq_ignore_ascii_case("authorization")))
    {
        return None;
    }
    let url = url::Url::parse(url).ok()?;
    if url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(crate::content_hash(&json!([server.workspace_id, server.id, server.event_epoch, url.as_str()])))
}

pub(super) fn record(server: &McpServer, tool: &McpTool, answer: &mut Value) {
    if matches!(tool.name.as_str(), "t3_thread_launch" | READ | SEND)
        && answer["structured"].is_object()
        && let Some(revision) = revision(server)
        && let Some(access) = &tool.access_id
    {
        answer["t3_origin"] = json!({"server_id":server.id, "access_id":access, "revision":revision});
    }
}

// The guard is a local precondition, never an argument on the MCP wire.
// Do not offer it to models or shadow a field declared by the provider.
pub(super) fn input_schema(mut tool: McpTool, owner: bool) -> Value {
    if owner
        && matches!(tool.name.as_str(), READ | SEND)
        && let Some(fields) = tool.input_schema.get_mut("properties").and_then(Value::as_object_mut)
        && fields.contains_key("threadId")
        && !fields.contains_key(PIN)
    {
        fields.insert(PIN.into(), json!({"type":"string"}));
    }
    tool.input_schema
}

pub(super) fn take(name: &str, args: &mut serde_json::Map<String, Value>) -> Option<Value> {
    match name.rsplit('.').next() {
        Some(READ | SEND) => args.remove(PIN),
        _ => None,
    }
}

pub(super) fn check(owner: bool, server: &McpServer, tool: &McpTool, pin: &Value) -> Result<()> {
    let safe = match tool.name.as_str() {
        READ => tool.classified && matches!(tool.effect, Effect::Read | Effect::Fetch),
        SEND => tool.effect == Effect::Send,
        _ => false,
    };
    let access = tool.access_id.as_deref().filter(|a| !a.is_empty()).ok_or_else(changed)?;
    let revision = revision(server).ok_or_else(changed)?;
    if !owner
        || !safe
        || tool.hint.as_deref() == Some("destructive")
        || tool.input_schema["properties"].get(PIN).is_some()
        || routing::parameters(server, &tool.input_schema, None)?.is_some()
        || pin.as_str() != Some(format!("{revision}:{access}").as_str())
    {
        return Err(changed());
    }
    Ok(())
}

// A status check needs no messages, prompts, links or file paths. Project
// after schema validation, before a delivery receipt can retain the reply.
pub(super) fn project(answer: &mut Value) {
    fn fields(mut value: Value, names: &[&str]) -> Option<Value> {
        let obj = value.as_object_mut()?;
        obj.retain(|name, _| names.contains(&name.as_str()));
        // Dropping just an invalid ID could turn a mismatch into an absent field.
        if obj.values().all(|v| {
            v.is_null()
                || v.is_u64()
                || v.as_str().is_some_and(|s| {
                    s.len() <= 128 && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                })
        }) {
            Some(value)
        } else {
            None
        }
    }
    fn limited(mut data: Value) -> Option<Value> {
        let thread = data.get_mut("thread").map(Value::take);
        let runs = data.get_mut("recentRuns").map(Value::take);
        let mut value = fields(data, &["threadId", "environmentId", "runId", "status"])?;
        if let Some(t) = thread {
            value["thread"] = fields(
                t,
                &["threadId", "environmentId", "latestRunId", "activeRunId", "status", "pendingRequestCount"],
            )?;
        }
        if let Some(runs) = runs {
            let Value::Array(list) = runs else { return None };
            if list.len() > 50 {
                return None;
            }
            let rows =
                list.into_iter().map(|run| fields(run, &["runId", "status"])).collect::<Option<Vec<_>>>()?;
            value["recentRuns"] = Value::Array(rows);
        }
        Some(value)
    }
    answer["text"] = json!("");
    answer["content"] = json!([]);
    answer["structured"] = limited(answer["structured"].take()).unwrap_or(Value::Null);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_discards_content_and_unrelated_structured_fields() {
        let mut answer = json!({"text":"private","content":["private"],"structured":{
            "thread":{"threadId":"a","title":"private","latestRunId":"r","activeRunId":null},
            "recentRuns":[{"runId":"r","status":"completed","detail":"private"}],
            "items":[{"message":"private"}],"t3_origin":"private"
        }});
        project(&mut answer);
        assert!(!answer.to_string().contains("private"));
        assert_eq!(answer["structured"]["thread"]["threadId"], "a");
        assert_eq!(answer["structured"]["recentRuns"][0]["status"], "completed");
        answer["structured"]["thread"]["environmentId"] = json!("not an id");
        project(&mut answer);
        assert!(answer["structured"].is_null());
    }

    #[test]
    fn card_pins_the_grant_and_classified_tool_without_forwarding_the_guard() {
        let mut server: McpServer = serde_json::from_value(json!({
            "id":"one", "workspace_id":"ws", "name":"studio", "title":"Studio",
            "transport":{"kind":"http","url":"https://studio.example.invalid/mcp","headers":{"Authorization":""}},
            "state":"ready", "tools":[], "enabled":true, "signed_in":false, "own_client":false,
            "origin":"owner","created_at":1,"updated_at":1
        })).unwrap();
        let mut tool: McpTool = serde_json::from_value(json!({
            "name":READ,"tool":"mcp.studio.t3_thread_read","description":"Status",
            "input_schema":{"type":"object","properties":{"threadId":{"type":"string"}}},
            "effect":"fetch", "classified":true, "access_id":"first"
        }))
        .unwrap();
        let mut answer = json!({"structured":{"t3_origin":"outside"}});
        record(&server, &tool, &mut answer);
        let origin = &answer["t3_origin"];
        assert_eq!(origin["server_id"], "one");
        assert!(!origin.to_string().contains("studio"));
        assert!(input_schema(tool.clone(), true)["properties"][PIN].is_object());
        assert!(input_schema(tool.clone(), false)["properties"][PIN].is_null());
        let mut args =
            json!({"threadId":"thread-1",(PIN):format!("{}:first",origin["revision"].as_str().unwrap())});
        assert!(take("mcp.studio.other", args.as_object_mut().unwrap()).is_none());
        let pin = take(&tool.tool, args.as_object_mut().unwrap()).unwrap();
        assert_eq!(args, json!({"threadId":"thread-1"}));
        check(true, &server, &tool, &pin).unwrap();
        assert!(check(false, &server, &tool, &pin).is_err());
        tool.classified = false;
        assert!(check(true, &server, &tool, &pin).is_err());
        tool.classified = true;
        tool.effect = Effect::Send;
        assert!(check(true, &server, &tool, &pin).is_err());
        tool.name = SEND.into();
        check(true, &server, &tool, &pin).unwrap();
        server.event_epoch += 1;
        assert!(check(true, &server, &tool, &pin).is_err());
        server.event_epoch -= 1;
        server.id = "replacement".into();
        assert!(check(true, &server, &tool, &pin).is_err());
        server.id = "one".into();
        tool.access_id = Some("second".into());
        assert!(check(true, &server, &tool, &pin).is_err());
    }
}
