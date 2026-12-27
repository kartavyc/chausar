//! What was really said and really opened. A quote counts only when its words stand in the owner's own
//! message, in a document that can be read, or on a page the work in this conversation opened. Asked
//! of the modules that keep those things; a model's word is never enough.

use crate::words::{self, Place};
use chausar_kernel::{Ctx, Ms, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Words of the owner's.
pub struct Said {
    pub message_id: String,
    pub conversation_id: String,
    pub at: Ms,
    pub place: Place,
}
/// Words in a document.
pub struct Written {
    pub file_id: Option<String>,
    pub path: Option<String>,
    pub name: String,
    pub place: Place,
}

/// The conversation an agent's work belongs to. The owner's own calls have none.
pub async fn conversation(c: &Ctx) -> Option<String> {
    let run = c.actor.run_id()?;
    let r = c.call("runs.get", json!({ "id": run })).await.ok()?;
    r["conversation_id"].as_str().map(str::to_string)
}

/// What the owner said in one message: the words of their own, and their answers to questions in an
/// agent's. Somebody else at a paired device is not the owner.
fn owners_words(m: &Value) -> Vec<String> {
    let parts = m["parts"].as_array().map(Vec::as_slice).unwrap_or_default();
    let text = |p: &Value, k: &str| p[k].as_str().map(str::to_string);
    if m["sender"]["kind"] == "owner" {
        return parts.iter().filter(|p| p["type"] == "text").filter_map(|p| text(p, "text")).collect();
    }
    let answered = |p: &&Value| p["type"] == "question" && p["answered_by"]["kind"] == "owner";
    parts.iter().filter(answered).filter_map(|p| text(p, "answer")).collect()
}

// Search intact passages so an earlier quoted match cannot hide the owner's
// subsequent statement. Places still refer to the original flattened message.
fn owner_evidence(text: &str, quote: &str) -> Option<Place> {
    let mut start = 0;
    for block in chausar_kernel::quotation::blocks(text) {
        if !block.quoted
            && let Some(mut place) = words::find(block.text, quote)
        {
            if start > 0 {
                let before = words::flat(&text[..start]);
                let offset = before.chars().count() as u32 + u32::from(!before.is_empty());
                place.from += offset;
                place.to += offset;
            }
            return Some(place);
        }
        start += block.text.len();
    }
    None
}

/// The quote in the owner's own words: in the message named, or anywhere in this conversation, the
/// newest first.
pub async fn by_owner(
    c: &Ctx,
    conv: Option<&str>,
    message: Option<&str>,
    quote: &str,
) -> Result<Option<Said>> {
    let found = |m: &Value| -> Option<Said> {
        let place = owners_words(m).iter().find_map(|w| owner_evidence(w, quote))?;
        Some(Said {
            message_id: m["id"].as_str()?.into(),
            conversation_id: m["conversation_id"].as_str()?.into(),
            at: m["updated_at"].as_i64().or(m["created_at"].as_i64())?,
            place,
        })
    };
    if let Some(id) = message
        && let Ok(m) = c.call("messages.get", json!({ "id": id })).await
        && let Some(s) = found(&m)
    {
        return Ok(Some(s));
    }
    let Some(conv) = conv else { return Ok(None) };
    let mut before: Option<String> = None;
    for _ in 0..10 {
        let mut ask = json!({ "conversation_id": conv, "limit": 200 });
        if let Some(b) = &before {
            ask["before"] = json!(b);
        }
        let page = c.call("messages.list", ask).await?;
        let list = page.as_array().cloned().unwrap_or_default();
        if let Some(s) = list.iter().find_map(found) {
            return Ok(Some(s));
        }
        match list.last().and_then(|m| m["id"].as_str()) {
            Some(id) if list.len() == 200 => before = Some(id.into()),
            _ => break,
        }
    }
    Ok(None)
}

/// The quote in a document of the workspace, by id or path, with the page it is on.
pub async fn in_document(c: &Ctx, file: &str, quote: &str) -> Result<Option<Written>> {
    let Some((found, text)) = document(c, file).await? else { return Ok(None) };
    Ok(words::find(&text, quote).map(|place| Written { place, ..found }))
}
async fn document(c: &Ctx, file: &str) -> Result<Option<(Written, String)>> {
    if c.k.ops().get("documents.text").is_none() {
        return Ok(None);
    }
    let by = if file.starts_with("file_") && !file.contains(['.', '/']) { "file_id" } else { "path" };
    let Ok(t) = c.call("documents.text", json!({ by: file })).await else { return Ok(None) };
    let key = if by == "file_id" { "id" } else { "path" };
    let f = c.call("files.get", json!({ key: file })).await.unwrap_or_default();
    let name = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
    let w = Written {
        file_id: f["id"].as_str().map(str::to_string),
        path: f["path"].as_str().map(str::to_string),
        name: f["name"].as_str().map_or_else(|| name(file), str::to_string),
        place: Place { from: 0, to: 0, page: None },
    };
    Ok(Some((w, t["text"].as_str().unwrap_or_default().to_string())))
}

/// Something the work in this conversation really opened.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanOpened")]
pub struct Opened {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// What it said when Chausar read it. None when the AI program opened it with its own reader:
    /// then that it was opened is known, and what it said is not.
    #[serde(skip)]
    pub text: Option<String>,
}

/// One address however it is written.
fn same(url: &str) -> String {
    let u = url.trim().split('#').next().unwrap_or_default().trim_end_matches(['/', '.', ',']);
    let u = u.strip_prefix("https://").or(u.strip_prefix("http://")).unwrap_or(u);
    let (host, rest) = u.split_once('/').unwrap_or((u, ""));
    let host = host.to_lowercase();
    format!("{}/{rest}", host.strip_prefix("www.").unwrap_or(&host))
}

/// Every page and file the runs of a conversation opened, and those of the work they handed out.
pub async fn opened(c: &Ctx, conv: &str) -> Result<Vec<Opened>> {
    let runs = c.call("runs.list", json!({ "conversation_id": conv, "limit": 200 })).await?;
    let mut out: Vec<Opened> = vec![];
    for r in runs.as_array().into_iter().flatten() {
        let Some(id) = r["id"].as_str() else { continue };
        let s = c.call("runs.sources", json!({ "id": id })).await?;
        let list = s["sources"].as_array().cloned().unwrap_or_default();
        if !list.iter().any(|x| matches!(x["kind"].as_str(), Some("page" | "file"))) {
            continue;
        }
        let (mut read, mut words) = (HashMap::new(), HashMap::new());
        for run in family(c, id).await? {
            let calls = c.call("runs.calls", json!({ "id": run })).await?;
            for x in calls.as_array().into_iter().flatten() {
                let Some(t) = x["output"]["text"].as_str() else { continue };
                if let Some(at) = read_at(x) {
                    words.insert(same(at), t.to_string());
                }
                if let Some(id) = x["id"].as_str() {
                    read.insert(id.to_string(), t.to_string());
                }
            }
        }
        for x in list {
            let get = |k: &str| x[k].as_str().map(str::to_string);
            let page = x["kind"] == "page";
            if !page && x["kind"] != "file" {
                continue;
            }
            // A page is listed under the call that opened it first. Its words may have come with a later one.
            let text = get("call_id")
                .and_then(|i| read.get(&i))
                .or_else(|| get("url").and_then(|u| words.get(&same(&u))))
                .cloned()
                .filter(|_| x["by"] == "chausar");
            let file_id = get("id").filter(|_| !page);
            out.push(Opened {
                title: get("title").unwrap_or_default(),
                url: get("url"),
                file_id,
                path: get("path"),
                text,
            });
        }
    }
    Ok(out)
}
/// Where one of Chausar's own two readers was when it read a page. Both fill the address in code; a
/// connector that hands back an address and a text has read nothing.
fn read_at(call: &Value) -> Option<&str> {
    let out = &call["output"];
    match call["name"].as_str()? {
        _ if call["state"] != "done" => None,
        "browser.read" => out["source"].as_str(),
        "web.fetch" => out["final_url"].as_str().or_else(|| out["url"].as_str()),
        _ => None,
    }
}
async fn family(c: &Ctx, run: &str) -> Result<Vec<String>> {
    let kids = c.call("runs.list", json!({ "parent_run_id": run, "limit": 200 })).await?;
    let ids = kids.as_array().into_iter().flatten().filter_map(|r| r["id"].as_str().map(str::to_string));
    Ok(std::iter::once(run.to_string()).chain(ids).collect())
}
/// The opened page or file an address, id or path means. A page opened twice counts with its words.
pub fn which<'a>(all: &'a [Opened], named: &str) -> Option<&'a Opened> {
    let is = |o: &&Opened| {
        o.url.as_deref().is_some_and(|u| same(u) == same(named))
            || o.file_id.as_deref() == Some(named)
            || o.path.as_deref() == Some(named)
    };
    all.iter().filter(is).find(|o| o.text.is_some()).or_else(|| all.iter().find(is))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_the_same_however_it_is_written() {
        assert_eq!(same("https://www.Shops.example/rates/"), same("http://shops.example/rates#top"));
        assert_ne!(same("https://shops.example/rates"), same("https://shops.example/rates/old"));
        assert_ne!(same("https://shops.example"), same("https://shops.example.evil.test"));
    }
    #[test]
    fn only_the_owner_speaks_for_the_owner() {
        let m = |sender: Value, parts: Value| json!({"sender": sender, "parts": parts});
        let text = json!([{"type": "text", "text": "I have ten hours"}]);
        assert_eq!(owners_words(&m(json!({"kind": "owner"}), text.clone())).len(), 1);
        for who in ["agent", "person", "chausar"] {
            assert!(owners_words(&m(json!({"kind": who}), text.clone())).is_empty(), "{who}");
        }
        let q = |by: Value| json!([{"type": "question", "text": "Hours?", "answer": "ten hours", "answered_by": by}]);
        assert_eq!(owners_words(&m(json!({"kind": "agent"}), q(json!({"kind": "owner"})))).len(), 1);
        assert!(owners_words(&m(json!({"kind": "agent"}), q(json!({"kind": "person"})))).is_empty());
        assert!(owners_words(&m(json!({"kind": "agent"}), q(Value::Null))).is_empty());
    }
}
