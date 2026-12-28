//! The local API bridge reserves these wire names for bodyless DELETE.
//! The server classification stays Send for external receipts. Admin on
//! the individual request forces a fresh owner decision at every autonomy.
use crate::mcp::{self, McpServer, McpTool, Transport};
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::policy::{self, Autonomy, Question, Rule};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::shown::{Shown, input_in_words};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, Result};
use serde_json::{Value, json};

const PREFIX: &str = "chausar_api_delete_";

pub(super) fn reserved(name: &str) -> bool {
    name.rsplit('.').next().is_some_and(|short| short.starts_with(PREFIX))
}

fn denied() -> Error {
    Error::new(Code::Denied, "This deletion needs a separate owner review.")
        .recovery("Check the selected API action, its identifiers and the Send setting in Connections.")
}

// Use the exact substitution supported by the bridge. Never display a
// template as the target or accept a caller-supplied address or receipt key.
fn destination(template: &str, input: &Value) -> Option<String> {
    let template = template.strip_prefix("DESTRUCTIVE · DELETE ")?;
    let mut args = input.as_object()?.clone();
    if args.is_empty() || !template.ends_with('}') || template.len() > 1000 {
        return None;
    }
    let mut parts = vec![];
    for part in template.split('/') {
        if let Some(key) = part.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            if matches!(key, "key" | "body" | "method" | "url" | "headers")
                || !key.starts_with(|c: char| c.is_ascii_alphabetic())
                || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return None;
            }
            let value = match args.remove(key)? {
                Value::String(s) => s,
                Value::Number(n) if n.as_i64()?.unsigned_abs() <= 9_007_199_254_740_991 => n.to_string(),
                _ => return None,
            };
            if value.is_empty()
                || value.starts_with('.')
                || !value.bytes().all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b))
            {
                return None;
            }
            parts.push(value);
        } else {
            parts.push(part.to_string());
        }
    }
    let target = parts.join("/");
    if !args.is_empty() || target.len() > 400 || target.contains(['%', '@', '?', '#', '{', '}']) {
        return None;
    }
    let url = url::Url::parse(&target).ok()?;
    (url.as_str() == target
        && (url.scheme() == "https" || url.scheme() == "http" && url.host_str() == Some("127.0.0.1")))
    .then_some(target)
}

fn rows(db: &Connection, s: &McpServer, t: &McpTool, input: &Value) -> Result<Vec<Shown>> {
    s.ensure_enabled()?;
    if !t.name.starts_with(PREFIX)
        || t.effect != Effect::Send
        || t.hint.as_deref() != Some("destructive")
        || t.access_id.as_deref().is_none_or(str::is_empty)
        || !matches!(&s.transport, Transport::Stdio { args, .. } if matches!(args.as_slice(),
            [bridge, mode, _, pin] if bridge.ends_with("bridge.mjs") && mode == "serve"
                && pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit())))
    {
        return Err(denied());
    }
    let target = destination(&t.description, input).ok_or_else(denied)?;
    let epoch: i64 = db.query_row("SELECT event_epoch FROM mcp_servers WHERE id=?", [&s.id], |r| r.get(0))?;
    let digest = crate::content_hash(&json!([
        s.workspace_id,
        s.id,
        s.title,
        s.transport,
        s.account_of,
        epoch,
        t.definition,
        t.access_id,
        t.classified
    ]));
    let mut shown = vec![
        Shown { digest: Some(digest), ..Shown::new("Delete service data", target) },
        Shown::new(
            "Note",
            "DELETE may permanently remove data. Check the address and account before approving.",
        ),
        Shown::new("Server", &s.title),
        Shown::new("API operation", &t.name[PREFIX.len()..]),
    ];
    shown.extend(input_in_words(input));
    Ok(shown)
}

pub(super) fn review(ctx: &Ctx, s: &McpServer, t: &McpTool, input: &Value, facts: &mut Facts) {
    if !reserved(&t.tool) {
        return;
    }
    facts.effect = Some(Effect::Admin);
    match ctx.read(|db| rows(db, s, t, input)) {
        Ok(lines) => {
            facts.summary = Some(lines[0].label.clone());
            facts.shown = lines;
        }
        Err(error) => facts.unread = Some(error),
    }
}

