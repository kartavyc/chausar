//! The tool definition, input and installation determine the routing headers
//! before the call leaves. None of these values become connection defaults.
mod http;

pub(super) use http::{HttpClient, call};

use super::{McpServer, McpTool, Transport, secret_option};
use base64::{Engine, prelude::BASE64_STANDARD};
use chausar_kernel::{Error, Facts, Result, shown};
use reqwest::header::{HeaderName, HeaderValue};
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

const PREFIX: &str = "mcp-param-";
const MAX_HEADERS: usize = 32;
const MAX_LINE: usize = 4 * 1024;
const MAX_TOTAL: usize = 8 * 1024;
const LINE_OVERHEAD: usize = 4; // Colon, space, and CRLF.

enum Kind {
    String,
    Integer,
    Boolean,
}

struct Field<'a> {
    path: Vec<&'a str>,
    name: HeaderName,
    kind: Kind,
}

fn bad_schema() -> Error {
    Error::invalid("This tool declares invalid routing headers.")
}

pub(super) fn changed() -> Error {
    Error::conflict("The tool's routing changed after it was agreed.")
}

fn reserved(name: &str) -> bool {
    secret_option(name)
        || ["mcp-", "proxy-", "sec-", "x-forwarded-"].iter().any(|p| name.starts_with(p))
        || name.split(['-', '_']).any(|part| matches!(part, "auth" | "jwt" | "cookie" | "cookie2"))
        || matches!(
            name,
            "accept"
                | "accept-encoding"
                | "connection"
                | "content-encoding"
                | "content-length"
                | "content-type"
                | "expect"
                | "forwarded"
                | "host"
                | "keep-alive"
                | "last-event-id"
                | "origin"
                | "referer"
                | "te"
                | "trailer"
                | "transfer-encoding"
                | "upgrade"
                | "user-agent"
                | "via"
                | "www-authenticate"
        )
}

fn fields<'a>(schema: &'a Value, configured: &BTreeMap<String, String>) -> Result<Vec<Field<'a>>> {
    // Only property paths identify one value in the tool input. Traverse other
    // schema positions to detect unsupported declarations, ignoring example data.
    let mut pending = vec![(schema, Some(Vec::<&str>::new()))];
    let mut fields = Vec::new();
    let mut names = HashSet::new();
    let mut bytes = 0;
    while let Some((node, path)) = pending.pop() {
        if path.as_ref().is_some_and(|p| p.len() > 64) {
            return Err(bad_schema());
        }
        if let Some(annotation) = node.get("x-mcp-header") {
            let path = path.as_ref().filter(|p| !p.is_empty()).ok_or_else(bad_schema)?;
            let suffix = annotation
                .as_str()
                .filter(|s| s.len() <= MAX_LINE - PREFIX.len() - LINE_OVERHEAD)
                .and_then(|s| HeaderName::from_bytes(s.as_bytes()).ok())
                .filter(|s| !reserved(s.as_str()))
                .ok_or_else(bad_schema)?;
            let name = HeaderName::try_from(format!("{PREFIX}{suffix}")).map_err(|_| bad_schema())?;
            let kind = match node.get("type").and_then(Value::as_str) {
                Some("string") => Kind::String,
                Some("integer") => Kind::Integer,
                Some("boolean") => Kind::Boolean,
                _ => return Err(bad_schema()),
            };
            bytes += name.as_str().len() + LINE_OVERHEAD;
            if fields.len() == MAX_HEADERS
                || bytes > MAX_TOTAL
                || !names.insert(name.clone())
                || configured.keys().any(|saved| name.as_str().eq_ignore_ascii_case(saved))
                || path.iter().any(|part| secret_option(part))
            {
                return Err(bad_schema());
            }
            fields.push(Field { path: path.clone(), name, kind });
        }
        let Some(object) = node.as_object() else { continue };
        for (key, child) in object {
            match key.as_str() {
                "properties" | "$defs" | "definitions" | "patternProperties" | "dependentSchemas"
                | "dependencies" => {
                    if let Some(children) = child.as_object() {
                        for (name, child) in children {
                            let child_path = path.as_ref().filter(|_| key == "properties").map(|p| {
                                let mut p = p.clone();
                                p.push(name.as_str());
                                p
                            });
                            pending.push((child, child_path));
                        }
                    }
                }
                "allOf" | "anyOf" | "oneOf" | "prefixItems" | "items" => {
                    if let Some(children) = child.as_array() {
                        pending.extend(children.iter().map(|child| (child, None)));
                    } else {
                        pending.push((child, None));
                    }
                }
                "not"
                | "if"
                | "then"
                | "else"
                | "contains"
                | "propertyNames"
                | "additionalProperties"
                | "unevaluatedItems"
                | "unevaluatedProperties"
                | "additionalItems"
                | "contentSchema" => {
                    pending.push((child, None));
                }
                _ => {}
            }
        }
    }
    fields.sort_unstable_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    Ok(fields)
}

pub(super) fn offered(s: &McpServer, schema: Option<&Value>) -> bool {
    match &s.transport {
        Transport::Http { headers, legacy_sse, .. } => schema
            .is_none_or(|schema| fields(schema, headers).is_ok_and(|names| !legacy_sse || names.is_empty())),
        _ => true,
    }
}

