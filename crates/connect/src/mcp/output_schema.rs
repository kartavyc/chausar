//! Validate the output vocabulary we can enforce locally. Reject unsupported assertions
//! instead of silently accepting an answer under a weaker schema.

use regex::{Regex, RegexBuilder};
use serde_json::{Number, Value};
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
};

const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";
const MAX_DEPTH: usize = 32;
const MAX_SCHEMA: usize = 64 * 1024;
pub(super) const MAX_STRUCTURED: usize = 256 * 1024;

pub(super) struct Schema<'a> {
    root: &'a Value,
    patterns: HashMap<&'a str, Regex>,
}

impl<'a> Schema<'a> {
    pub(super) fn new(root: &'a Value) -> Option<Self> {
        if !root.is_object() || !super::result::fits_json(root, MAX_SCHEMA) {
            return None;
        }
        let mut schema = Self { root, patterns: HashMap::new() };
        let mut nodes = HashSet::new();
        let mut references = Vec::new();
        schema.inspect(root, 0, &mut nodes, &mut references)?;
        for reference in references {
            if !nodes.contains(&(std::ptr::from_ref(schema.reference(reference)?) as usize)) {
                return None;
            }
        }
        Some(schema)
    }

    // Only references into the advertised document. No retriever, URI resolution or fetch.
    // Definitions can reference each other. Evaluation has its own depth and work budget.
    fn reference(&self, reference: &str) -> Option<&'a Value> {
        let pointer = reference.strip_prefix('#')?;
        if pointer.is_empty() || pointer.starts_with('/') && !pointer.contains('%') {
            return self.root.pointer(pointer).filter(|value| value.is_object() || value.is_boolean());
        }
        None
    }

    fn inspect(
        &mut self,
        schema: &'a Value,
        depth: usize,
        nodes: &mut HashSet<usize>,
        references: &mut Vec<&'a str>,
    ) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        nodes.insert(std::ptr::from_ref(schema) as usize);
        if schema.is_boolean() {
            return Some(());
        }
        for (key, value) in schema.as_object()? {
            match key.as_str() {
                "$schema" if depth == 0 && value.as_str()?.trim_end_matches('#') == DRAFT => (),
                // No nested schema resources. A root identifier does not change local references.
                "$id" if depth == 0 && value.is_string() => (),
                "$ref" => references.push(value.as_str()?),
                "$defs" | "definitions" | "properties" => {
                    for child in value.as_object()?.values() {
                        self.inspect(child, depth + 1, nodes, references)?;
                    }
                }
                "additionalProperties" | "items" | "not" => {
                    self.inspect(value, depth + 1, nodes, references)?
                }
                "allOf" | "anyOf" | "oneOf" | "prefixItems" => {
                    let children = value.as_array()?.as_slice();
                    if children.is_empty() {
                        return None;
                    }
                    for child in children {
                        self.inspect(child, depth + 1, nodes, references)?;
                    }
                }
                "type" if value.as_str().is_some_and(known_type) => (),
                "type" if strings(value, known_type) => (),
                "required" if strings(value, |_| true) || value.as_array()?.is_empty() => (),
                "enum" if value.as_array().is_some_and(|a| !a.is_empty()) => (),
                "const" => (),
                "minItems" | "maxItems" | "minLength" | "maxLength" | "minProperties" | "maxProperties"
                    if value.as_u64().is_some() =>
                {
                    ()
                }
                "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" if value.is_number() => (),
                "pattern" => {
                    let pattern = value.as_str()?;
                    if pattern.len() > 512
                        || self.patterns.len() == 32 && !self.patterns.contains_key(pattern)
                    {
                        return None;
                    }
                    if !self.patterns.contains_key(pattern) {
                        let regex = compile_pattern(pattern)?;
                        self.patterns.insert(pattern, regex);
                    }
                }
                // These are annotations in the supported draft. They do not change acceptance.
                "title" | "description" | "$comment" | "default" | "examples" | "deprecated" | "readOnly"
                | "writeOnly" | "format" | "contentMediaType" | "contentEncoding" => (),
                k if k.starts_with("x-") => (),
                _ => return None,
            }
        }
        Some(())
    }

    pub(super) fn accepts(&self, value: &Value) -> bool {
        self.matches(self.root, value, 0, &mut 1_000_000) == Some(true)
    }

    fn matches(&self, schema: &'a Value, value: &Value, depth: usize, fuel: &mut usize) -> Option<bool> {
        if depth > MAX_DEPTH {
            return None;
        }
        spend(fuel, 1)?;
        if let Some(accepts) = schema.as_bool() {
            return Some(accepts);
        }
        let object = schema.as_object()?;
        for (key, constraint) in object {
            spend(fuel, 1)?;
            let passes = match key.as_str() {
                "$ref" => self.matches(self.reference(constraint.as_str()?)?, value, depth + 1, fuel)?,
                "type" => constraint.as_str().map_or_else(
                    || {
                        constraint.as_array().is_some_and(|types| {
                            types.iter().any(|kind| has_type(value, kind.as_str().unwrap_or_default()))
                        })
                    },
                    |kind| has_type(value, kind),
                ),
                "not" => !self.matches(constraint, value, depth + 1, fuel)?,
                key @ ("allOf" | "anyOf" | "oneOf") => {
                    let schemas = constraint.as_array()?;
                    let mut matches = 0;
                    for child in schemas {
                        matches += usize::from(self.matches(child, value, depth + 1, fuel)?);
                    }
                    match key {
                        "allOf" => matches == schemas.len(),
                        "anyOf" => matches > 0,
                        _ => matches == 1,
                    }
                }
                "const" => same(value, constraint, fuel)?,
                "enum" => {
                    let mut found = false;
                    for candidate in constraint.as_array()? {
                        if same(value, candidate, fuel)? {
                            found = true;
                            break;
                        }
                    }
                    found
                }
                "required" if value.is_object() => {
                    let fields = constraint.as_array()?;
                    spend(fuel, fields.len())?;
                    fields.iter().all(|key| key.as_str().is_some_and(|key| value.get(key).is_some()))
                }
                "properties" if value.is_object() => {
                    for (key, child) in constraint.as_object()? {
                        spend(fuel, 1)?;
                        if let Some(item) = value.get(key)
                            && !self.matches(child, item, depth + 1, fuel)?
                        {
                            return Some(false);
                        }
                    }
                    true
                }
                "additionalProperties" if value.is_object() => {
                    for (key, item) in value.as_object()? {
                        spend(fuel, 1)?;
                        if schema["properties"].get(key).is_none()
                            && !self.matches(constraint, item, depth + 1, fuel)?
                        {
                            return Some(false);
                        }
                    }
                    true
                }
                "prefixItems" if value.is_array() => {
                    for (child, item) in constraint.as_array()?.iter().zip(value.as_array()?) {
                        if !self.matches(child, item, depth + 1, fuel)? {
                            return Some(false);
                        }
                    }
                    true
                }
                "items" if value.is_array() => {
                    let prefix = schema["prefixItems"].as_array().map_or(0, Vec::len);
                    for item in value.as_array()?.iter().skip(prefix) {
                        if !self.matches(constraint, item, depth + 1, fuel)? {
                            return Some(false);
                        }
                    }
                    true
                }
                "pattern" if value.is_string() => {
                    let text = value.as_str()?;
                    spend(fuel, text.len())?;
                    self.patterns.get(constraint.as_str()?)?.is_match(text)
                }
                key @ ("minLength" | "maxLength") if value.is_string() => {
                    let text = value.as_str()?;
                    spend(fuel, text.len())?;
                    within(key, text.chars().count(), constraint)?
                }
                key @ ("minItems" | "maxItems") if value.is_array() => {
                    within(key, value.as_array()?.len(), constraint)?
                }
                key @ ("minProperties" | "maxProperties") if value.is_object() => {
                    within(key, value.as_object()?.len(), constraint)?
                }
                key @ ("minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum")
                    if value.is_number() =>
                {
                    let order = compare(value.as_number()?, constraint.as_number()?)?;
                    match key {
                        "minimum" => order != Ordering::Less,
                        "maximum" => order != Ordering::Greater,
                        "exclusiveMinimum" => order == Ordering::Greater,
                        _ => order == Ordering::Less,
                    }
                }
                _ => true,
            };
            if !passes {
                return Some(false);
            }
        }
        Some(true)
    }
}

