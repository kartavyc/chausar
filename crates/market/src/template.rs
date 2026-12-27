//! Message templates: `{{ expression }}`, `{{#if expression}}...{{else}}...{{/if}}` and
//! `{{#each list}}...{{/each}}` (with `item` inside). Strict: a missing value refuses to render
//! instead of sending a message with a hole in it.

use crate::expr::{self, Expr, V};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Text(String),
    Out { expr: Expr, src: String, line: usize, optional: bool },
    If { cond: Expr, yes: Vec<Node>, no: Vec<Node> },
    Each { list: Expr, src: String, line: usize, body: Vec<Node> },
}

/// A problem in a template, with the line inside the template where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateError {
    pub line: usize,
    pub message: String,
}

pub struct Template {
    nodes: Vec<Node>,
}

/// Blocks inside blocks, rounds of all loops together, and the size of one text. A template can be a
/// stranger's; a letter needs none of these.
const MAX_NESTING: usize = 8;
const MAX_ROUNDS: usize = 20_000;
const MAX_BYTES: usize = 2_000_000;

enum Tag {
    Out(String, usize),
    Open(&'static str, String, usize),
    Else(usize),
    Close(&'static str, usize),
}

fn tokens(src: &str) -> Result<Vec<Result<String, Tag>>, TemplateError> {
    let mut out = Vec::new();
    let mut rest = src;
    let mut line = 1;
    while let Some(i) = rest.find("{{") {
        if i > 0 {
            out.push(Ok(rest[..i].to_string()));
        }
        line += rest[..i].matches('\n').count();
        let after = &rest[i + 2..];
        let end =
            after.find("}}").ok_or(TemplateError { line, message: "a {{ is never closed with }}".into() })?;
        let inner = after[..end].trim().to_string();
        let tag = if let Some(c) = inner.strip_prefix("#if ") {
            Tag::Open("if", c.trim().into(), line)
        } else if let Some(c) = inner.strip_prefix("#each ") {
            Tag::Open("each", c.trim().into(), line)
        } else if inner == "else" {
            Tag::Else(line)
        } else if inner == "/if" {
            Tag::Close("if", line)
        } else if inner == "/each" {
            Tag::Close("each", line)
        } else if inner.starts_with('#') || inner.starts_with('/') {
            return Err(TemplateError { line, message: format!("{{{{{inner}}}}} is not a known block") });
        } else {
            Tag::Out(inner, line)
        };
        out.push(Err(tag));
        line += after[..end].matches('\n').count();
        rest = &after[end + 2..];
    }
    if !rest.is_empty() {
        out.push(Ok(rest.to_string()));
    }
    Ok(out)
}

fn compile(src: &str) -> Result<Vec<Node>, TemplateError> {
    // Stack of (kind, condition source, line, then-branch, else-branch, in-else).
    struct Frame {
        kind: &'static str,
        src: String,
        line: usize,
        yes: Vec<Node>,
        no: Vec<Node>,
        in_else: bool,
    }
    let mut root: Vec<Node> = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    let parse = |s: &str, line: usize| {
        expr::parse(s).map_err(|e| TemplateError { line, message: format!("{{{{{s}}}}}: {e}") })
    };
    fn push(stack: &mut [Frame], root: &mut Vec<Node>, n: Node) {
        match stack.last_mut() {
            Some(f) if f.in_else => f.no.push(n),
            Some(f) => f.yes.push(n),
            None => root.push(n),
        }
    }
    for t in tokens(src)? {
        match t {
            Ok(text) => push(&mut stack, &mut root, Node::Text(text)),
            Err(Tag::Out(s, line)) => {
                let (body, optional) = match s.strip_suffix('?') {
                    Some(b) => (b.trim().to_string(), true),
                    None => (s.clone(), false),
                };
                let e = parse(&body, line)?;
                push(&mut stack, &mut root, Node::Out { expr: e, src: body, line, optional });
            }
            Err(Tag::Open(kind, s, line)) => {
                parse(&s, line)?;
                if stack.len() >= MAX_NESTING {
                    let message = format!("more than {MAX_NESTING} blocks inside one another");
                    return Err(TemplateError { line, message });
                }
                stack.push(Frame { kind, src: s, line, yes: vec![], no: vec![], in_else: false })
            }
            Err(Tag::Else(line)) => match stack.last_mut() {
                Some(f) if f.kind == "if" && !f.in_else => f.in_else = true,
                _ => return Err(TemplateError { line, message: "{{else}} outside an {{#if}}".into() }),
            },
            Err(Tag::Close(kind, line)) => {
                let f = stack.pop().filter(|f| f.kind == kind).ok_or(TemplateError {
                    line,
                    message: format!("{{{{/{kind}}}}} does not close an open {{{{#{kind}}}}}"),
                })?;
                let n = if kind == "if" {
                    Node::If { cond: parse(&f.src, f.line)?, yes: f.yes, no: f.no }
                } else {
                    Node::Each { list: parse(&f.src, f.line)?, src: f.src, line: f.line, body: f.yes }
                };
                push(&mut stack, &mut root, n);
            }
        }
    }
    if let Some(f) = stack.pop() {
        return Err(TemplateError { line: f.line, message: format!("{{{{#{}}}}} is never closed", f.kind) });
    }
    Ok(root)
}

impl Template {
    pub fn parse(src: &str) -> Result<Template, TemplateError> {
        Ok(Template { nodes: compile(src)? })
    }
    /// Every name the template reads, outside `each` bodies' `item`.
    pub fn paths(&self) -> Vec<String> {
        fn walk(ns: &[Node], out: &mut Vec<String>) {
            for n in ns {
                match n {
                    Node::Text(_) => {}
                    Node::Out { expr, .. } => out.extend(expr::paths(expr)),
                    Node::If { cond, yes, no } => {
                        out.extend(expr::paths(cond));
                        walk(yes, out);
                        walk(no, out);
                    }
                    Node::Each { list, body, .. } => {
                        out.extend(expr::paths(list));
                        let mut inner = Vec::new();
                        walk(body, &mut inner);
                        out.extend(inner.into_iter().filter(|p| p != "item" && !p.starts_with("item.")));
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.nodes, &mut out);
        out
    }
    pub fn render(&self, ctx: &Value) -> Result<String, TemplateError> {
        let mut out = String::new();
        render(&self.nodes, ctx, &mut out, &mut 0)?;
        Ok(out)
    }
}

fn render(ns: &[Node], ctx: &Value, out: &mut String, rounds: &mut usize) -> Result<(), TemplateError> {
    for n in ns {
        if out.len() > MAX_BYTES {
            return Err(TemplateError { line: 0, message: "the text gets too long to send".into() });
        }
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Out { expr: e, src, line, optional } => {
                let v = expr::eval(e, ctx).map_err(|m| TemplateError { line: *line, message: m })?;
                if (matches!(v, V::Null) || matches!(&v, V::Str(s) if s.trim().is_empty())) && !optional {
                    return Err(TemplateError { line: *line, message: format!("needs a value for {src}") });
                }
                out.push_str(&shown(e, v, ctx));
            }
            Node::If { cond, yes, no } => {
                let v = expr::eval(cond, ctx).map_err(|m| TemplateError { line: 0, message: m })?;
                render(if v.truthy() { yes } else { no }, ctx, out, rounds)?;
            }
            Node::Each { list, src, line, body } => {
                let v = expr::eval(list, ctx).map_err(|m| TemplateError { line: *line, message: m })?;
                let items = match v {
                    V::List(l) => l,
                    V::Null => vec![],
                    _ => {
                        return Err(TemplateError { line: *line, message: format!("{src} is not a list") });
                    }
                };
                for item in items {
                    *rounds += 1;
                    if *rounds > MAX_ROUNDS {
                        let message = format!("{src} goes round more than {MAX_ROUNDS} times");
                        return Err(TemplateError { line: *line, message });
                    }
                    let mut c = ctx.clone();
                    if let Value::Object(m) = &mut c {
                        m.insert("item".into(), item.to_json());
                    }
                    render(body, &c, out, rounds)?;
                }
            }
        }
    }
    Ok(())
}

/// A field's value as people read it: money with its currency, dates in words. The context's
/// `__kinds` maps paths such as `fields.amount` to field kinds.
fn shown(e: &expr::Expr, v: V, ctx: &Value) -> String {
    let expr::Expr::Path(p) = e else { return v.text() };
    let kind = ctx.get("__kinds").and_then(|k| k.get(p.join("."))).and_then(Value::as_str);
    match (kind, &v) {
        (Some("money"), V::Num(n)) => {
            crate::show::money(*n, ctx.get("currency").and_then(Value::as_str).unwrap_or("INR"))
        }
        (Some("date"), V::Str(d)) => crate::show::date(d).unwrap_or_else(|| v.text()),
        _ => v.text(),
    }
}

#[cfg(test)]
mod t {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_strangers_template_cannot_exhaust_the_engine() {
        let n = 200_000;
        let deep = format!("{}x{}", "{{#if a}}".repeat(n), "{{/if}}".repeat(n));
        assert!(Template::parse(&deep).is_err_and(|e| e.message.contains("inside one another")));
        assert!(Template::parse(&"{{#each a}}".repeat(n)).is_err());
        // Loops in loops over one list: small to write, endless to run.
        let many = json!({"a": vec![1; 400]});
        let loops = format!("{}{}", "{{#each a}}".repeat(6), "{{/each}}".repeat(6));
        let e = Template::parse(&loops).unwrap().render(&many).unwrap_err();
        assert!(e.message.contains("goes round"), "{e:?}");
        let long = json!({"a": vec![1; 400], "t": "x".repeat(100_000)});
        let e = Template::parse("{{#each a}}{{t}}{{/each}}").unwrap().render(&long).unwrap_err();
        assert!(e.message.contains("too long"), "{e:?}");
    }
    #[test]
    fn renders_and_refuses_holes() {
        let t = Template::parse("Dear {{ c.name }},\n{{#each c.inv}}- {{ item.no }}\n{{/each}}{{#if c.vip}}Thanks{{else}}Regards{{/if}} {{ c.title? }}").unwrap();
        let out = t
            .render(&json!({"c": {"name": "Asha", "inv": [{"no": "A1"}, {"no": "A2"}], "vip": false}}))
            .unwrap();
        assert_eq!(out, "Dear Asha,\n- A1\n- A2\nRegards ");
        let e = t.render(&json!({"c": {}})).unwrap_err();
        assert_eq!(e.line, 1);
        assert!(e.message.contains("c.name"));
        assert_eq!(t.paths(), vec!["c.name", "c.inv", "c.vip", "c.title"]);
        assert!(Template::parse("{{#if x}}open").is_err());
        assert_eq!(Template::parse("a\nb {{ x +}}").err().unwrap().line, 2);
    }
}
