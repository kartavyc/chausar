//! Owner-defined searches. No chat, instructions or agent identifier
//! is sent to an outside memory service. Nothing is imported by this call.
mod provider;

use super::*;
use chausar_kernel::Actor;

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MemoryLookup {
    server_id: String,
    access_id: String,
    tool: String,
    query: String,
    bank_id: Option<String>,
    user_id: Option<String>,
}

fn changed() -> Error {
    Error::new(Code::Conflict, "This memory search is no longer available.")
        .recovery("Check the account and its search permissions in Connections.")
}

impl MemoryLookup {
    fn input(&self) -> Value {
        let mut args = json!({ "query": self.query });
        if let Some(id) = &self.bank_id {
            args["bank_id"] = json!(id);
        }
        if let Some(id) = &self.user_id {
            args["user_id"] = json!(id);
        }
        args
    }

    pub(super) fn check(&self, server: &McpServer, tool: &McpTool) -> Result<()> {
        if !server.available()
            || server.id != self.server_id
            || self.access_id.is_empty()
            || tool.access_id.as_ref() != Some(&self.access_id)
            || tool.tool != self.tool
            || !tool.classified
            || !matches!(tool.effect, Effect::Fetch | Effect::Read)
            || tool.hint.as_deref() == Some("destructive")
            || !matches!(tool.name.as_str(), "recall" | "search_memories")
            || (self.bank_id.is_some() && tool.name != "recall")
            || (self.user_id.is_some() && tool.name != "search_memories")
        {
            return Err(changed());
        }
        let args = self.input();
        let schema = &tool.input_schema;
        for key in ["query", "user_id", "bank_id"] {
            if let Some(value) = args.get(key) {
                let field = &schema["properties"][key];
                let text = value.as_str().unwrap_or_default();
                let is_string = |v: &Value| v["type"] == "string";
                if !(is_string(field) || field["anyOf"].as_array().is_some_and(|a| a.iter().any(is_string)))
                    || text.trim().is_empty()
                    || text.trim() != text
                    || text.chars().any(char::is_control)
                    || text.chars().count() > if key == "query" { 500 } else { 128 }
                {
                    return Err(Error::invalid("Check the search words and account details."));
                }
            }
        }
        if schema.get("required").is_some_and(|v| {
            v.as_array()
                .is_none_or(|a| a.iter().any(|key| key.as_str().is_none_or(|k| args.get(k).is_none())))
        }) {
            return Err(Error::invalid("This account needs more information to search."));
        }
        Ok(())
    }
}

async fn lookup(ctx: Ctx, i: MemoryLookup) -> Result<Value> {
    if ctx.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can search another memory service."));
    }
    let hub = hub(&ctx)?;
    let result = call_bound(&ctx, &hub, &i.tool, i.input(), Some(&i)).await?;
    ctx.read(|db| {
        let current = get(db, ctx.workspace()?, &i.server_id)?;
        i.check(&current, current.tools.iter().find(|t| t.tool == i.tool).ok_or_else(changed)?)
    })?;
    Ok(json!({"untrusted": true, "structured": result["structured"], "text": result["text"]}))
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(chausar_kernel::tool_choice::MemoryProviders(Arc::new(provider::Providers))));
    s.ops.add(
        Op::new(Effect::Fetch, "mcp.memory_search", "Search an outside memory service").ui_only(),
        lookup,
    );
}
