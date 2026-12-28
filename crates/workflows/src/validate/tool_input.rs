//! Check what can be known about a tool call after expressions and input conversions.

use super::{Check, ProblemCode, Tool, input_expr::Input, keyed};
use crate::shape::{self, Shape};
use serde_json::Value;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn check(c: &mut Check<'_>, step: usize, path: &str, tool: &Tool, value: &Value) {
    let want = Shape::new(tool.spec.input_schema.clone(), true);
    let mut input = Input::read(c, step, value);
    if path != "input" && matches!(input, Input::Scalar(Value::Null)) {
        input = Input::Object(BTreeMap::new());
    }
    let checker = Checker { remaining: Cell::new(4096), root: path, autokey: keyed(&tool.spec) };
    for issue in checker.compare(&input, &want, &want, path, 0) {
        c.error(issue.code, step, &issue.path, issue.message, issue.fix);
    }
    // Exact tool inputs used to show unused settings as warnings. Maps and alternatives
    // can use keys outside the properties of any one object.
    let schema = want.reference().unwrap_or_else(|| want.clone());
    let schema = schema.schema();
    if tool.exact
        && let Input::Object(input) = &input
        && let Some(props) = schema.get("properties").and_then(Value::as_object).filter(|p| !p.is_empty())
        && !["anyOf", "oneOf", "allOf", "patternProperties"].iter().any(|k| schema.get(k).is_some())
        && schema.get("additionalProperties").is_none_or(|s| s == &Value::Bool(false))
    {
        for key in input.keys().filter(|k| !props.contains_key(*k)) {
            c.warn(
                ProblemCode::UnknownInput,
                step,
                &format!("{path}.{key}"),
                format!("\"{}\" does not use \"{key}\".", tool.spec.title),
                "Remove it.",
            );
        }
    }
}

struct Issue {
    path: String,
    code: ProblemCode,
    message: String,
    fix: String,
}

struct Checker<'a> {
    remaining: Cell<usize>,
    root: &'a str,
    autokey: bool,
}

