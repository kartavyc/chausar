//! Whether a step gives its tool what the tool asks for.

use super::{Catalog, Check, ProblemCode, keyed};
use crate::def::*;
use crate::expr;
use crate::shape::{self, Look, Shape};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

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
    let Some(tool) = c.cat.tools.get(name).cloned() else {
        if c.cat.assumed.contains(name) {
            return;
        }
        if let Some((_, (title, connected))) = c.cat.connector_of(name) {
            let title = title.clone();
            return if *connected {
                c.error(
                    UnknownTool,
                    i,
                    "tool",
                    format!("{title} has no action called \"{name}\"."),
                    "Choose one of its actions.",
                );
            } else {
                c.warn(
                    NotConnected,
                    i,
                    "tool",
                    format!("{title} is not connected yet."),
                    format!("Connect {title}. Until then a run waits here and continues by itself."),
                );
            };
        }
        let near = near(c.cat, name);
        return c.error(
            UnknownTool,
            i,
            "tool",
            format!("There is no tool called \"{name}\"."),
            near.map_or_else(|| "Choose one from the list.".into(), |n| format!("Did you mean \"{n}\"?")),
        );
    };
    if !tool.spec.agent {
        c.error(
            OwnerOnly,
            i,
            "tool",
            format!("Only you can use \"{}\", so a workflow cannot.", tool.spec.title),
            "Choose another tool.",
        );
    }
    if matches!(name, "inbox.send" | "inbox.draft") {
        mail_output(c, i, &t);
    }
    let s = Shape::new(tool.spec.input_schema.clone(), tool.exact);
    let props: BTreeMap<String, Shape> = s.properties().into_iter().collect();
    for r in s.required() {
        let given = t.input.get(&r).is_some_and(|v| !v.is_null() && v.as_str() != Some(""));
        if !given && !(r == "key" && keyed(&tool.spec)) {
            let about = props.get(&r).and_then(Shape::describe).map(|d| format!(" {d}")).unwrap_or_default();
            c.error(
                MissingInput,
                i,
                &format!("input.{r}"),
                format!("\"{}\" is missing.", shape::title_case(&r)),
                format!("Fill it in or choose a value from an earlier step.{about}"),
            );
        }
    }
    for (k, v) in &t.input {
        let Some(want) = props.get(k) else {
            if tool.exact && !props.is_empty() {
                c.warn(
                    UnknownInput,
                    i,
                    &format!("input.{k}"),
                    format!("\"{}\" does not use \"{k}\".", tool.spec.title),
                    "Remove it.",
                );
            }
            continue;
        };
        typed(c, i, &format!("input.{k}"), &shape::title_case(k), want, v);
    }
}

fn mail_output(c: &mut Check, i: usize, t: &ToolConfig) {
    let reply = t.input.contains_key("reply_to_message_id");
    let exact_account = t.input.get("from").is_some_and(|f| f.get("account_id").is_some());
    let fields: &[(&str, &str)] = if reply {
        &[
            ("thread_id", "Choose the conversation with the original email."),
            ("reply_to_message_id", "Choose the original received email."),
            ("route", "Use the original email's conversation route."),
            ("text", "Write something to send."),
        ]
    } else if exact_account && !t.input.contains_key("thread_id") && !t.input.contains_key("draft_id") {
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
        if t.input.get(*key).and_then(Value::as_str).is_none_or(|value| value.trim().is_empty()) {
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
fn typed(c: &mut Check, i: usize, field: &str, label: &str, want: &Shape, v: &Value) {
    let Some(types) = want.types() else { return };
    let have = match v {
        Value::Null => return,
        Value::String(s) if expr::is_template(s) => {
            let Some(p) = expr::plain_path(s) else {
                // Text around a value always gives text.
                let lone = s.trim().starts_with("{{") && s.trim().ends_with("}}");
                if !lone && !types.contains("string") {
                    c.error(
                        ProblemCode::WrongType,
                        i,
                        field,
                        format!("\"{label}\" needs {}, but this gives text.", shape::words(&types)),
                        "Use only the value, with nothing around it.",
                    );
                }
                return;
            };
            match shape::at(c.plan, i, &p, c.cat) {
                Look::Known(s) => match s.types() {
                    Some(t) => (t, c.friendly(&p)),
                    None => return,
                },
                _ => return,
            }
        }
        Value::String(s) => {
            let allowed = want.options();
            if !allowed.is_empty() && types.contains("string") && !allowed.contains(s) {
                return c.error(
                    ProblemCode::WrongType,
                    i,
                    field,
                    format!("\"{label}\" cannot be \"{s}\"."),
                    format!("Choose one of: {}.", allowed.join(", ")),
                );
            }
            (BTreeSet::from(["string".into()]), "this".into())
        }
        Value::Object(o) if types.contains("object") => {
            for (k, s) in want.properties() {
                if let Some(x) = o.get(&k) {
                    typed(c, i, &format!("{field}.{k}"), &shape::title_case(&k), &s, x);
                }
            }
            return;
        }
        other => (BTreeSet::from([shape::type_of(other).to_string()]), "this".into()),
    };
    if !shape::fits(&types, &have.0) {
        c.error(
            ProblemCode::WrongType,
            i,
            field,
            format!(
                "\"{label}\" needs {}, but {} is {}.",
                shape::words(&types),
                have.1,
                shape::words(&have.0)
            ),
            "Choose a different value.",
        );
    }
}
