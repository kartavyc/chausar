//! A proposed destination is never a verified
//! recipient, a sending identity or a reason to grant standing permission.
pub(super) mod batch;
mod fields;
#[cfg(test)]
mod tests_schema;

use super::{McpServer, McpTool};
use chausar_kernel::shown::{Shown, input_in_words, mark};
use chausar_kernel::{Ctx, Effect, Error, Facts, Result, address::Address, rusqlite::Connection};
use serde_json::{Value, json};

const SEND: &str = "GMAIL_SEND_EMAIL";
pub(super) const BATCH: &str = "COMPOSIO_MULTI_EXECUTE_TOOL";

fn addresses(v: &Value) -> Option<String> {
    let values = v.as_array().map_or_else(|| std::slice::from_ref(v), Vec::as_slice);
    if values.is_empty() {
        return None;
    }
    let mut list = Vec::new();
    for value in values {
        let s = value.as_str()?;
        if s.contains([',', ';', '<', '>', ':', '?'])
            || s.contains(char::is_whitespace)
            || mark(s).is_some()
            || Address::parse(s, Some("email")).is_err()
        {
            return None;
        }
        list.push(s);
    }
    Some(list.join(", "))
}

// The kernel binds each shown digest, including on an edited preview. Keep the
// existing routing and local program fingerprints in Facts.content intact.
pub(super) fn binding(db: &Connection, s: &McpServer, t: &McpTool) -> Result<String> {
    let revision: i64 =
        db.query_row("SELECT event_epoch FROM mcp_servers WHERE id=?", [&s.id], |r| r.get(0))?;
    Ok(crate::content_hash(&json!([
        s.workspace_id,
        s.id,
        s.name,
        s.title,
        s.account_of,
        s.transport,
        revision,
        t.tool,
        t.definition,
        t.access_id,
        t.effect
    ])))
}

pub(crate) fn review(ctx: &Ctx, server: &McpServer, tool: &McpTool, input: &Value, facts: &mut Facts) {
    if super::executor::review(ctx, server, tool, input, facts) {
        return;
    }
    if tool.name == BATCH {
        // A tool that selects other actions needs a fresh owner decision even
        // with autonomous agents or an allowance for the outer tool.
        facts.effect = Some(Effect::Admin);
        match ctx.read(|db| batch::inspect(ctx, db, server, tool, input, &ctx.hands(db)?)) {
            Ok(lines) => facts.shown = lines,
            Err(error) => {
                facts.unread = Some(error);
                // Never fall back to rendering an unbounded, unrecognized payload.
                facts.shown = vec![Shown::new("MCP action", BATCH)];
            }
        }
        return;
    }
    if !server.available()
        || tool.effect != Effect::Send
        || tool.hint.is_some()
        || tool.access_id.as_deref().is_none_or(str::is_empty)
    {
        return;
    }
    let lines = if tool.name == SEND && tool.input_schema.get("properties").is_none() {
        legacy(&server.title, input)
    } else {
        fields::review(server, tool, input)
    };
    let Some(mut lines) = lines else { return };
    match ctx.read(|db| binding(db, server, tool)) {
        Ok(digest) => {
            lines.insert(1, Shown { digest: Some(digest), ..Shown::new("MCP action", &tool.name) });
            facts.shown = lines;
        }
        Err(e) => facts.unread = Some(e),
    }
}

// Close the window between the approval job's last look and transport handoff.
pub(super) fn check(db: &Connection, s: &McpServer, t: &McpTool, agreed: &Facts) -> Result<()> {
    if let Some(row) = agreed.shown.iter().find(|r| !r.written && r.label == "MCP action")
        && (row.text != t.name || row.digest != Some(binding(db, s, t)?))
    {
        return Err(Error::conflict("The message tool or its account changed. Review a new request."));
    }
    Ok(())
}

// Existing single Gmail requests with no declared fields are reviewable,
// but cannot supply an editable schema.
fn legacy(server: &str, args: &Value) -> Option<Vec<Shown>> {
    let obj = args.as_object()?;
    if obj.keys().any(|k| {
        !matches!(
            k.as_str(),
            "recipient_email"
                | "to"
                | "cc"
                | "bcc"
                | "subject"
                | "body"
                | "thread_id"
                | "user_id"
                | "is_html"
        )
    }) || obj.get("is_html").is_some_and(|v| v != false)
        || obj.get("user_id").is_some_and(|v| v != "me")
    {
        return None;
    }
    let to = match (obj.get("recipient_email"), obj.get("to")) {
        (Some(v), None) | (None, Some(v)) => addresses(v)?,
        _ => return None,
    };
    let mut shown = vec![Shown::new("Server", server), Shown::new("To", to)];
    let copies = |key: &str| obj.get(key).filter(|v| !v.as_array().is_some_and(Vec::is_empty));
    if let Some(cc) = copies("cc") {
        shown.push(Shown::new("Cc", addresses(cc)?));
    }
    if let Some(bcc) = copies("bcc") {
        shown.push(Shown::new("Bcc", addresses(bcc)?));
    }
    if let Some(subject) = obj.get("subject") {
        shown.push(Shown::new("Subject", subject.as_str()?));
    }
    shown.push(Shown::new("Message", obj.get("body")?.as_str()?));
    // Include any control fields in the signed preview too. Empty copy lists
    // carry no recipients. The unmodified input is always part of the decision.
    let options = obj
        .iter()
        .filter(|(k, _)| matches!(k.as_str(), "thread_id" | "is_html" | "user_id"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    shown.extend(input_in_words(&Value::Object(options)));
    Some(shown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn single_tool_keeps_recipients_separate_and_cannot_claim_a_sender() {
        let a = json!({"recipient_email":"target@example.test","cc":["team@example.test"],"bcc":"private@example.test","subject":"A note","body":"Just text","user_id":"me","is_html":false,"thread_id":"old"});
        let rows = legacy("Studio", &a).unwrap();
        let read = |key: &str| rows.iter().find(|s| s.label == key).map(|s| s.text.as_str());
        assert_eq!(read("Server"), Some("Studio"));
        assert_eq!(read("From"), None);
        assert_eq!(read("To"), Some("target@example.test"));
        assert_eq!(read("Cc"), Some("team@example.test"));
        assert_eq!(read("Bcc"), Some("private@example.test"));
        assert_eq!(read("Subject"), Some("A note"));
        assert_eq!(read("Message"), Some("Just text"));
        assert!(rows.iter().any(|s| s.written && s.text == "old"));
    }

    #[test]
    fn ambiguous_addresses_and_unsupported_fields_keep_full_review() {
        let a = json!({"to":"first@example.test","body":"Hello"});
        assert!(legacy("Studio", &a).is_some());
        for (k, v) in [
            ("recipient_email", json!("other@example.test")),
            ("from", json!("fake")),
            ("is_html", json!(true)),
            ("cc", json!(["a", 5])),
            ("attachments", json!(["file"])),
            ("user_id", json!("another")),
        ] {
            let mut bad = a.clone();
            bad[k] = v;
            assert!(legacy("Studio", &bad).is_none());
        }
    }
}