impl Checker<'_> {
    fn compare(&self, input: &Input, want: &Shape, fit: &Shape, path: &str, depth: usize) -> Vec<Issue> {
        if depth > 32 || self.remaining.get() == 0 {
            return vec![];
        }
        self.remaining.set(self.remaining.get() - 1);
        let schema = want.schema();
        if schema == &Value::Bool(true) || matches!(input, Input::Unknown) {
            return vec![];
        }
        if schema == &Value::Bool(false) {
            return vec![Issue {
                path: path.into(),
                code: ProblemCode::WrongType,
                message: "This input does not accept a value here.".into(),
                fix: "Remove this value.".into(),
            }];
        }
        let check = |input: &Input, want: &Shape| self.compare(input, want, fit, path, depth + 1);
        if let Input::Either(values) = input {
            return alternatives(values.iter().map(|value| check(value, want)), path);
        }
        if let Input::Known(have, source) = input {
            if let Some(reference) = have.reference() {
                return check(&Input::Known(reference, source.clone()), want);
            }
            for composition in ["anyOf", "oneOf"] {
                if let Some(branches) = have.schema().get(composition).and_then(Value::as_array) {
                    return alternatives(
                        branches
                            .iter()
                            .map(|v| check(&Input::Known(have.child(v.clone()), source.clone()), want)),
                        path,
                    );
                }
            }
            if let Some(values) = scalar_choices(have.schema()) {
                return alternatives(values.map(|v| check(&Input::Scalar(v.clone()), want)), path);
            }
        }

        let mut issues = vec![];
        if let Some(reference) = want.reference() {
            issues.extend(check(input, &reference));
        }
        for composition in ["anyOf", "oneOf", "allOf"] {
            if let Some(branches) = schema.get(composition).and_then(Value::as_array) {
                let checks = branches.iter().map(|v| check(input, &want.child(v.clone())));
                if composition == "allOf" {
                    issues.extend(checks.flatten());
                } else {
                    issues.extend(alternatives(checks, path));
                }
            }
        }
        let types = declared_types(schema);
        let scalar = match input {
            Input::Scalar(v) => {
                let mut fitted = v.clone();
                fit.fit(&mut fitted);
                Some(fitted)
            }
            _ => None,
        };
        let (actual, source) = match input {
            Input::Object(_) => (Some(kinds("object")), "this value"),
            Input::Array(_) => (Some(kinds("array")), "this value"),
            Input::Scalar(_) => (scalar.as_ref().map(|v| kinds(shape::type_of(v))), "this value"),
            Input::Known(have, source) => {
                (declared_types(have.schema()).map(|types| fitted_types(types, fit)), source.as_str())
            }
            Input::Either(_) | Input::Unknown => (None, "this value"),
        };
        let choices = scalar_choices(schema);
        let expected =
            types.or_else(|| choices.clone().map(|v| v.map(|v| shape::type_of(v).into()).collect()));
        if let (Some(want), Some(have)) = (&expected, &actual)
            && !have.iter().any(|h| {
                want.contains(h)
                    || (h == "integer" && want.contains("number"))
                    || (h == "number"
                        && want.contains("integer")
                        && scalar.as_ref().is_none_or(|v| v.as_f64().is_some_and(|n| n.fract() == 0.0)))
            })
        {
            issues.push(Issue {
                path: path.into(),
                code: ProblemCode::WrongType,
                message: format!("This input needs {}, but {source} gives {}.", words(want), words(have)),
                fix: "Choose a different value for this input.".into(),
            });
            return issues;
        }
        if let Some(choices) = choices
            && let Some(actual) = &scalar
        {
            let choices: Vec<_> = choices.collect();
            if !choices.iter().any(|v| {
                *v == actual || (actual.is_number() && v.is_number() && actual.as_f64() == v.as_f64())
            }) {
                issues.push(Issue {
                    path: path.into(),
                    code: ProblemCode::WrongType,
                    message: "This input does not accept the value given.".into(),
                    fix: format!(
                        "Choose one of: {}.",
                        choices.iter().take(8).map(ToString::to_string).collect::<Vec<_>>().join(", ")
                    ),
                });
            }
        }
        let only = |kind: &str| actual.as_ref().is_some_and(|types| types.len() == 1 && types.contains(kind));
        match input {
            Input::Object(fields) => {
                for key in required(schema) {
                    if !fields.contains_key(key) && !(self.autokey && path == self.root && key == "key") {
                        issues.push(missing(path, key, schema));
                    }
                }
                let fitted = object_fit(fit);
                for (key, value) in fields {
                    if self.autokey && path == self.root && key == "key" {
                        continue;
                    }
                    if let Some(field) = property(schema, key) {
                        issues.extend(self.compare(
                            value,
                            &want.child(field.clone()),
                            fitted.get(key).unwrap_or(&Shape::any()),
                            &format!("{path}.{key}"),
                            depth + 1,
                        ));
                    }
                }
            }
            Input::Array(values) => {
                let fit = array_fit(fit);
                for (index, value) in values.iter().enumerate() {
                    if let Some(item) = item(schema, index) {
                        issues.extend(self.compare(
                            value,
                            &want.child(item.clone()),
                            &fit,
                            &format!("{path}.{index}"),
                            depth + 1,
                        ));
                    }
                }
            }
            Input::Known(have, source) if only("object") => {
                let h = have.schema();
                let required_here: BTreeSet<_> = required(schema).collect();
                let fits = object_fit(fit);
                if h.get("additionalProperties") == Some(&Value::Bool(false))
                    && h.get("patternProperties").is_none()
                {
                    for &key in &required_here {
                        if property(h, key).is_none() && !(self.autokey && path == self.root && key == "key")
                        {
                            issues.push(missing(path, key, schema));
                        }
                    }
                }
                let from_required = required(h).collect::<BTreeSet<_>>();
                for key in from_required.union(&required_here) {
                    if self.autokey && path == self.root && *key == "key" {
                        continue;
                    }
                    let (Some(from), Some(to)) = (property(h, key), property(schema, key)) else { continue };
                    issues.extend(self.compare(
                        &Input::Known(have.child(from.clone()), source.clone()),
                        &want.child(to.clone()),
                        fits.get(*key).unwrap_or(&Shape::any()),
                        &format!("{path}.{key}"),
                        depth + 1,
                    ));
                }
            }
            Input::Known(have, source) if only("array") => {
                let first = [have.schema(), schema]
                    .iter()
                    .any(|s| s.get("minItems").and_then(Value::as_u64).is_some_and(|n| n > 0));
                if first && let (Some(from), Some(to)) = (item(have.schema(), 0), item(schema, 0)) {
                    issues.extend(self.compare(
                        &Input::Known(have.child(from.clone()), source.clone()),
                        &want.child(to.clone()),
                        &array_fit(fit),
                        &format!("{path}.0"),
                        depth + 1,
                    ));
                }
            }
            _ => {}
        }
        issues
    }
}

