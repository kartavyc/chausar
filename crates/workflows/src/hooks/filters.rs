//! The same predicate handles a signed request, a local submission and a read-only example.
use super::{HookCheck, HookFilter, MAX_BODY, github};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

fn path_key(path: &str) -> Option<String> {
    if path.len() > 256 {
        return None;
    }
    if path.starts_with('/') {
        // serde_json accepts stray tildes literally. Reject malformed escapes up front.
        let mut chars = path.chars();
        while let Some(c) = chars.next() {
            if c.is_control() || (c == '~' && !matches!(chars.next(), Some('0' | '1'))) {
                return None;
            }
        }
        Some(path.to_owned())
    } else {
        path.split('.')
            .all(|part| {
                !part.is_empty()
                    && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            })
            .then(|| format!("/{}", path.replace('.', "/")))
    }
}

pub(crate) fn valid(rules: &[HookFilter]) -> bool {
    if rules.len() > 16 {
        return false;
    }
    let mut paths = Vec::<String>::new();
    for rule in rules {
        let Some(path) = path_key(&rule.path) else { return false };
        let scalar = match &rule.equals {
            Value::String(text) => !text.trim().is_empty() && text.len() <= 512,
            // Keep integers exact across the desktop JSON boundary.
            Value::Number(n) => n.as_f64().is_some_and(|v| v.abs() <= 9_007_199_254_740_991.0),
            Value::Bool(_) | Value::Null => true,
            _ => false,
        };
        let overlaps =
            |a: &str, b: &str| a.strip_prefix(b).is_some_and(|s| s.is_empty() || s.starts_with('/'));
        if !scalar || paths.iter().any(|p| overlaps(p, &path) || overlaps(&path, p)) {
            return false;
        }
        paths.push(path);
    }
    true
}

#[derive(Serialize, JsonSchema, PartialEq, Debug)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum FilterPreview {
    Match,
    Missing { index: usize },
    Different { index: usize },
    InvalidFilters,
    InvalidJson,
}

fn compare(rules: &[HookFilter], body: &Value, event: Option<&github::Event<'_>>) -> FilterPreview {
    if !valid(rules) {
        return FilterPreview::InvalidFilters;
    }
    for (index, r) in rules.iter().enumerate() {
        let same = if let Some(found) = event.and_then(|e| e.matches(r)) {
            found
        } else {
            // Dotted paths have always addressed object keys only, even for numeric keys.
            let field = if r.path.starts_with('/') {
                body.pointer(&r.path)
            } else {
                r.path.split('.').try_fold(body, |at, key| at.get(key))
            };
            let Some(actual) = field else { return FilterPreview::Missing { index } };
            match (actual, &r.equals) {
                (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
                _ => actual == &r.equals,
            }
        };
        if !same {
            return FilterPreview::Different { index };
        }
    }
    FilterPreview::Match
}

pub(super) fn matches(rules: &[HookFilter], body: &Value, event: Option<&github::Event<'_>>) -> bool {
    compare(rules, body, event) == FilterPreview::Match
}

pub(crate) fn preview(check: HookCheck, rules: &[HookFilter], example: &str) -> Result<FilterPreview> {
    if example.len() > MAX_BODY {
        return Err(Error::invalid("The event is too large."));
    }
    let Ok(body) = serde_json::from_str(example) else { return Ok(FilterPreview::InvalidJson) };
    chausar_kernel::saved_signins::check_embedded(&body)?;
    let event = (check == HookCheck::BodySignature).then(|| github::Event::read(&body)).flatten();
    Ok(compare(rules, &body, event.as_ref()))
}