// Check the exact approval again inside the receipt and transport checks.
// Neither direct owner calls, a nested tool nor a standing grant may substitute
// for the specific request that the owner reviewed.
fn checked(ctx: &Ctx, db: &Connection, name: &str, input: &Value) -> Result<String> {
    let req = approval::get(db, ctx.approval().ok_or_else(denied)?)?;
    if !matches!(ctx.actor, Actor::Agent { .. } | Actor::Workflow { .. })
        || req.actor != ctx.actor
        || req.workspace_id != ctx.workspace()?
        || req.state != ApprovalState::Approved
        || req.effect != Effect::Admin
        || req.tool != name
        || req.input != *input
        || req.facts.bound.is_none()
    {
        return Err(denied());
    }
    // approval_source is transient. Its durable copy belongs to the creation event.
    let id: String = db
        .query_row(
            "SELECT data->>'$.source_id' FROM events WHERE workspace_id=? AND entity_id=?
         AND topic='approvals' AND kind='created' AND data->>'$.source_id' IS NOT NULL",
            [&req.workspace_id, &req.id],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    let s = mcp::get(db, &req.workspace_id, &id)?;
    let t = s.tools.iter().find(|t| t.tool == name).ok_or_else(denied)?;
    let lines = rows(db, &s, t, input)?;
    let shown = req.facts.shown.first().ok_or_else(denied)?;
    if t.access_id != req.facts.object_id
        || shown.written
        || shown.label != lines[0].label
        || shown.text != lines[0].text
        || shown.digest != lines[0].digest
    {
        return Err(denied());
    }
    let mut authors = ctx.hands(db)?;
    authors.extend(req.agents);
    let timezone: String =
        db.query_row("SELECT timezone FROM workspaces WHERE id=?", [&req.workspace_id], |r| r.get(0))?;
    // Raising the approval level must not sidestep narrower denials.
    for effect in [Effect::Admin, Effect::Delete, Effect::Send] {
        let q = Question {
            workspace_id: &req.workspace_id,
            agent_id: ctx.actor.agent_id(),
            workflow_id: ctx.actor.workflow_id(),
            authors: &authors,
            tool: name,
            usual: Effect::Send,
            effect,
            facts: &req.facts,
            autonomy: Autonomy::Suggest,
            timezone: &timezone,
        };
        let decision = policy::recheck(db, ctx.k.now(), &q)?;
        if decision.rule == Rule::Deny {
            return Err(Error::new(Code::Denied, decision.because));
        }
    }
    Ok(shown.text.clone())
}

pub(super) async fn call(ctx: &Ctx, hub: &crate::Hub, name: &str, mut input: Value) -> Result<Value> {
    let target = ctx.read(|db| checked(ctx, db, name, &input))?;
    let author = ctx.clone();
    let tool = name.to_string();
    let original = input.clone();
    let guarded = ctx.clone().with_write_check(move |db| checked(&author, db, &tool, &original).map(drop));
    input["_chausarReviewedDelete"] = json!(target);
    mcp::call_tool(&guarded, hub, name, input).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use chausar_kernel::{Clock, Module, Setup, rusqlite::params, testkit};

    struct Level(Autonomy);
    #[async_trait::async_trait]
    impl Module for Level {
        fn name(&self) -> &'static str {
            "delete_level"
        }
        fn register(&self, s: &mut Setup) {
            let level = self.0;
            s.autonomy(move |_, _, _| Ok(level));
        }
    }

    // Only a cached catalogue. No server, job runner, or network.
    #[tokio::test]
    async fn no_level_or_standing_grant_can_bypass_the_exact_owner_decision() {
        for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
            let k = testkit::open(
                testkit::temp_home(),
                Clock::manual(testkit::START),
                vec![Box::new(crate::Connect::with(vec![])), Box::new(Level(level))],
            );
            let owner = testkit::owner(&k);
            let agent = testkit::agent(&k, "inventory");
            let server = owner
                .call(
                    "mcp.add",
                    json!({
                        "name":"stock","transport":{"kind":"stdio","command":"unused",
                            "args":["bridge.mjs","serve","settings.json","a".repeat(64)],
                            "env":{"CHAUSAR_SERVICE_TOKEN":"synthetic"}}
                    }),
                )
                .await
                .unwrap();
            let id = server["id"].as_str().unwrap();
            let name = "mcp.stock.chausar_api_delete_remove";
            let t: McpTool = serde_json::from_value(json!({
                "name":"chausar_api_delete_remove","tool":name,
                "input_schema":{"type":"object","properties":{"id":{"type":"integer"}},"additionalProperties":false},
                "description":"DESTRUCTIVE · DELETE https://stock.invalid/items/{id}",
                "effect":"send","hint":"destructive","classified":false,"access_id":"access_test"
            })).unwrap();
            owner
                .write(|tx| {
                    tx.execute(
                        "UPDATE mcp_servers SET tools=? WHERE id=?",
                        params![mcp::catalog::checked(&[t])?, id],
                    )?;
                    tx.advance::<mcp::McpServerMachine>(id, mcp::McpServerEvent::Connect, None)?;
                    Ok(())
                })
                .unwrap();
            owner.call("permissions.save",json!({"policy":{
                "title":"Inventory","rule":"allow","scope":{"tools":[name],"object_ids":["access_test"]}
            }})).await.unwrap();
            let input = json!({"id":7});
            assert_eq!(owner.call(name, input.clone()).await.unwrap_err().code, Code::Denied);
            let injected = json!({"id":7,"_chausarReviewedDelete":"https://stock.invalid/items/7"});
            assert_eq!(agent.call(name, injected).await.unwrap_err().code, Code::InvalidInput);
            let ask = agent.call(name, input).await.unwrap_err();
            assert_eq!(ask.code, Code::ApprovalRequired);
            let request = ask.data.unwrap()["approval_id"].clone();
            let pending = owner.call("approvals.get", json!({"id":request})).await.unwrap();
            let facts = &pending["facts"];
            assert_eq!(facts["shown"][0]["text"], "https://stock.invalid/items/7");
            assert_eq!(pending["effect"], "admin");
            let approve = json!({"id":request,"approve":true,"seen":facts["bound"]});
            assert!(agent.call("approvals.answer", approve.clone()).await.is_err());
            let mut stale = approve.clone();
            stale["input"] = json!({"id":8});
            assert_eq!(owner.call("approvals.answer", stale).await.unwrap_err().code, Code::Conflict);
            owner.call("mcp.classify", json!({"id":id,"tool":name,"effect":"read"})).await.unwrap();
            assert!(owner.call("approvals.answer", approve).await.is_err());
            assert!(agent.call(name, json!({"id":7})).await.is_err());
            assert_eq!(owner.call("receipts.list", json!({})).await.unwrap(), json!([]));
            k.shutdown().await;
        }
    }

    #[test]
    fn review_expands_only_distinct_resource_identifiers() {
        let route = "DESTRUCTIVE · DELETE https://inventory.invalid/org/{org}/items/{id}";
        assert_eq!(
            destination(route, &json!({"org":"red","id":7})).as_deref(),
            Some("https://inventory.invalid/org/red/items/7")
        );
        for id in [
            json!(".."),
            json!("a/b"),
            json!("a%2fb"),
            json!(null),
            json!(true),
            json!(1.5),
            json!(9007199254740992_i64),
        ] {
            assert!(destination(route, &json!({"org":"red","id":id})).is_none());
        }
        for extra in ["key", "body", "method", "_chausarReviewedDelete"] {
            assert!(destination(route, &json!({"org":"red","id":7,(extra):"injected"})).is_none());
        }
        assert!(destination(route, &json!({"id":7})).is_none());
        assert!(destination(&route.replace("https:", "http:"), &json!({"org":"red","id":7})).is_none());
    }
}