pub(super) fn fits(value: &Value) -> bool {
    super::result::fits_json(value, MAX_STRUCTURED)
}

fn compile_pattern(pattern: &str) -> Option<Regex> {
    // Use the common ASCII regex subset: Rust shorthand classes, wildcards
    // and extensions otherwise have different semantics from ECMA-262.
    if !pattern.is_ascii() || ["(?", "&&", "--", "~~", "[["].iter().any(|token| pattern.contains(token)) {
        return None;
    }
    let mut escaped = false;
    for ch in pattern.bytes() {
        if escaped {
            if !b"dwtfnr\\.^$*+?()[]{}|-/".contains(&ch) {
                return None;
            }
            escaped = false;
        } else if ch == b'\\' {
            escaped = true;
        } else if ch == b'.' {
            return None;
        }
    }
    RegexBuilder::new(pattern).unicode(false).size_limit(64 * 1024).build().ok()
}

fn strings(value: &Value, allowed: impl Fn(&str) -> bool) -> bool {
    value.as_array().is_some_and(|a| !a.is_empty() && a.iter().all(|v| v.as_str().is_some_and(&allowed)))
}

fn known_type(kind: &str) -> bool {
    matches!(kind, "null" | "boolean" | "object" | "array" | "number" | "integer" | "string")
}

