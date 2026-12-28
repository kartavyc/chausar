//! Values the tool input checker can infer without running a template.

use super::Check;
use crate::expr;
use crate::shape::{self, Look, Shape};
use minijinja::machinery::{ast, parse_expr};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) enum Input {
    Unknown,
    Scalar(Value),
    Array(Vec<Input>),
    Object(BTreeMap<String, Input>),
    Known(Shape, String),
    Either(Vec<Input>),
}

impl Input {
    pub(super) fn read(c: &Check<'_>, step: usize, value: &Value) -> Self {
        match value {
            Value::String(s) if expr::is_template(s) => match expr::single(s) {
                Some(x) => parse_expr(x).map_or(Self::Unknown, |x| infer(c, step, &x)),
                None => Self::kind("string"),
            },
            Value::Array(a) => Self::Array(a.iter().map(|v| Self::read(c, step, v)).collect()),
            Value::Object(o) => {
                Self::Object(o.iter().map(|(k, v)| (k.clone(), Self::read(c, step, v))).collect())
            }
            _ => Self::Scalar(value.clone()),
        }
    }

    fn literal(value: Value) -> Self {
        match value {
            Value::Array(a) => Self::Array(a.into_iter().map(Self::literal).collect()),
            Value::Object(o) => Self::Object(o.into_iter().map(|(k, v)| (k, Self::literal(v))).collect()),
            other => Self::Scalar(other),
        }
    }

    fn kind(kind: &str) -> Self {
        Self::Known(Shape::new(json!({"type": kind}), false), "this expression".into())
    }

    fn arithmetic() -> Self {
        // A non-finite result serializes to JSON null.
        Self::Known(Shape::new(json!({"type": ["number", "null"]}), false), "this expression".into())
    }

    fn numeric(&self) -> bool {
        match self {
            Self::Scalar(v) => v.is_number(),
            Self::Known(s, _) => s
                .types()
                .is_some_and(|types| types.iter().all(|t| matches!(t.as_str(), "integer" | "number"))),
            _ => false,
        }
    }

    fn without_null(self) -> Option<Self> {
        match self {
            Self::Scalar(Value::Null) => None,
            Self::Known(s, source) => {
                let mut schema = s.schema().clone();
                if schema.get("type") == Some(&json!("null")) || schema.get("const") == Some(&Value::Null) {
                    return None;
                }
                if let Value::Object(properties) = &mut schema {
                    properties.remove("nullable");
                }
                if let Some(Value::Array(types)) = schema.get_mut("type") {
                    types.retain(|t| t != "null");
                    if types.is_empty() {
                        return None;
                    }
                }
                if let Some(Value::Array(values)) = schema.get_mut("enum") {
                    values.retain(|v| !v.is_null());
                    if values.is_empty() {
                        return None;
                    }
                }
                Some(Self::Known(s.child(schema), source))
            }
            Self::Either(values) => {
                let remaining: Vec<_> = values.into_iter().filter_map(Self::without_null).collect();
                (!remaining.is_empty()).then_some(Self::Either(remaining))
            }
            other => Some(other),
        }
    }
}