struct Argument<'a> {
    name: HeaderName,
    wire: HeaderValue,
    text: Cow<'a, str>,
}

pub(super) struct Parameters<'a> {
    url: &'a str,
    values: Vec<Argument<'a>>,
}

impl Parameters<'_> {
    pub(super) fn headers(&self) -> impl Iterator<Item = (HeaderName, HeaderValue)> + '_ {
        self.values.iter().map(|p| (p.name.clone(), p.wire.clone()))
    }

    pub(super) fn content(&self, s: &McpServer, t: &McpTool) -> String {
        let values: Vec<_> = self.values.iter().map(|p| (p.name.as_str(), p.text.as_ref())).collect();
        crate::content_hash(&json!([s.id, self.url, t.definition, values]))
    }
}

fn bad_value() -> Error {
    Error::invalid("A tool argument has the wrong type for its routing header.")
}

fn argument<'a>(args: Option<&'a Map<String, Value>>, field: &Field<'_>) -> Result<Option<Cow<'a, str>>> {
    let (first, rest) = field.path.split_first().ok_or_else(bad_schema)?;
    let mut value = args.and_then(|args| args.get(*first));
    for name in rest {
        value = match value.filter(|v| !v.is_null()) {
            Some(v) => v.as_object().ok_or_else(bad_value)?.get(*name),
            None => None,
        };
    }
    let Some(value) = value.filter(|v| !v.is_null()) else { return Ok(None) };
    let text = match field.kind {
        Kind::String => value.as_str().map(Cow::Borrowed),
        Kind::Boolean => value.as_bool().map(|v| Cow::Owned(v.to_string())),
        Kind::Integer => value
            .as_f64()
            .filter(|v| v.fract() == 0.0 && v.abs() <= 9_007_199_254_740_991.0)
            .map(|v| Cow::Owned((v as i64).to_string())),
    };
    text.map(Some).ok_or_else(bad_value)
}

pub(super) fn encode(text: &str, name: &HeaderName, total: &mut usize) -> Result<HeaderValue> {
    let escape = text.starts_with(' ')
        || text.ends_with(' ')
        || (text.starts_with("=?base64?") && text.ends_with("?="))
        || text.bytes().any(|b| !(0x20..=0x7e).contains(&b));
    let value_len =
        if escape { text.len().div_ceil(3).saturating_mul(4).saturating_add(10) } else { text.len() };
    let line = value_len.saturating_add(name.as_str().len() + LINE_OVERHEAD);
    if line > MAX_LINE || *total + line > MAX_TOTAL {
        return Err(Error::invalid("The tool's routing headers are too large."));
    }
    *total += line;
    let wire = if escape {
        HeaderValue::from_str(&format!("=?base64?{}?=", BASE64_STANDARD.encode(text)))
    } else {
        HeaderValue::from_str(text)
    };
    let mut wire = wire.map_err(|_| bad_value())?;
    wire.set_sensitive(true);
    Ok(wire)
}

pub(super) fn parameters<'a>(
    s: &'a McpServer,
    schema: &Value,
    args: Option<&'a Map<String, Value>>,
) -> Result<Option<Parameters<'a>>> {
    let Transport::Http { url, headers, legacy_sse } = &s.transport else { return Ok(None) };
    let fields = fields(schema, headers)?;
    if fields.is_empty() {
        return Ok(None);
    }
    // The legacy transport posts to a server-selected session endpoint.
    // Never silently omit required routing or forward it to that endpoint.
    if *legacy_sse {
        return Err(Error::invalid("Use Streamable HTTP for tools that require routing headers."));
    }
    let mut values = Vec::new();
    let mut bytes = 0;
    for field in fields {
        if let Some(text) = argument(args, &field)? {
            let wire = encode(&text, &field.name, &mut bytes)?;
            values.push(Argument { name: field.name, wire, text });
        }
    }
    Ok(Some(Parameters { url, values }))
}

pub(crate) fn review(s: &McpServer, t: &McpTool, input: &Value, facts: &mut Facts) {
    if t.name == super::email::BATCH && facts.unread.is_some() {
        return;
    }
    let p = match parameters(s, &t.input_schema, input.as_object()) {
        Ok(Some(p)) => p,
        Ok(None) => return,
        Err(e) => {
            facts.unread = Some(e);
            return;
        }
    };
    facts.content = Some(p.content(s, t));
    if p.values.is_empty() {
        return;
    }
    if facts.shown.is_empty() {
        facts.shown = shown::input_in_words(input);
    }
    facts.shown.push(shown::Shown::new("MCP address", p.url));
    // A provider can map session_id to a header with an unrelated name.
    let session = if t.name == super::email::BATCH { input["session_id"].as_str() } else { None };
    facts.shown.extend(p.values.into_iter().map(|p| {
        let text = if session == Some(p.text.as_ref()) { "[redacted]".into() } else { p.text.into_owned() };
        shown::Shown { written: true, ..shown::Shown::new(p.name.to_string(), text) }
    }));
}
