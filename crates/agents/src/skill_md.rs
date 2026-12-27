//! The common SKILL.md form: a small header between `---` lines, then Markdown.
//!
//! The header is the simple part of YAML that skills use: `key: value`, quoted values, folded and
//! literal blocks, short lists and one level of nesting. Fields we do not know are kept as text.

use chausar_kernel::{Error, Result};
use serde_json::{Map, Value, json};

pub struct Parsed {
    pub name: String,
    pub description: String,
    pub body: String,
    pub meta: Value,
}

fn scalar(s: &str) -> String {
    let s = s.trim();
    if let Some(q) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return q.replace("\\\"", "\"").replace("\\n", "\n").replace("\\\\", "\\");
    }
    if let Some(q) = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return q.replace("''", "'");
    }
    s.split(" #").next().unwrap_or(s).trim_end().to_string()
}
fn value(first: &str, block: &[&str]) -> Value {
    let first = first.trim();
    let indent = block
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    let lines: Vec<&str> = block.iter().map(|l| l.get(indent..).unwrap_or("").trim_end()).collect();
    if first.starts_with('|') {
        return json!(lines.join("\n").trim_end());
    }
    if first.starts_with('>') || (!first.is_empty() && !lines.is_empty()) {
        let mut text = if first.starts_with('>') { String::new() } else { first.to_string() };
        for l in lines {
            text += if l.is_empty() {
                "\n"
            } else if text.is_empty() || text.ends_with('\n') {
                ""
            } else {
                " "
            };
            text += l;
        }
        return json!(scalar(&text));
    }
    if let Some(list) = first.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return list.split(',').map(scalar).filter(|s| !s.is_empty()).collect();
    }
    if !first.is_empty() {
        return json!(scalar(first));
    }
    if lines.iter().any(|l| l.starts_with("- ")) {
        return lines.iter().filter_map(|l| l.strip_prefix("- ")).map(scalar).collect();
    }
    let map: Map<String, Value> =
        lines.iter().filter_map(|l| l.split_once(':')).map(|(k, v)| (scalar(k), json!(scalar(v)))).collect();
    json!(map)
}

pub fn parse(text: &str) -> Result<Parsed> {
    let bad = || {
        Error::invalid("That is not a skill file.")
            .recovery("A SKILL.md starts with --- and has a name and a description.")
    };
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let rest = text.trim_start().strip_prefix("---\n").ok_or_else(bad)?.to_string();
    let end = rest.find("\n---").ok_or_else(bad)?;
    let (head, after) = rest.split_at(end);
    let body = after.trim_start_matches("\n---").trim_start_matches(|c| c != '\n').trim().to_string();
    let lines: Vec<&str> = head.lines().collect();
    let mut map = Map::new();
    let mut n = 0;
    while n < lines.len() {
        let l = lines[n];
        n += 1;
        if l.trim().is_empty() || l.trim_start().starts_with('#') || l.starts_with(' ') {
            continue;
        }
        let Some((k, v)) = l.split_once(':') else { continue };
        let from = n;
        while n < lines.len()
            && (lines[n].trim().is_empty() || lines[n].starts_with([' ', '\t']) || lines[n].starts_with("- "))
        {
            n += 1;
        }
        map.insert(scalar(k), value(v, &lines[from..n]));
    }
    let mut take =
        |k: &str| map.remove(k).and_then(|v| v.as_str().map(str::to_string)).filter(|s| !s.trim().is_empty());
    let name = take("name").ok_or_else(bad)?;
    let description = take("description").ok_or_else(bad)?;
    Ok(Parsed { name, description, body, meta: Value::Object(map) })
}

fn quoted(s: &str) -> String {
    json!(s).to_string() // a JSON string is also a YAML one
}
pub fn write(name: &str, description: &str, meta: &Value, body: &str) -> String {
    let mut out = format!("---\nname: {name}\ndescription: {}\n", quoted(description));
    for (k, v) in meta.as_object().into_iter().flatten() {
        match v {
            Value::String(s) => out += &format!("{k}: {}\n", quoted(s)),
            Value::Array(a) => {
                let items: Vec<String> = a.iter().filter_map(Value::as_str).map(quoted).collect();
                out += &format!("{k}:\n{}", items.iter().map(|i| format!("  - {i}\n")).collect::<String>());
            }
            Value::Object(o) => {
                out += &format!("{k}:\n");
                for (a, b) in o {
                    out += &format!("  {a}: {}\n", quoted(b.as_str().unwrap_or_default()));
                }
            }
            v => out += &format!("{k}: {v}\n"),
        }
    }
    format!("{out}---\n\n{}\n", body.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_and_writes_the_common_form() {
        let text = "---\nname: gst-check\ndescription: >\n  Check a GST invoice\n  before it goes out.\nlicense: MIT\nallowed-tools:\n  - files.read\n  - objects.query\nmetadata:\n  author: someone\n  version: \"1.0\"\n---\n\n# Steps\n\n1. Read it.\n---\nmore\n";
        let p = parse(text).expect("parses");
        assert_eq!(
            (p.name.as_str(), p.description.as_str()),
            ("gst-check", "Check a GST invoice before it goes out.")
        );
        assert_eq!(p.meta["allowed-tools"], json!(["files.read", "objects.query"]));
        assert_eq!(p.meta["metadata"]["version"], "1.0");
        assert!(p.body.starts_with("# Steps") && p.body.ends_with("more"));
        let again = parse(&write(&p.name, &p.description, &p.meta, &p.body)).expect("parses what it wrote");
        assert_eq!((again.description, again.meta, again.body), (p.description, p.meta, p.body));
        for bad in ["", "# no header", "---\nname: x\n---\nbody", "---\nname: x\ndescription: y"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
