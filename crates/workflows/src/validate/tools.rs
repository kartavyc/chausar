//! Whether a step gives its tool what the tool asks for.

use super::{Catalog, Check, ProblemCode, tool_input};
use crate::def::*;
use serde_json::Value;

pub(super) fn tool(c: &mut Check, i: usize, n: &Node, t: ToolConfig) {
    use ProblemCode::*;
    if t.tool.trim().is_empty() {
        return c.error(MissingInput, i, "tool", "It does not say which tool to use.", "Choose one.");
    }
    // Filled in while it runs: `fixed` says so, and nothing more can be known about it.
    let Some(name) = crate::fixed::written(&t.tool, &c.plan.def.settings.values) else { return };
    let name = name.as_str();
    if let Some(area) = n.kind.area()
        && name.split('.').next() != Some(area)
    {
        c.error(
            UnknownTool,
            i,
            "tool",
            format!("\"{name}\" is not something this kind of step can do."),
            "Choose one of its actions, or use a \"Use a tool\" step.",
        );
    }
    let (mut name, mut input) = (name.to_string(), Value::Object(t.input));
    let (mut name_field, mut input_field) = ("tool".to_string(), "input".to_string());
    while name == "tools.call" {
        // The executor unwraps these calls before looking up the effective tool's schema.
        name_field = format!("{input_field}.name");
        let Some(next) = input.get("name").and_then(Value::as_str) else { return };
        let Some(next) = crate::fixed::written(next, &c.plan.def.settings.values) else { return };
        name = next;
        input = input.get_mut("input").map(Value::take).unwrap_or(Value::Null);
        input_field.push_str(".input");
    }
    if input.is_null() {
        input = Value::Object(Default::default());
    }
    let Some(tool) = c.cat.tools.get(&name).cloned() else {
        if c.cat.assumed.contains(&name) {
            return;
        }
        if let Some((_, (title, connected))) = c.cat.connector_of(&name) {
            let title = title.clone();
            return if *connected {
                c.error(
                    UnknownTool,
                    i,
                    &name_field,
                    format!("{title} has no action called \"{name}\"."),
                    "Choose one of its actions.",
                );
            } else {
                c.warn(
                    NotConnected,
                    i,
                    &name_field,
                    format!("{title} is not connected yet."),
                    format!("Connect {title}. Until then a run waits here and continues by itself."),
                );
            };
        }
        let near = near(c.cat, &name);
        return c.error(
            UnknownTool,
            i,
            &name_field,
            format!("There is no tool called \"{name}\"."),
            near.map_or_else(|| "Choose one from the list.".into(), |n| format!("Did you mean \"{n}\"?")),
        );
    };
    if !tool.spec.agent {
        c.error(
            OwnerOnly,
            i,
            &name_field,
            format!("Only you can use \"{}\", so a workflow cannot.", tool.spec.title),
            "Choose another tool.",
        );
    }
    if matches!(name.as_str(), "inbox.send" | "inbox.draft") && input_field == "input" {
        mail_output(c, i, &input);
    }
    tool_input::check(c, i, &input_field, &tool, &input);
}

fn mail_output(c: &mut Check, i: usize, input: &Value) {
    let reply = input.get("reply_to_message_id").is_some();
    let exact_account = input.get("from").is_some_and(|f| f.get("account_id").is_some());
    let fields: &[(&str, &str)] = if reply {
        &[
            ("thread_id", "Choose the conversation with the original email."),
            ("reply_to_message_id", "Choose the original received email."),
            ("route", "Use the original email's conversation route."),
            ("text", "Write something to send."),
        ]
    } else if exact_account && input.get("thread_id").is_none() && input.get("draft_id").is_none() {
        &[
            ("channel", "Choose an email account."),
            ("to", "Give the new email a recipient."),
            ("subject", "Give the new email a subject."),
            ("text", "Write something to send."),
        ]
    } else {
        return;
    };
    for (key, message) in fields {
        if input.get(*key).and_then(Value::as_str).is_none_or(|value| value.trim().is_empty()) {
            let field = if exact_account && *key == "channel" { "from" } else { key };
            c.error(ProblemCode::MissingInput, i, &format!("input.{field}"), *message, "Fill this in.");
        }
    }
}
fn near(cat: &Catalog, name: &str) -> Option<String> {
    let specs = cat.tools.values().filter(|t| t.spec.agent).map(|t| t.spec.clone()).collect();
    let words = name.replace(['.', '_'], " ");
    chausar_kernel::base::rank_tools(specs, &words, 1).pop().map(|t| t.name)
}