// A union only fails when no alternative can accept the value. Prefer a diagnostic about
// a nested field over the type of its container when an alternative recognized that container.
fn alternatives(checks: impl Iterator<Item = Vec<Issue>>, path: &str) -> Vec<Issue> {
    let mut best: Option<Vec<Issue>> = None;
    let rank = |issues: &[Issue]| (issues.iter().all(|issue| issue.path == path), issues.len());
    for issues in checks {
        if issues.is_empty() {
            return issues;
        }
        if best.as_ref().is_none_or(|best| rank(&issues) < rank(best)) {
            best = Some(issues);
        }
    }
    best.unwrap_or_default()
}

fn missing(path: &str, key: &str, schema: &Value) -> Issue {
    let about = schema.get("properties").and_then(|v| v.get(key)).and_then(|v| v.get("description"));
    let about = about.and_then(Value::as_str).map(|d| format!(" {d}")).unwrap_or_default();
    Issue {
        path: format!("{path}.{key}"),
        code: ProblemCode::MissingInput,
        message: format!("\"{}\" is missing.", shape::title_case(key)),
        fix: format!("Fill it in or choose a value from an earlier step.{about}"),
    }
}

fn required(schema: &Value) -> impl Iterator<Item = &str> {
    schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
}

fn property<'a>(schema: &'a Value, key: &str) -> Option<&'a Value> {
    schema.get("properties").and_then(|v| v.get(key)).or_else(|| {
        // With patterns, a key may be handled by one of them rather than by additionalProperties.
        if schema.get("patternProperties").is_some() {
            return None;
        }
        schema.get("additionalProperties").filter(|s| s.is_object())
    })
}

fn item(schema: &Value, index: usize) -> Option<&Value> {
    if let Some(prefix) = schema.get("prefixItems").and_then(Value::as_array)
        && let Some(item) = prefix.get(index)
    {
        return Some(item);
    }
    match schema.get("items")? {
        Value::Array(items) => items.get(index).or_else(|| schema.get("additionalItems")),
        item => Some(item),
    }
}

fn scalar_choices(schema: &Value) -> Option<impl Iterator<Item = &Value> + Clone> {
    let values = if let Some(value) = schema.get("const") {
        std::slice::from_ref(value)
    } else {
        schema.get("enum")?.as_array()?.as_slice()
    };
    values.iter().all(|v| !v.is_array() && !v.is_object()).then(|| values.iter())
}

fn declared_types(schema: &Value) -> Option<BTreeSet<String>> {
    let mut types = match schema.get("type")? {
        Value::String(s) => Some(kinds(s)),
        Value::Array(types) => types.iter().map(|v| v.as_str().map(str::to_owned)).collect(),
        _ => None,
    }?;
    if schema.get("nullable").and_then(Value::as_bool) == Some(true) {
        types.insert("null".into());
    }
    Some(types)
}

fn kinds(kind: &str) -> BTreeSet<String> {
    BTreeSet::from([kind.to_string()])
}

fn words(types: &BTreeSet<String>) -> String {
    if types.contains("null") && types.len() > 1 {
        format!("{} or nothing", shape::words(types))
    } else {
        shape::words(types)
    }
}

fn object_fit(fit: &Shape) -> BTreeMap<String, Shape> {
    fit.types().map_or_else(BTreeMap::new, |_| fit.properties().into_iter().collect())
}

fn array_fit(fit: &Shape) -> Shape {
    fit.types().and_then(|_| fit.items()).unwrap_or_else(Shape::any)
}

fn fitted_types(mut have: BTreeSet<String>, fit: &Shape) -> BTreeSet<String> {
    let Some(want) = fit.types() else { return have };
    if want.contains("string") {
        let number = !want.contains("number")
            && !want.contains("integer")
            && (have.remove("integer") | have.remove("number"));
        let boolean = !want.contains("boolean") && have.remove("boolean");
        if number || boolean {
            have.insert("string".into());
        }
    } else if have.contains("string") {
        // It remains text if the string cannot be parsed. Its value is only known at run time.
        have.extend(want.into_iter().filter(|t| matches!(t.as_str(), "number" | "integer" | "boolean")));
    }
    have
}