fn infer(c: &Check<'_>, step: usize, x: &ast::Expr<'_>) -> Input {
    use ast::{BinOpKind, Expr, UnaryOpKind};
    if let Some(value) = x.as_const().and_then(|v| serde_json::to_value(v).ok()) {
        return Input::literal(value);
    }
    let read = |x: &ast::Expr<'_>| infer(c, step, x);
    match x {
        Expr::Var(_) | Expr::GetAttr(_) | Expr::GetItem(_) => lookup(c, step, x),
        Expr::List(list) => Input::Array(list.items.iter().map(read).collect()),
        Expr::Tuple(tuple) => Input::Array(tuple.items.iter().map(read).collect()),
        Expr::Map(map) => {
            let mut entries = BTreeMap::new();
            for (k, v) in map.keys.iter().zip(&map.values) {
                let Some(key) = k.as_const() else { return Input::kind("object") };
                // An expression can construct maps with non-text keys that JSON cannot represent.
                let Some(key) = key.as_str() else { return Input::kind("object") };
                entries.insert(key.to_string(), read(v));
            }
            Input::Object(entries)
        }
        Expr::Test(_) | Expr::Compare(_) => Input::kind("boolean"),
        Expr::UnaryOp(op) => match op.op {
            UnaryOpKind::Not => Input::kind("boolean"),
            UnaryOpKind::Neg => Input::arithmetic(),
        },
        Expr::BinOp(op) => match op.op {
            BinOpKind::Eq
            | BinOpKind::Ne
            | BinOpKind::Lt
            | BinOpKind::Lte
            | BinOpKind::Gt
            | BinOpKind::Gte
            | BinOpKind::In => Input::kind("boolean"),
            BinOpKind::Concat => Input::kind("string"),
            BinOpKind::Sub | BinOpKind::Div | BinOpKind::FloorDiv | BinOpKind::Rem | BinOpKind::Pow => {
                Input::arithmetic()
            }
            BinOpKind::Add | BinOpKind::Mul if read(&op.left).numeric() && read(&op.right).numeric() => {
                Input::arithmetic()
            }
            BinOpKind::ScAnd | BinOpKind::ScOr => Input::Either(vec![read(&op.left), read(&op.right)]),
            _ => Input::Unknown,
        },
        Expr::IfExpr(branch) => {
            let otherwise = || branch.false_expr.as_ref().map_or(Input::Unknown, read);
            match branch.test_expr.as_const() {
                Some(v) if v.is_true() => read(&branch.true_expr),
                Some(_) => otherwise(),
                None => Input::Either(vec![read(&branch.true_expr), otherwise()]),
            }
        }
        Expr::Filter(filter) => match filter.name {
            "default" | "d" => {
                let fallback = match filter.args.first() {
                    Some(ast::CallArg::Pos(v)) => read(v),
                    None => Input::literal(json!("")),
                    _ => Input::Unknown,
                };
                match filter.expr.as_ref().map_or(Input::Unknown, read).without_null() {
                    None => fallback,
                    Some(value) => Input::Either(vec![value, fallback]),
                }
            }
            "length" | "count" => Input::kind("integer"),
            "int" if filter.args.is_empty() => Input::kind("integer"),
            "float" if filter.args.is_empty() => Input::arithmetic(),
            "string" | "lower" | "upper" | "title" | "capitalize" | "trim" | "replace" | "join"
            | "tojson" | "money" | "date" | "plus" => Input::kind("string"),
            "list" | "items" | "sort" | "dictsort" | "map" | "select" | "reject" | "selectattr"
            | "rejectattr" | "unique" => Input::kind("array"),
            _ => Input::Unknown,
        },
        _ => Input::Unknown,
    }
}

fn lookup(c: &Check<'_>, step: usize, x: &ast::Expr<'_>) -> Input {
    fn segments(x: &ast::Expr<'_>, parts: &mut Vec<String>) -> Option<()> {
        use ast::Expr;
        let part = match x {
            Expr::Var(v) => v.id.to_string(),
            Expr::GetAttr(g) => {
                segments(&g.expr, parts)?;
                g.name.to_string()
            }
            Expr::GetItem(g) => {
                segments(&g.expr, parts)?;
                let key = serde_json::to_value(g.subscript_expr.as_const()?).ok()?;
                match key {
                    Value::String(s) if !s.contains('.') => s,
                    Value::Number(n) if n.is_u64() => n.to_string(),
                    _ => return None,
                }
            }
            _ => return None,
        };
        parts.push(part);
        Some(())
    }
    let mut parts = Vec::new();
    if segments(x, &mut parts).is_none() {
        return Input::Unknown;
    }
    if let [root, key, rest @ ..] = parts.as_slice()
        && root == "settings"
        && let Some(start) = c.plan.def.settings.values.get(key)
    {
        let value = rest.iter().try_fold(start, |v, key| match v {
            Value::Array(a) => key.parse::<usize>().ok().and_then(|i| a.get(i)),
            _ => v.get(key),
        });
        if let Some(value) = value {
            return Input::literal(value.clone());
        }
    }
    let path = parts.join(".");
    match shape::at(c.plan, step, &path, c.cat) {
        Look::Known(s) => Input::Known(s, c.friendly(&path)),
        _ => Input::Unknown,
    }
}

pub(super) fn has_fallback(text: &str) -> bool {
    fn found(x: &ast::Expr<'_>) -> bool {
        match x {
            ast::Expr::Filter(f) => matches!(f.name, "default" | "d") || f.expr.as_ref().is_some_and(found),
            _ => false,
        }
    }
    text.contains("default(")
        || expr::single(text).and_then(|x| parse_expr(x).ok()).is_some_and(|x| found(&x))
}
