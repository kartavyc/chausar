//! Identify private MCP observations without consulting the turn's advertised tools.

use serde_json::Value;

const PROJECT_TOOLS: &[&str] = &[
    "conversations.project_folders",
    "conversations.list_project_folder",
    "conversations.read_project_file",
];

fn flat(label: &str) -> String {
    let normalized = label.trim().to_ascii_lowercase().replace(['.', '-'], "_");
    let label = normalized.strip_suffix(" (chausar mcp server)").unwrap_or(&normalized);
    let label = label.strip_prefix("mcp__chausar__").unwrap_or(label);
    let label = label.strip_prefix("chausar_").unwrap_or(label);
    label.into()
}

fn labels(call: &Value) -> impl Iterator<Item = &str> {
    ["name", "title"].into_iter().filter_map(|field| call[field].as_str())
}

fn project(label: &str) -> Option<&'static str> {
    let flat = flat(label);
    PROJECT_TOOLS.iter().copied().find(|name| name.replace('.', "_") == flat)
}

fn wrapped(call: &Value) -> bool {
    labels(call).any(|label| flat(label) == "tools_call")
}

fn target(input: &Value) -> Option<String> {
    if let Some(text) = input.as_str() {
        let input: Value = serde_json::from_str(text).ok()?;
        return input["name"].as_str().map(str::to_owned);
    }
    input["name"].as_str().map(str::to_owned)
}

pub(super) fn unresolved_wrapper(call: &Value) -> bool {
    wrapped(call) && target(&call["rawInput"]).is_none()
}

pub(super) fn name(call: &Value) -> Option<&'static str> {
    labels(call)
        .find_map(project)
        .or_else(|| wrapped(call).then(|| target(&call["rawInput"])).flatten().as_deref().and_then(project))
}
