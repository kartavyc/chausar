//! A recurring read cannot launch a program, follow a legacy session URL or
//! route fields to extra headers. Discovery and classification stay explicit.
use super::*;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::tool_choice::{MemoryProviderSearch, MemoryProviderSource, RecallTools};

pub(super) struct Providers;

fn source(server: &McpServer, tool: &McpTool) -> Option<MemoryProviderSource> {
    let scope = match tool.name.as_str() {
        "recall" => "bank_id",
        "search_memories" => "user_id",
        _ => return None,
    };
    let Transport::Http { url, legacy_sse: false, .. } = &server.transport else { return None };
    let parsed = url::Url::parse(url).ok()?;
    if parsed.scheme() != "https"
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || routing::parameters(server, &tool.input_schema, None).ok()?.is_some()
    {
        return None;
    }
    let search = lookup_for(server, tool, "query", "scope")?;
    search.check(server, tool).ok()?;
    let revision = crate::content_hash(&json!([
        server.workspace_id,
        server.id,
        server.event_epoch,
        server.title,
        url,
        server.selection.as_ref().map(|s| &s.version),
        tool.access_id,
        tool.definition,
        tool.tool,
        tool.effect
    ]));
    Some(MemoryProviderSource {
        revision,
        title: server.title.clone(),
        address: url.clone(),
        tool: tool.tool.clone(),
        scope: scope.into(),
        access_id: search.access_id,
        effect: tool.effect,
    })
}

fn lookup_for(server: &McpServer, tool: &McpTool, query: &str, scope: &str) -> Option<MemoryLookup> {
    Some(MemoryLookup {
        server_id: server.id.clone(),
        access_id: tool.access_id.clone()?,
        tool: tool.tool.clone(),
        query: query.to_owned(),
        bank_id: (tool.name == "recall").then(|| scope.to_owned()),
        user_id: (tool.name == "search_memories").then(|| scope.to_owned()),
    })
}

#[async_trait::async_trait]
impl RecallTools for Providers {
    fn sources(&self, db: &Connection, ws: &str) -> Result<Vec<MemoryProviderSource>> {
        Ok(list(db, ws)?.iter().flat_map(|s| s.tools.iter().filter_map(move |t| source(s, t))).collect())
    }

    async fn search(&self, ctx: &Ctx, search: &MemoryProviderSearch) -> Result<Value> {
        if !matches!(ctx.actor, Actor::Agent { .. }) || ctx.approval().is_some() {
            return Err(changed());
        }
        let i = ctx.read(|db| {
            for s in list(db, ctx.workspace()?)? {
                for t in &s.tools {
                    if source(&s, t).is_some_and(|v| v.revision == search.source) {
                        let i = lookup_for(&s, t, &search.query, &search.scope_id).ok_or_else(changed)?;
                        i.check(&s, t)?;
                        return Ok(i);
                    }
                }
            }
            Err(changed())
        })?;
        ctx.before_acting()?;
        let hub = hub(ctx)?;
        let result = call_bound(ctx, &hub, &i.tool, i.input(), Some(&i)).await?;
        ctx.before_acting()?;
        Ok(json!({"untrusted":true,"structured":result["structured"],"text":result["text"]}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_scoped_classified_searches_are_offered_and_reauthorization_changes_the_binding() {
        let mut server: McpServer = serde_json::from_value(json!({
            "id":"notes", "workspace_id":"ws", "name":"studio", "title":"Studio",
            "transport":{"kind":"http","url":"https://tools.example.invalid/mcp"},
            "state":"ready", "tools":[], "enabled":true, "signed_in":false, "own_client":false,
            "origin":"owner","created_at":1,"updated_at":1
        }))
        .unwrap();
        for (name, scope) in [("recall", "bank_id"), ("search_memories", "user_id")] {
            let mut tool: McpTool = serde_json::from_value(json!({
                "name":name, "tool":format!("mcp.studio.{name}"), "description":"Look up",
                "input_schema":{"type":"object","properties":{"query":{"type":"string"},(scope):{"type":"string"}}},
                "effect":"fetch", "classified":true, "access_id":"first"
            })).unwrap();
            let pin = source(&server, &tool).unwrap();
            assert_eq!(pin.scope, scope);
            let lookup = lookup_for(&server, &tool, "Hours", "north").unwrap();
            assert_eq!(lookup.input(), json!({"query":"Hours",(scope):"north"}));
            server.event_epoch += 1;
            assert_ne!(source(&server, &tool).unwrap().revision, pin.revision);
            server.enabled = false;
            assert!(source(&server, &tool).is_none());
            server.enabled = true;
            tool.classified = false;
            assert!(source(&server, &tool).is_none());
            tool.classified = true;
            tool.effect = Effect::Write;
            assert!(source(&server, &tool).is_none());
            tool.effect = Effect::Read;
            tool.input_schema["properties"][scope] = Value::Null;
            assert!(source(&server, &tool).is_none());
        }
    }
}
