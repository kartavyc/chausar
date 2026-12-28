//! A signed-in catalog is not proof that any particular app is linked. This owner-only
//! check requests only the account list for one app. Starting sign-in is a separate owner click.
//! Only the requesting UI gets a sign-in link. Neither receipts nor models receive it.
use super::{Ctx, Effect, Error, McpServer, Op, Result, Setup, Transport, Value, get, hub, json, result};
use rmcp::model::CallToolRequestParams;
use schemars::JsonSchema;
use serde::Deserialize;
use std::time::Duration;

const LIST: &str = "COMPOSIO_MANAGE_CONNECTIONS";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AppCheck {
    id: String,
    /// One app in the signed-in catalog.
    app: String,
}

fn unavailable() -> Error {
    Error::unavailable("Could not verify the linked app. Check it in Composio and try again.")
}

fn eligible(s: &McpServer, action: &str) -> bool {
    s.available()
        && s.signed_in
        && matches!(&s.transport,
            Transport::Http { url, headers, legacy_sse: false } if url.trim_end_matches('/')=="https://connect.composio.dev/mcp" && headers.is_empty()
        )
        && s.tools.iter().any(|t| {
            t.name == LIST
                && t.input_schema
                    .pointer("/properties/toolkits/items/properties/action/enum")
                    .and_then(Value::as_array)
                    .is_some_and(|a| a.iter().any(|item| item == action))
        })
}

fn linked(v: &Value, app: &str) -> Option<bool> {
    if v["successful"] != true {
        return None;
    }
    let result = &v["data"]["results"][app];
    if result["toolkit"] != app || result["error"].is_string() {
        return None;
    }
    let accounts = result["accounts"].as_array()?;
    if accounts.iter().any(|a| a["status"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("active"))) {
        return Some(true);
    }
    let summary = &v["data"]["summary"];
    if summary["total_toolkits"] != 1 || summary["failed_connections"] != 0 {
        return None;
    }
    match summary["active_connections"].as_u64()? {
        0 => Some(false),
        _ if !accounts.is_empty() && result["status"].as_str()?.eq_ignore_ascii_case("active") => Some(true),
        _ => None,
    }
}

async fn request(c: &Ctx, input: &AppCheck, action: &str) -> Result<Value> {
    let app = input.app.as_str();
    if !matches!(c.actor, chausar_kernel::Actor::Owner)
        || !matches!(
            app,
            "gmail"
                | "googlecalendar"
                | "googlesheets"
                | "outlook"
                | "github"
                | "slack"
                | "whatsapp"
                | "facebook"
                | "instagram"
                | "discord"
        )
    {
        return Err(unavailable());
    }
    let ws = c.workspace()?;
    let server = c.read(|db| get(db, ws, &input.id))?;
    if !eligible(&server, action) {
        return Err(unavailable());
    }
    let h = hub(c)?;
    let client = h.mcp.client(c, &server).await?;
    let active = super::current_catalog(c, &h, &server, &client).await?;
    if !eligible(&active, action) {
        return Err(unavailable());
    }
    let tool = active.tools.iter().find(|tool| tool.name == LIST).ok_or_else(unavailable)?;
    let schema = result::schema(tool).map_err(|_| unavailable())?;
    let _request = client.service().other();
    let args = serde_json::Map::from_iter([("toolkits".to_owned(), json!([{"name":app,"action":action}]))]);
    let request = CallToolRequestParams::new(LIST).with_arguments(args);
    let reply = tokio::time::timeout(Duration::from_secs(20), client.call_tool(request))
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
    let current = c.read(|db| get(db, ws, &input.id))?;
    if !eligible(&current, action)
        || !h
            .mcp
            .running
            .lock()
            .await
            .get(&super::sessions::Key::new(&c.actor, &current))
            .is_some_and(|r| std::sync::Arc::ptr_eq(&client, &r.client))
    {
        return Err(unavailable());
    }
    if reply.is_error == Some(true) {
        return Err(unavailable());
    }
    result::check(&reply, schema.as_ref()).map_err(|_| unavailable())?;
    if let Some(value) = reply.structured_content.as_ref() {
        return (value.is_object() && result::safe_structured(value))
            .then(|| value.clone())
            .ok_or_else(unavailable);
    }
    let (text, truncated) = result::text(&reply);
    if truncated {
        return Err(unavailable());
    }
    serde_json::from_str(&text).map_err(|_| unavailable())
}

