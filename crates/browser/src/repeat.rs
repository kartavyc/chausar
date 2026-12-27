//! A recording is data. Derive the same sequence for direct replay and for an
//! editable workflow. Prior consent, a tab handle and an effect never transfer.
use crate::ops::Step;
use chausar_kernel::{Error, Result};
use serde_json::{Value, json};

pub(crate) fn check(all: &[Step], as_workflow: bool, expected_last: Option<i64>) -> Result<()> {
    // Recording IDs increase even when an old recording is removed.
    if expected_last.is_some_and(|id| all.last().is_none_or(|s| s.id != id)) {
        return Err(Error::conflict("This recording changed. Review the steps again."));
    }
    if all.is_empty() {
        return Err(Error::invalid("There are no recorded steps to repeat."));
    }
    for s in all {
        if !s.action["input"].is_object()
            || !matches!(
                operation(s).as_str(),
                "browser.open"
                    | "browser.navigate"
                    | "browser.back"
                    | "browser.forward"
                    | "browser.reload"
                    | "browser.click"
                    | "browser.type"
                    | "browser.press"
                    | "browser.select"
                    | "browser.scroll"
                    | "browser.hover"
                    | "browser.drag"
                    | "browser.upload"
                    | "browser.dialog"
            )
        {
            return Err(Error::invalid("This recording contains an unsupported action."));
        }
        if as_workflow && (template(&s.action) || template_text(&s.url)) {
            return Err(Error::invalid(
                "This recording contains text that a workflow could run as an instruction. Teach the steps in your own words instead.",
            ));
        }
    }
    Ok(())
}

fn template_text(s: &str) -> bool {
    s.contains("{{") || s.contains("{%")
}

fn template(v: &Value) -> bool {
    match v {
        Value::String(s) => template_text(s),
        Value::Object(o) => o.iter().any(|(k, v)| template_text(k) || template(v)),
        Value::Array(a) => a.iter().any(template),
        _ => false,
    }
}

fn operation(step: &Step) -> String {
    match step.action["op"].as_str().unwrap_or_default() {
        "browser.send" | "browser.publish" | "browser.pay" => {
            format!("browser.{}", step.action["input"]["do"].as_str().unwrap_or("click"))
        }
        op => op.to_owned(),
    }
}

/// Only action inputs are portable. The current site and effect are checked afresh.
pub(crate) fn action(step: &Step) -> (String, Value) {
    let op = operation(step);
    let mut input = step.action["input"].clone();
    if let Some(o) = input.as_object_mut() {
        for k in ["do", "tab", "label", "site", "why", "picture_file"] {
            o.remove(k);
        }
        if !matches!(op.as_str(), "browser.open" | "browser.navigate") {
            o.remove("url");
        }
    }
    (op, input)
}

/// The first step can be a click or scroll on an already open tab. Establish
/// that tab first so the gesture need not refer to its own future result.
pub fn workflow_from(all: &[Step], title: &str) -> Value {
    let mut nodes = vec![
        json!({"id":"start","kind":"trigger","title":"Start by hand","config":{"on":"manual"},"position":{"x":0,"y":0}}),
    ];
    let mut edges = Vec::new();
    let mut prev = "start".to_owned();
    let mut y = 120;
    let initial = all
        .first()
        .filter(|s| !matches!(operation(s).as_str(), "browser.open" | "browser.navigate"))
        .map(|s| ("browser.open".to_owned(), json!({"url":s.url})));
    for (n, (mut tool, mut input)) in initial.into_iter().chain(all.iter().map(action)).enumerate() {
        let id = format!("step_{}", n + 1);
        if n == 0 {
            tool = "browser.open".into();
        } else {
            if tool == "browser.open" {
                tool = "browser.navigate".into();
            }
            input["tab"] = json!("{{ nodes.step_1.output.id }}");
        }
        // Never copy a query string, personal path or typed value into the canvas title.
        let url = input["url"].as_str().and_then(|s| url::Url::parse(s).ok());
        let target = input["target"]["name"].as_str().or_else(|| url.as_ref()?.host_str()).unwrap_or("");
        let verb = match tool.as_str() {
            "browser.open" => "Open",
            "browser.navigate" => "Go to",
            "browser.scroll" if input["dy"].as_f64().is_some_and(|d| d > 0.0) => "Scroll down",
            "browser.scroll" if input["dy"].as_f64().is_some_and(|d| d < 0.0) => "Scroll up",
            "browser.scroll" => "Scroll",
            "browser.click" => "Click",
            "browser.type" => "Fill",
            "browser.press" => "Press a key",
            "browser.select" => "Select",
            "browser.hover" => "Point to",
            "browser.upload" => "Choose a file",
            "browser.back" => "Go back",
            "browser.forward" => "Go forward",
            "browser.reload" => "Reload",
            "browser.drag" => "Drag",
            "browser.dialog" => "Answer dialog",
            _ => "Browser action",
        };
        let name = format!("{verb} {target}").trim().chars().take(100).collect::<String>();
        nodes.push(json!({"id":id,"kind":"browser","title":name,"config":{"tool":tool,"input":input},"position":{"x":0,"y":y}}));
        edges.push(json!({"from":prev,"to":id}));
        prev = id;
        y += 120;
    }
    nodes.push(json!({"id":"end","kind":"end","title":"Done","config":{},"position":{"x":0,"y":y}}));
    edges.push(json!({"from":prev,"to":"end"}));
    json!({"title":title,"definition":{"nodes":nodes,"edges":edges,"settings":{}}})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(op: &str, input: Value) -> Step {
        Step {
            id: 1,
            tab_id: "old".into(),
            action: json!({"op":op,"input":input}),
            url: "https://example.test/".into(),
            actor: "agent:test".into(),
            at: 1,
        }
    }
    #[test]
    fn open_before_first_gesture_and_never_copy_consent() {
        let first = step(
            "browser.send",
            json!({"do":"click","label":"old","picture_file":"private","target":{"name":"Continue","role":"button"}}),
        );
        let second = step("browser.navigate", json!({"url":"https://example.test/path","tab":"old"}));
        let rows = [first, second];
        check(&rows, true, None).unwrap();
        assert!(check(&rows, true, Some(3)).is_err());
        let plan = workflow_from(&rows, "Go");
        let nodes = &plan["definition"]["nodes"];
        assert_eq!(nodes[0]["config"]["on"], "manual");
        assert_eq!(nodes[1]["config"]["tool"], "browser.open");
        assert_eq!(
            nodes[2]["config"],
            json!({"tool":"browser.click","input":{"target":{"name":"Continue","role":"button"},"tab":"{{ nodes.step_1.output.id }}"}})
        );
        assert_eq!(nodes[3]["config"]["input"]["url"], "https://example.test/path");
    }
    #[test]
    fn reject_page_text_that_would_become_code_and_unknown_actions() {
        for text in ["{{ trigger.token }}", "name {% if a %}"] {
            let rows = [step("browser.click", json!({"target":{"name":text,"role":"button"}}))];
            assert!(check(&rows, true, None).is_err());
            assert!(check(&rows, false, None).is_ok());
        }
        for mode in [true, false] {
            assert!(check(&[step("browser.close", json!({}))], mode, None).is_err());
            assert!(check(&[], mode, None).is_err());
        }
    }
}
