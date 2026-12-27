//! What one tool call or one step of an AI program opened.

use super::{Found, SourceKind, found};
use chausar_kernel::Effect;
use serde_json::Value;

/// Reads that are about the work itself, not about the world.
fn own_work(name: &str) -> bool {
    name.starts_with("runs.")
        || name.starts_with("agents.")
        || name.starts_with("tasks.")
        || name.starts_with("skills.")
        || name.starts_with("memory.")
        || name.starts_with("view.")
        || name.starts_with("tools.search")
        || name.starts_with("workflows.guide")
        || matches!(
            name,
            "messages.ask" | "messages.search" | "browser.tabs" | "browser.status" | "browser.wait"
        )
}

fn s(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}
fn web(url: Option<String>) -> Option<String> {
    url.filter(|u| u.starts_with("http://") || u.starts_with("https://"))
}
fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}
/// Records as Chausar keeps them: an id, a type and a title. Only the shapes our own reads return.
fn records(v: &Value) -> Vec<&Value> {
    let is = |o: &Value| o["id"].is_string() && o["type"].is_string();
    match v {
        Value::Array(a) => a.iter().filter(|o| is(o)).collect(),
        Value::Object(_) if is(v) => vec![v],
        Value::Object(m) => ["items", "objects", "records", "rows"]
            .iter()
            .filter_map(|k| m.get(*k).and_then(Value::as_array))
            .flatten()
            .filter(|o| is(o))
            .collect(),
        _ => vec![],
    }
}

/// What one of Chausar's own tool calls opened. Addresses and ids come from fields our modules fill
/// in code (the tab's real address, a file's id), never from the text of what was read.
pub(super) fn of_call(name: &str, title: &str, effect: Effect, input: &Value, out: &Value) -> Vec<Found> {
    let opened = |url: Option<String>, title: Option<String>| -> Vec<Found> {
        let Some(url) = web(url) else { return vec![] };
        let mut f = found(SourceKind::Page, title.unwrap_or_else(|| url.clone()));
        f.url = Some(url);
        vec![f]
    };
    match name {
        // The page's text comes back marked with the address the tab was at when it was read.
        "browser.read" => opened(s(&out["source"]), None),
        "browser.run_steps" => opened(s(&out["page"]["url"]), s(&out["page"]["title"])),
        "browser.snapshot" | "browser.open" | "browser.navigate" | "browser.go" | "browser.back" => {
            opened(s(&out["url"]), s(&out["title"]))
        }
        // Our own page reader. Other connectors may hand back any address they like.
        "web.fetch" => opened(s(&out["final_url"]).or_else(|| s(&out["url"])), s(&out["title"])),
        "files.read" | "files.get" | "files.preview" => {
            let f = if out["file"].is_object() { &out["file"] } else { out };
            let path = s(&f["path"]).or_else(|| s(&input["path"]));
            let Some(label) = s(&f["name"]).or_else(|| path.as_deref().map(file_name)) else { return vec![] };
            let mut x = found(SourceKind::File, label);
            x.id = s(&f["id"]).or_else(|| s(&input["id"]));
            x.path = path;
            vec![x]
        }
        "documents.text" => {
            let path = s(&input["path"]);
            let id = s(&input["file_id"]);
            let label = path.as_deref().map(file_name).or_else(|| id.clone()).unwrap_or_else(|| title.into());
            let mut x = found(SourceKind::File, label);
            (x.id, x.path) = (id, path);
            vec![x]
        }
        "inbox.thread" => {
            let t = &out["thread"];
            let Some(id) = s(&t["id"]) else { return vec![] };
            let mut x = found(SourceKind::Message, s(&t["subject"]).unwrap_or_else(|| title.into()));
            x.id = Some(id);
            vec![x]
        }
        "objects.get" | "objects.history" => {
            let o = if out["object"].is_object() { &out["object"] } else { out };
            let Some(id) = s(&o["id"]) else { return vec![] };
            let mut x = found(SourceKind::Record, s(&o["title"]).unwrap_or_else(|| title.into()));
            x.id = Some(id);
            x.record_type = s(&o["type"]);
            vec![x]
        }
        _ if effect > Effect::Fetch || own_work(name) => vec![],
        _ => {
            let list = records(out);
            if list.len() == 1 {
                let mut x = found(SourceKind::Record, s(&list[0]["title"]).unwrap_or_else(|| title.into()));
                x.id = s(&list[0]["id"]);
                x.record_type = s(&list[0]["type"]);
                return vec![x];
            }
            let kind = if name.starts_with("inbox.") { SourceKind::Message } else { SourceKind::Record };
            let mut x = found(kind, title);
            x.count = (!list.is_empty()).then_some(list.len() as u32);
            x.record_type = list.first().and_then(|o| s(&o["type"]));
            vec![x]
        }
    }
}

/// What the AI program reported opening with its own tools.
pub(super) fn of_step(name: &str, title: &str, input: &Value) -> Option<Found> {
    match name {
        "open_page" => {
            let url = web(s(&input["url"]))?;
            let mut f = found(SourceKind::Page, url.clone());
            f.url = Some(url);
            Some(f)
        }
        "read_file" => {
            let path = s(&input["file_path"]).or_else(|| s(&input["path"]))?;
            let mut f = found(SourceKind::File, file_name(&path));
            f.path = Some(path);
            Some(f)
        }
        "web_search" => Some(found(SourceKind::Search, s(&input["query"]).unwrap_or_else(|| title.into()))),
        _ => None,
    }
}