async fn check(c: Ctx, input: AppCheck) -> Result<bool> {
    linked(&request(&c, &input, "list").await?, &input.app).ok_or_else(unavailable)
}

// Only follow the provider's own one-time connect links. A URL embedded in text, a
// different app's result or a provider error must never become a browser action.
fn redirect(result: &Value, app: &str) -> Option<String> {
    if result["successful"] != true {
        return None;
    }
    let item = &result["data"]["results"][app];
    if item["toolkit"] != app || item["error"].is_string() {
        return None;
    }
    let raw = item["redirect_url"].as_str()?;
    let token = raw.strip_prefix("https://connect.composio.dev/link/")?;
    if token.is_empty()
        || token.len() > 512
        || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    Some(raw.to_owned())
}

async fn begin(c: Ctx, input: AppCheck) -> Result<Option<String>> {
    // A new click checks the existing link before starting a second authorization.
    if linked(&request(&c, &input, "list").await?, &input.app).ok_or_else(unavailable)? {
        return Ok(None);
    }
    let mut link = None;
    let key = chausar_kernel::new_id("app-login");
    let summary = format!("Request a sign-in link for {} from Composio", input.app);
    c.external("mcp.app_sign_in", &key, &summary, json!({"server":input.id,"app":input.app}), || async {
        match request(&c, &input, "add").await {
            Ok(answer) => {
                link = redirect(&answer, &input.app);
                chausar_kernel::Dispatch::Confirmed(json!({"link_received":link.is_some()}))
            }
            Err(e) => chausar_kernel::Dispatch::Unknown(e.message),
        }
    })
    .await?;
    link.map(Some).ok_or_else(unavailable)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "mcp.app_sign_in", "Sign in to an app through Composio").ui_only(),
        begin,
    );
    s.ops.add(Op::new(Effect::Fetch, "mcp.app_linked", "Check access to a linked app").ui_only(), check);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_opens_a_first_party_single_app_consent_link() {
        let mut v = json!({"successful":true,"data":{"results":{"gmail":{"toolkit":"gmail","redirect_url":"https://connect.composio.dev/link/ln_example"}}}});
        assert!(redirect(&v, "gmail").is_some());
        assert!(redirect(&v, "slack").is_none());
        for url in [
            "https://another.example/link/ln_example",
            "https://connect.composio.dev/link/../",
            "https://connect.composio.dev/link/",
            "https://connect.composio.dev/link/ln_example?next=unsafe",
        ] {
            v["data"]["results"]["gmail"]["redirect_url"] = json!(url);
            assert!(redirect(&v, "gmail").is_none());
        }
    }
    #[test]
    fn pending_is_not_connected_and_the_wrong_app_cannot_confirm_access() {
        let mut r = json!({"successful":true,"data":{"results":{"gmail":{"toolkit":"gmail","status":"initiated","accounts":[]}},"summary":{"total_toolkits":1,"failed_connections":0,"active_connections":0}}});
        assert_eq!(linked(&r, "gmail"), Some(false));
        assert_eq!(linked(&r, "googlecalendar"), None);
        r["data"]["summary"]["active_connections"] = json!(1);
        assert_eq!(linked(&r, "gmail"), None);
        r["data"]["results"]["gmail"]["accounts"] = json!([{"status":"ACTIVE"}]);
        assert_eq!(linked(&r, "gmail"), Some(true));
        r["successful"] = json!(false);
        assert_eq!(linked(&r, "gmail"), None);
    }
}
