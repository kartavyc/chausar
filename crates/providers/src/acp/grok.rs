//! Display observations from Grok's native tools. These values never authorize a tool or open a file.

use serde_json::{Value, json};
use std::path::{Component, Path};

pub(super) const ID: &str = "grok";

#[derive(Clone, Copy)]
pub(super) enum Tool {
    WebSearch,
    XSearch,
    ImageGen,
    ImageEdit,
    ImageToVideo,
    ReferenceToVideo,
}

impl Tool {
    pub(super) fn of(call: &Value, previous: Option<Self>) -> Option<Self> {
        let name = call["_meta"]["x.ai/tool"]["name"].as_str();
        let title = call["title"].as_str();
        let explicit = call["name"].as_str();
        if [name, explicit, title]
            .into_iter()
            .flatten()
            .any(|s| s == "use_tool" || s == "search_tool" || s.starts_with("mcp.") || s.starts_with("mcp__"))
        {
            return None;
        }
        let tool = if let Some(name) = name {
            Self::named(name)?
        } else {
            explicit
                .and_then(Self::named)
                .or_else(|| title.and_then(Self::named))
                .or(previous)
                .or_else(|| explicit.is_none().then(|| Self::media_variant(call)).flatten())?
        };
        let kind = call["kind"].as_str();
        let compatible = if tool.progress().is_some() {
            matches!(kind, None | Some("other" | "search" | "fetch"))
        } else {
            matches!(kind, None | Some("other" | "edit" | "execute"))
        };
        compatible.then_some(tool)
    }

    fn named(name: &str) -> Option<Self> {
        match name {
            "web_search" | "WebSearch" | "Web search" | "Web Search" => Some(Self::WebSearch),
            "x_search" | "XSearch" | "X search" | "X Search" => Some(Self::XSearch),
            "image_gen" => Some(Self::ImageGen),
            "image_edit" => Some(Self::ImageEdit),
            "image_to_video" => Some(Self::ImageToVideo),
            "reference_to_video" => Some(Self::ReferenceToVideo),
            _ => None,
        }
    }

    fn media_variant(call: &Value) -> Option<Self> {
        ["rawOutput", "rawInput"].into_iter().find_map(|field| {
            let value = &call[field];
            match value["type"].as_str().or_else(|| value["variant"].as_str())? {
                "ImageGen" => Some(Self::ImageGen),
                "ImageEdit" => Some(Self::ImageEdit),
                "ImageToVideo" => Some(Self::ImageToVideo),
                "ReferenceToVideo" => Some(Self::ReferenceToVideo),
                _ => None,
            }
        })
    }

    pub(super) fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::WebSearch => ("grok.web_search", "Search the web"),
            Self::XSearch => ("grok.x_search", "Search X"),
            Self::ImageGen => ("grok.image_gen", "Generate an image"),
            Self::ImageEdit => ("grok.image_edit", "Edit an image"),
            Self::ImageToVideo => ("grok.image_to_video", "Generate a video"),
            Self::ReferenceToVideo => ("grok.reference_to_video", "Generate a video"),
        }
    }

    pub(super) fn progress(self) -> Option<&'static str> {
        match self {
            Self::WebSearch => Some("Grok is searching the web."),
            Self::XSearch => Some("Grok is searching X."),
            _ => None,
        }
    }

    pub(super) fn input(self, call: &Value) -> Value {
        if self.progress().is_none() {
            return Value::Null;
        }
        let input = &call["rawInput"];
        let query = input["query"].as_str().or_else(|| input["pattern"].as_str()).map(str::trim);
        match query.filter(|q| !q.is_empty() && q.len() <= 240 && !q.chars().any(hidden)) {
            Some(query) => json!({ "query": query }),
            None => json!({}),
        }
    }

    pub(super) fn media_output(self, call: &Value, cwd: Option<&Path>, ok: bool) -> Option<Value> {
        let extensions = match self {
            Self::ImageGen | Self::ImageEdit => &["png", "jpg", "jpeg", "webp", "gif", "avif"][..],
            Self::ImageToVideo | Self::ReferenceToVideo => &["mp4", "webm", "mov"][..],
            _ => return None,
        };
        let file_name = if ok {
            call["rawOutput"]["path"].as_str().and_then(|p| file_name(p, cwd, extensions))
        } else {
            None
        };
        Some(json!({ "file_name": file_name }))
    }
}

fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Grok reports paths, not file identities. Keep only the name as inert display text.
fn file_name<'a>(raw: &'a str, cwd: Option<&Path>, extensions: &[&str]) -> Option<&'a str> {
    if raw.len() > 2048
        || raw.ends_with(['/', '\\'])
        || raw.chars().any(hidden)
        || raw.contains(['%', '?', '#', '<', '>', '"', '|', '*'])
    {
        return None;
    }
    let path = Path::new(raw);
    let path = if path.is_absolute() { path.strip_prefix(cwd?).ok()? } else { path };
    let relative = path.to_str()?;
    if relative.contains(':') || !cfg!(windows) && relative.contains('\\') {
        return None;
    }
    if !path.components().all(|p| matches!(p, Component::Normal(_))) {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    let extension = path.extension()?.to_str()?;
    (name.len() <= 160 && name == name.trim() && extensions.iter().any(|e| e.eq_ignore_ascii_case(extension)))
        .then_some(name)
}