fn has_type(value: &Value, kind: &str) -> bool {
    match kind {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        "number" => value.is_number(),
        "integer" => value.as_f64().is_some_and(|n| n.fract() == 0.0),
        "string" => value.is_string(),
        _ => false,
    }
}

fn within(key: &str, len: usize, constraint: &Value) -> Option<bool> {
    let len = len as u64;
    let limit = constraint.as_u64()?;
    Some(if key.starts_with("min") { len >= limit } else { len <= limit })
}

fn spend(fuel: &mut usize, amount: usize) -> Option<()> {
    *fuel = fuel.checked_sub(amount)?;
    Some(())
}

fn integer(number: &Number) -> Option<i128> {
    number.as_i64().map(i128::from).or_else(|| number.as_u64().map(i128::from))
}

fn compare(a: &Number, b: &Number) -> Option<Ordering> {
    match (integer(a), integer(b)) {
        (Some(a), Some(b)) => Some(a.cmp(&b)),
        (Some(a), None) => compare_int_float(a, b.as_f64()?),
        (None, Some(b)) => compare_int_float(b, a.as_f64()?).map(Ordering::reverse),
        (None, None) => a.as_f64()?.partial_cmp(&b.as_f64()?),
    }
}

fn compare_int_float(a: i128, b: f64) -> Option<Ordering> {
    // Every stored integer is at most u64. Saturation beyond i128 preserves its ordering.
    Some(a.cmp(&(b as i128)).then_with(|| 0.0_f64.partial_cmp(&b.fract()).unwrap_or(Ordering::Equal)))
}

fn same(a: &Value, b: &Value, fuel: &mut usize) -> Option<bool> {
    spend(fuel, 1)?;
    match (a, b) {
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (left, right) in a.iter().zip(b) {
                if !same(left, right, fuel)? {
                    return Some(false);
                }
            }
            Some(true)
        }
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() => {
            for (key, left) in a {
                spend(fuel, key.len())?;
                let Some(right) = b.get(key) else { return Some(false) };
                if !same(left, right, fuel)? {
                    return Some(false);
                }
            }
            Some(true)
        }
        (Value::String(a), Value::String(b)) => {
            spend(fuel, a.len().min(b.len()))?;
            Some(a == b)
        }
        (Value::Number(a), Value::Number(b)) => Some(compare(a, b)? == Ordering::Equal),
        _ => Some(a == b),
    }
}
