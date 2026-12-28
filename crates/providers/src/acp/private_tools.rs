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
    // Tool dispatch also takes the last segment of a namespaced tool name.
    let label = label.rsplit("__").next().unwrap_or(label);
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

pub(super) fn wrapped(call: &Value) -> bool {
    labels(call).any(|label| flat(label) == "tools_call")
}

pub(super) fn target(call: &Value) -> Option<String> {
    let input = &call["rawInput"];
    let parsed;
    let input = if let Some(text) = input.as_str() {
        parsed = serde_json::from_str::<Value>(text).ok()?;
        &parsed
    } else {
        input
    };
    let name = input["name"].as_str()?.trim();
    (!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')))
        .then(|| name.to_owned())
}

pub(super) fn name(call: &Value, wrapped: bool) -> Option<&'static str> {
    labels(call)
        .find_map(project)
        .or_else(|| wrapped.then(|| target(call)).flatten().as_deref().and_then(project))
}

pub(super) fn saved_signin(call: &Value, wrapped: bool) -> bool {
    use chausar_kernel::saved_signins::check_indirect;

    let input = &call["rawInput"];
    labels(call).any(|label| check_indirect(&flat(label), input).is_err())
        || wrapped && check_indirect("tools.call", input).is_err()
}
