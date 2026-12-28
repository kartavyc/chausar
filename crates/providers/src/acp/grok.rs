//! Display observations from Grok's native tools. These values never authorize a tool or open a file.

use serde_json::{Value, json};
use std::path::{Component, Path};

pub(super) const ID: &str = "grok";

#[derive(Clone, Copy)]
pub(super) enum Tool {
    FileSearch,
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
        let kind = call["kind"].as_str();
        let named = if let Some(name) = name {
            Self::named(name)
        } else {
            explicit.and_then(Self::named).or_else(|| title.and_then(Self::named))
        };
        // Grok's grep sends ACP search arguments, even when its title is descriptive.
        let files = kind == Some("search")
            && (name == Some("grep")
                || name.is_none() && [title, explicit].into_iter().flatten().any(|s| !s.trim().is_empty()))
            && call["rawInput"]["pattern"].as_str().is_some_and(|s| !s.trim().is_empty())
            && call["rawInput"]["ServerName"].is_null();
        let tool =
            named.or_else(|| Self::media_variant(call)).or(previous).or(files.then_some(Self::FileSearch))?;
        let compatible = match tool {
            Self::FileSearch => kind == Some("search"),
            Self::WebSearch | Self::XSearch => matches!(kind, None | Some("other" | "search" | "fetch")),
            _ => matches!(kind, None | Some("other" | "edit" | "execute")),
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
            Self::FileSearch => ("search_files", "Search files"),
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
            Self::FileSearch => Some("Search files"),
            Self::WebSearch => Some("Grok is searching the web."),
            Self::XSearch => Some("Grok is searching X."),
            _ => None,
        }
    }

    pub(super) fn online_search(self) -> bool {
        matches!(self, Self::WebSearch | Self::XSearch)
    }

    pub(super) fn input(self, call: &Value) -> Value {
        let input = &call["rawInput"];
        let (field, value) = match self {
            Self::FileSearch => ("pattern", input["pattern"].as_str()),
            Self::WebSearch | Self::XSearch => {
                ("query", input["query"].as_str().or_else(|| input["pattern"].as_str()))
            }
            _ => return Value::Null,
        };
        match value.map(str::trim).filter(|q| !q.is_empty() && q.len() <= 240 && safe_text(q)) {
            Some(query) => json!({ (field): query }),
            None => json!({}),
        }
    }

    pub(super) fn media_output(self, call: &Value, cwd: Option<&Path>, ok: bool) -> Option<Media> {
        let extensions = match self {
            Self::ImageGen | Self::ImageEdit => &["png", "jpg", "jpeg", "webp", "gif", "avif"][..],
            Self::ImageToVideo | Self::ReferenceToVideo => &["mp4", "webm", "mov"][..],
            _ => return None,
        };
        let path = call["rawOutput"]["path"].as_str().filter(|p| !p.trim().is_empty());
        let file_name = path.filter(|_| ok).and_then(|p| file_name(p, cwd, extensions));
        let mut output = json!({ "file_name": file_name });
        let video = matches!(self, Self::ImageToVideo | Self::ReferenceToVideo);
        let input = &call["rawInput"];
        let ratio = match input["aspect_ratio"].as_str() {
            Some("1:1") => Some("square"),
            Some("16:9" | "3:2" | "4:3") => Some("landscape"),
            Some("9:16" | "2:3" | "3:4") => Some("portrait"),
            _ => None,
        };
        if let Some(ratio) = ratio {
            output["aspect_ratio"] = ratio.into();
        }
        if video {
            if let Some(resolution) = input["resolution_name"].as_str()
                && matches!(resolution.strip_suffix('p'), Some(n) if (3..=4).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
            {
                output["resolution"] = resolution.into();
            }
            if input["duration"].as_f64().is_some_and(|s| s > 0.0 && s.is_finite()) {
                output["duration"] = input["duration"].clone();
            }
        }
        // A completed ACP request may carry a generation error instead of a path.
        let detail = if !ok || path.is_none() { error_text(&call["content"]) } else { String::new() };
        Some(Media { ok: ok && detail.is_empty(), no_quota: video && zero_quota(&detail), output })
    }
}

pub(super) struct Media {
    pub ok: bool,
    pub no_quota: bool,
    pub output: Value,
}

// Inspect bounded text only. Provider diagnostics and media bytes never enter the result.
fn error_text(content: &Value) -> String {
    content
        .as_array()
        .into_iter()
        .flatten()
        .map(|block| block.get("content").filter(|v| v.is_object()).unwrap_or(block))
        .filter(|inner| inner["type"] == "text")
        .filter_map(|inner| inner["text"].as_str().map(str::trim))
        .filter(|s| !s.is_empty())
        .flat_map(|s| s.chars().chain([' ']))
        .take(2048)
        .collect()
}

fn zero_quota(detail: &str) -> bool {
    let number = |c: char| c.is_ascii_digit() || c == '.';
    let zero = detail.match_indices('/').any(|(at, _)| {
        detail[..at].trim_end().strip_suffix('0').is_some_and(|s| !s.ends_with(number))
            && detail[at + 1..].trim_start().strip_prefix('0').is_some_and(|s| !s.starts_with(number))
    });
    if !zero {
        return false;
    }
    let lower = detail.to_ascii_lowercase().replace(['-', '_'], " ");
    [
        "rate limit",
        "ratelimit",
        "requests per minute",
        "too many requests",
        "resource exhausted",
        "resourceexhausted",
        "resource has been exhausted",
    ]
    .iter()
    .any(|word| lower.contains(word))
        || lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "429")
}

fn safe_text(text: &str) -> bool {
    !text.chars().any(hidden) && crate::fault::scrub(text) == text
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
    (name.len() <= 160
        && name == name.trim()
        && safe_text(name)
        && extensions.iter().any(|e| e.eq_ignore_ascii_case(extension)))
    .then_some(name)
}
