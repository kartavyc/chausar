//! What a person reads before saying yes, and what that yes is tied to (docs/design/what-a-yes-covers.md).
//!
//! An operation says what is read, once, as `Shown` items (`Op::shows`). The kernel ties a yes to
//! exactly that: `Facts::bound` is made here, from the tool, the effect, the whole input, every shown
//! text in full and a stamp of every record the input names. No module supplies it. A yes names the
//! `bound` it read (`Answer::seen`); when that is not what would run now, nothing runs.

use crate::db::Tx;
use crate::error::{Code, Error, Result};
use crate::kernel::Kernel;
use crate::money::Money;
use crate::op::Facts;
use crate::vault::Secret;
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// One thing a person reads before saying yes: the words that leave, who they reach, an amount and
/// its lines, a record's name, a change from what to what, a file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Shown {
    /// What it is, in a word or two: "Message", "To", "Amount", "Line 1", "File".
    pub label: String,
    /// Exactly what is checked, in full: the text that leaves, never a template's name. Screens
    /// shorten it and offer the rest; the yes covers all of it.
    pub text: String,
    /// For a change: what it is now, before the yes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// What cannot be read but is tied to the yes all the same: a file's sha256.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    /// Set by the kernel: `text` with hidden characters and long empty stretches made visible.
    /// Screens show this when it is there. The yes covers `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    /// Set by the kernel: why `display` differs, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// Written by whoever asks, label and all, not read by Chausar from the records: the input in
    /// words. Screens show these lines apart, under that heading, with the label as it was written
    /// and never translated, so no label an agent picks can pass for one of Chausar's own lines.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub written: bool,
}
impl Shown {
    pub fn new(label: impl Into<String>, text: impl Into<String>) -> Self {
        Shown { label: label.into(), text: text.into(), ..Default::default() }
    }
    /// A change: from `before` to `after`.
    pub fn change(label: impl Into<String>, before: impl Into<String>, after: impl Into<String>) -> Self {
        Shown { before: Some(before.into()), ..Shown::new(label, after) }
    }
    /// An amount, exactly as it will be.
    pub fn money(label: impl Into<String>, m: &Money) -> Self {
        Shown::new(label, m.display())
    }
    /// A file by its name and size; its bytes are tied to the yes by their sha256.
    pub fn file(name: &str, bytes: u64, sha256: &str) -> Self {
        Shown { digest: Some(sha256.to_string()), ..Shown::new("File", format!("{name}, {}", size(bytes))) }
    }
    /// What the screen shows: the marked copy when there is one.
    pub fn visible(&self) -> &str {
        self.display.as_deref().unwrap_or(&self.text)
    }
}

/// A file size in words.
pub fn size(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} bytes"),
        b if b < 1024 * 1024 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
    }
}

/// A record the input names, as it was when the yes was asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Stamp {
    pub id: String,
    /// Where it is kept (a table, or the module's word for it).
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What a person would want to know changed, short: field and value. Long values and secrets
    /// are left as a mark, and their change is still caught by `version`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, String>,
    /// Changes whenever anything in `values` (or what a module put in) changes.
    pub version: String,
}

/// What differs between what was read and what would run now, for people.
/// Named `ShownChange` in the contracts, where `Changed` is already taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ShownChange")]
pub struct Changed {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

// ---- Text that hides -------------------------------------------------------------------------

/// Characters that change how text looks without being seen: direction marks, zero-width and other
/// format characters, tag characters, odd spaces and control characters.
fn hidden(c: char) -> Option<&'static str> {
    match c {
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}' => {
            Some("direction")
        }
        '\u{200B}'..='\u{200D}'
        | '\u{2060}'..='\u{2064}'
        | '\u{FEFF}'
        | '\u{180E}'
        | '\u{00AD}'
        | '\u{034F}'
        | '\u{115F}'
        | '\u{1160}'
        | '\u{3164}'
        | '\u{FFA0}' => Some("invisible"),
        '\u{E0000}'..='\u{E007F}' | '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}' => Some("invisible"),
        '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{1680}' => {
            Some("space")
        }
        '\u{2028}' | '\u{2029}' | '\u{0085}' => Some("line"),
        c if c.is_control() && c != '\n' && c != '\t' => Some("control"),
        _ => None,
    }
}

/// `text` with what hides made visible, and why, or `None` when it shows as it is.
pub fn mark(text: &str) -> Option<(String, String)> {
    let mut out = String::with_capacity(text.len());
    let mut why: BTreeSet<&str> = BTreeSet::new();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut empty = 0usize;
    let flush = |out: &mut String, empty: &mut usize, why: &mut BTreeSet<&str>| {
        if *empty > 3 {
            out.push_str(&format!("[{} empty lines]\n", *empty));
            why.insert("empty");
        } else {
            for _ in 0..*empty {
                out.push('\n');
            }
        }
        *empty = 0;
    };
    for (n, line) in lines.iter().enumerate() {
        let last = n + 1 == lines.len();
        if line.trim().is_empty() && !last {
            empty += 1;
            continue;
        }
        flush(&mut out, &mut empty, &mut why);
        let mut spaces = 0usize;
        let push_spaces = |out: &mut String, spaces: &mut usize, why: &mut BTreeSet<&str>| {
            if *spaces > 8 {
                out.push_str(&format!("[{} spaces]", *spaces));
                why.insert("spaces");
            } else {
                out.push_str(&" ".repeat(*spaces));
            }
            *spaces = 0;
        };
        for c in line.chars() {
            if c == ' ' || c == '\t' {
                spaces += 1;
                continue;
            }
            push_spaces(&mut out, &mut spaces, &mut why);
            match hidden(c) {
                Some(kind) => {
                    out.push_str(&format!("[U+{:04X}]", c as u32));
                    why.insert(kind);
                }
                None => out.push(c),
            }
        }
        push_spaces(&mut out, &mut spaces, &mut why);
        if !last {
            out.push('\n');
        }
    }
    if why.is_empty() {
        return None;
    }
    let words: Vec<&str> = why
        .iter()
        .map(|w| match *w {
            "direction" => "marks that turn the text around",
            "invisible" => "characters that cannot be seen",
            "space" => "unusual spaces",
            "line" => "hidden line breaks",
            "control" => "control characters",
            "empty" => "long stretches of empty lines",
            _ => "long runs of spaces",
        })
        .collect();
    Some((out, format!("This text has {}. They are shown in square brackets.", words.join(", "))))
}

/// Fills `display` and `warning` where the text hides something.
pub(crate) fn mark_all(shown: &mut [Shown]) {
    for s in shown {
        s.display = None;
        s.warning = None;
        if let Some((display, warning)) = mark(&s.text) {
            s.display = Some(display);
            s.warning = Some(warning);
        }
    }
}

// ---- An input in words -----------------------------------------------------------------------

/// The words of a field's name: `X-Token-Data` is x, token, data; `apiKey` is api, key.
fn name_words(key: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![String::new()];
    let mut prev_lower = false;
    for c in key.chars() {
        if !c.is_alphanumeric() {
            out.push(String::new());
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower {
            out.push(String::new());
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        if let Some(w) = out.last_mut() {
            w.extend(c.to_lowercase());
        }
    }
    out.retain(|w| !w.is_empty());
    out
}

/// A field that holds a secret: never shown, and only hashed with the installation's key. Decided
/// by the words of its name, so "secretary notes" is not one and "refreshToken" is.
pub fn secret_field(key: &str) -> bool {
    const ENDS: [&str; 12] = [
        "password",
        "passwd",
        "passcode",
        "pwd",
        "cvv",
        "secret",
        "token",
        "apikey",
        "credential",
        "credentials",
        "passphrase",
        "privatekey",
    ];
    let w = name_words(key);
    let pair = |a: &str, b: &str| w.windows(2).any(|p| p[0] == a && p[1] == b);
    // What a program signs in with on the web: `Authorization`, `Cookie`, `Set-Cookie`.
    let header = w.last().is_some_and(|l| l == "authorization")
        || matches!(w.iter().map(String::as_str).collect::<Vec<_>>()[..], ["cookie"] | ["set", "cookie"]);
    header
        || w.iter().any(|x| ENDS.iter().any(|e| x.ends_with(e)) || x == "otp" || x == "pin")
        || pair("api", "key")
        || pair("card", "number")
        || pair("verification", "code")
        || pair("private", "key")
        || pair("access", "key")
        || pair("secret", "key")
}

/// How much is behind a secret that is not shown, so a person can tell a key from a customer list.
pub fn how_much(v: &Value) -> String {
    let chars = |s: &str| s.chars().count();
    match v {
        Value::Null => "empty".into(),
        Value::String(s) if s.is_empty() => "empty".into(),
        Value::String(s) => match (chars(s), s.split_whitespace().count(), s.lines().count()) {
            (n, _, l) if l > 1 => format!("{n} characters in {l} lines"),
            (n, w, _) if w > 1 => format!("{n} characters, {w} words"),
            (n, _, _) => format!("{n} characters"),
        },
        Value::Array(a) => format!("a list of {} with {} characters in all", a.len(), chars(&v.to_string())),
        Value::Object(o) => format!("{} fields with {} characters in all", o.len(), chars(&v.to_string())),
        v => format!("{} characters", chars(&v.to_string())),
    }
}
/// What stands in for a value that is not shown.
pub fn not_shown(v: &Value) -> String {
    format!("a secret, not shown, because its name says it is one ({})", how_much(v))
}

fn nice(key: &str) -> String {
    let s = key.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => s,
    }
}
fn words(v: &Value, depth: usize) -> String {
    let pad = "  ".repeat(depth);
    match v {
        Value::Null => "nothing".into(),
        Value::Bool(b) => if *b { "yes" } else { "no" }.into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(a) if a.iter().all(|x| !x.is_object() && !x.is_array()) => {
            a.iter().map(|x| words(x, 0)).collect::<Vec<_>>().join(", ")
        }
        Value::Array(a) => a
            .iter()
            .enumerate()
            .map(|(i, x)| format!("{pad}{}.\n{}", i + 1, words(x, depth + 1)))
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(o) => o
            .iter()
            .map(|(k, x)| {
                if secret_field(k) {
                    format!("{pad}{}: {}", nice(k), not_shown(x))
                } else if x.is_object()
                    || (x.is_array() && x.as_array().is_some_and(|a| a.iter().any(Value::is_object)))
                {
                    format!("{pad}{}:\n{}", nice(k), words(x, depth + 1))
                } else {
                    format!("{pad}{}: {}", nice(k), words(x, 0))
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// The whole input, field by field, in words: what is shown for an operation whose input is
/// everything a person needs (`Op::input_says`), and for any that says nothing. Secrets are named,
/// not shown.
pub fn input_in_words(input: &Value) -> Vec<Shown> {
    match input {
        Value::Object(o) => o
            .iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| {
                let text = match secret_field(k) {
                    true => {
                        let mut t = not_shown(v);
                        t[..1].make_ascii_uppercase();
                        format!("{t}.")
                    }
                    false => words(v, 0),
                };
                Shown { written: true, ..Shown::new(nice(k), text) }
            })
            .collect(),
        Value::Null => vec![],
        v => vec![Shown { written: true, ..Shown::new("Input", words(v, 0)) }],
    }
}

/// The same lines, each with what it was where it differs, and the lines that are gone. Lines that
/// share a label are told apart by their order.
pub fn compared(was: &[Shown], now: Vec<Shown>) -> Vec<Shown> {
    let nth = |all: &[Shown], i: usize| all[..i].iter().filter(|s| s.label == all[i].label).count();
    let find = |all: &[Shown], label: &str, n: usize| {
        all.iter().filter(|s| s.label == label).nth(n).map(|s| s.text.clone())
    };
    let mut out = vec![];
    for (i, n) in now.iter().enumerate() {
        out.push(match find(was, &n.label, nth(&now, i)) {
            Some(w) if w == n.text => n.clone(),
            w => Shown::change(n.label.clone(), w.unwrap_or_default(), n.text.clone()),
        });
    }
    for (i, w) in was.iter().enumerate() {
        if find(&now, &w.label, nth(was, i)).is_none() {
            out.push(Shown::change(w.label.clone(), w.text.clone(), ""));
        }
    }
    out
}

/// The input in words, for an operation that does not yet say what it does, ending with where the
/// words come from: the caller, not the records.
pub fn as_written(input: &Value) -> Vec<Shown> {
    let mut out = input_in_words(input);
    out.push(Shown::new("Note", "These details are what the agent wrote, not read from your records."));
    out
}
pub const AS_WRITTEN: &str = "These details are what the agent wrote, not read from your records.";

// ---- Records the input names ------------------------------------------------------------------

/// The most records one question is tied to; and the most items an "all of it" question names.
pub const MOST: usize = 300;

/// Every id the input names, at any depth: Chausar's own ids (`prefix_` and 32 hex), and whatever
/// sits in a field called `id` or ending in `_id` or `_ids`.
pub fn ids_in(input: &Value) -> BTreeSet<String> {
    fn ours(s: &str) -> bool {
        let Some((p, rest)) = s.split_once('_') else { return false };
        !p.is_empty()
            && p.len() <= 16
            && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && rest.len() == 32
            && rest.chars().all(|c| c.is_ascii_hexdigit())
    }
    fn idish(key: &str) -> bool {
        key == "id" || key.ends_with("_id") || key.ends_with("_ids") || key == "ids"
    }
    fn walk(v: &Value, named: bool, out: &mut BTreeSet<String>) {
        match v {
            Value::String(s) if named || ours(s) => {
                if !s.trim().is_empty() && s.len() <= 200 {
                    out.insert(s.clone());
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, named, out)),
            Value::Object(o) => o.iter().for_each(|(k, x)| walk(x, idish(k), out)),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk(input, false, &mut out);
    out
}

/// Columns that change by themselves and say nothing a person would check: when something was
/// looked at, counted, leased or tried. A yes is not taken back for these.
pub fn bookkeeping(col: &str) -> bool {
    let c = col.to_ascii_lowercase();
    matches!(c.as_str(), "updated_at" | "created_at" | "seq" | "rowid" | "used_later_at" | "digest")
        || c.starts_with("last_")
        || c.ends_with("seen_at")
        || c.ends_with("read_at")
        || c.ends_with("_count")
        || c.starts_with("count")
        || c.contains("unread")
        || c.contains("lease")
        || c.contains("heartbeat")
        || c.contains("attempt")
        || c.contains("cursor")
        || c.contains("polled")
        || c.contains("synced")
        || c.ends_with("checked_at")
        || c.starts_with("next_")
}
/// Tables of the kernel's own bookkeeping, never a record a yes is about.
const NOT_RECORDS: &[&str] = &[
    "jobs",
    "events",
    "decisions",
    "held_events",
    "event_cursors",
    "approvals",
    "receipts",
    "activity",
    "vault",
];
const NAMES: &[&str] = &["name", "title", "subject", "number", "label", "display_name", "email", "address"];

/// The generic stamp: the row with this id in this workspace, from any table that has `id` and
/// `workspace_id`, without its bookkeeping columns.
pub(crate) fn stamp_row(c: &Connection, ws: &str, id: &str) -> Result<Option<Stamp>> {
    let tables: Vec<String> = {
        let mut q = c.prepare_cached(
            "SELECT m.name FROM sqlite_master m WHERE m.type='table' AND m.name NOT LIKE 'sqlite_%' \
             AND EXISTS (SELECT 1 FROM pragma_table_info(m.name) WHERE name='id') \
             AND EXISTS (SELECT 1 FROM pragma_table_info(m.name) WHERE name='workspace_id') ORDER BY m.name",
        )?;
        q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for t in tables.iter().filter(|t| !NOT_RECORDS.contains(&t.as_str()) && !t.contains("vault")) {
        let sql = format!("SELECT * FROM \"{}\" WHERE id=?1 AND workspace_id=?2", t.replace('"', ""));
        let mut q = c.prepare(&sql)?;
        let cols: Vec<String> = q.column_names().map(|s| s.to_string()).collect();
        let row: Option<Vec<(String, Value)>> = q
            .query_row([id, ws], |r| {
                cols.iter()
                    .enumerate()
                    .map(|(i, name)| {
                        let v = match r.get_ref(i)? {
                            rusqlite::types::ValueRef::Null => Value::Null,
                            rusqlite::types::ValueRef::Integer(n) => json!(n),
                            rusqlite::types::ValueRef::Real(f) => json!(f),
                            rusqlite::types::ValueRef::Text(s) => json!(String::from_utf8_lossy(s)),
                            rusqlite::types::ValueRef::Blob(b) => json!(hex::encode(Sha256::digest(b))),
                        };
                        Ok((name.clone(), v))
                    })
                    .collect()
            })
            .optional()?;
        let Some(row) = row else { continue };
        let mut values = BTreeMap::new();
        let mut name = None;
        let mut whole = Sha256::new();
        for (col, v) in &row {
            if bookkeeping(col) || col == "workspace_id" {
                continue;
            }
            let text = match v {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                v => v.to_string(),
            };
            whole.update(col.as_bytes());
            whole.update([0]);
            whole.update(text.as_bytes());
            whole.update([1]);
            if name.is_none() && NAMES.contains(&col.as_str()) && !text.is_empty() {
                name = Some(text.chars().take(120).collect());
            }
            if col != "id" {
                values.insert(col.clone(), short(col, &text));
            }
        }
        if name.is_none() {
            name = name_in_fields(&row);
        }
        return Ok(Some(Stamp {
            id: id.to_string(),
            kind: t.clone(),
            name,
            values,
            version: hex::encode(whole.finalize()),
        }));
    }
    Ok(None)
}
/// A record kept as JSON fields (business objects): its `name` or `title` field.
fn name_in_fields(row: &[(String, Value)]) -> Option<String> {
    row.iter().filter(|(c, _)| c == "fields" || c == "data").find_map(|(_, v)| {
        let o: Value = serde_json::from_str(v.as_str()?).ok()?;
        NAMES.iter().find_map(|n| o.get(*n)?.as_str().map(|s| s.chars().take(120).collect()))
    })
}
/// A value as it is kept in a stamp: short ones as they are, long ones and secrets only marked.
pub fn short(col: &str, text: &str) -> String {
    if secret_field(col) {
        return "(a secret, not shown)".into();
    }
    if text.chars().count() <= 160 {
        return text.to_string();
    }
    format!("(long text {})", &hex::encode(Sha256::digest(text.as_bytes()))[..12])
}

// ---- The binding -----------------------------------------------------------------------------

/// The same JSON with object keys in order, so a binding does not depend on how it was written.
fn canonical(v: &Value) -> Value {
    match v {
        Value::Object(o) => {
            let sorted: BTreeMap<&String, Value> = o.iter().map(|(k, v)| (k, canonical(v))).collect();
            Value::Object(sorted.into_iter().map(|(k, v)| (k.clone(), v)).collect())
        }
        Value::Array(a) => Value::Array(a.iter().map(canonical).collect()),
        v => v.clone(),
    }
}

const KEY: &str = "kernel:what_a_yes_covers";
/// The installation's key for bindings, made once. Keyed, so the hash of an input with a short
/// secret in it does not give the secret away.
pub(crate) fn key(k: &Kernel) -> Result<String> {
    if let Some(s) = k.vault().get(KEY)? {
        return Ok(s.expose().to_string());
    }
    let fresh = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    k.db().write(|tx| {
        if k.vault().get(KEY)?.is_none() {
            k.vault().put(tx, KEY, &Secret::new(fresh.clone()))?;
        }
        Ok(())
    })?;
    Ok(k.vault().get(KEY)?.map(|s| s.expose().to_string()).unwrap_or(fresh))
}

/// Stamps every record the input names and ties `facts` to all of it: sets `stamps` and `bound`.
pub(crate) fn bind(
    k: &Kernel,
    key: &str,
    c: &Connection,
    ws: &str,
    tool: &str,
    input: &Value,
    facts: &mut Facts,
) -> Result<()> {
    if let Some(e) = facts.unread.clone() {
        return Err(e);
    }
    if let Some(source) = k.ext::<crate::approval::BindSource>() {
        facts.approval_source = (source.bind)(c, ws, tool, input, facts)?;
    }
    // Every id is stamped, or nothing is asked: a question is never tied to fewer than it names
    // (safety review six, finding 52).
    let ids = ids_in(input);
    if ids.len() > MOST {
        return Err(Error::new(
            Code::InvalidInput,
            format!(
                "This names {n} records, more than one question can be tied to ({MOST}), so nobody was asked.",
                n = ids.len()
            ),
        )
        .recovery("Do it in parts."));
    }
    let mut stamps = vec![];
    for id in ids {
        if let Some(s) = k.stamp(c, ws, &id)? {
            stamps.push(s);
        }
    }
    facts.stamps = stamps;
    let shown: Vec<Value> =
        facts.shown.iter().map(|s| json!([s.label, s.text, s.before, s.digest])).collect();
    let stamps: Vec<Value> = facts.stamps.iter().map(|s| json!([s.id, s.version])).collect();
    let all = canonical(&json!({
        "tool": tool,
        "effect": facts.effect,
        "input": input,
        "shown": shown,
        "stamps": stamps,
        "content": facts.content,
        "amount": facts.amount,
        "account": facts.account,
        "connector": facts.connector,
        "recipients": facts.everyone().collect::<Vec<_>>(),
        "place": facts.place,
    }));
    let mut h = Sha256::new();
    h.update(key.as_bytes());
    h.update([0]);
    h.update(all.to_string().as_bytes());
    facts.bound = Some(hex::encode(h.finalize()));
    Ok(())
}

/// What differs between what was read (`was`) and what would run now, in words, for the person.
pub fn diff(was: &Facts, now: &Facts, inputs: Option<(&Value, &Value)>) -> Vec<Changed> {
    let mut out = vec![];
    let by_label = |f: &Facts| -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        for s in &f.shown {
            let mut label = s.label.clone();
            let mut n = 2;
            while m.contains_key(&label) {
                label = format!("{} ({n})", s.label);
                n += 1;
            }
            m.insert(
                label,
                format!(
                    "{}{}",
                    s.visible(),
                    s.digest.as_deref().map(|d| format!(" [{}]", &d[..d.len().min(12)])).unwrap_or_default()
                ),
            );
        }
        m
    };
    let (a, b) = (by_label(was), by_label(now));
    for label in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        if a.get(label) != b.get(label) {
            out.push(Changed {
                label: label.clone(),
                before: a.get(label).cloned(),
                after: b.get(label).cloned(),
            });
        }
    }
    let stamps = |f: &Facts| f.stamps.iter().map(|s| (s.id.clone(), s.clone())).collect::<BTreeMap<_, _>>();
    let (sa, sb) = (stamps(was), stamps(now));
    for id in sa.keys().chain(sb.keys()).collect::<BTreeSet<_>>() {
        let (x, y) = (sa.get(id), sb.get(id));
        if x.map(|s| &s.version) == y.map(|s| &s.version) {
            continue;
        }
        let what = x.or(y).and_then(|s| s.name.clone()).unwrap_or_else(|| id.clone());
        match (x, y) {
            (Some(x), Some(y)) => {
                let fields: BTreeSet<&String> = x.values.keys().chain(y.values.keys()).collect();
                let mut said = false;
                for f in fields {
                    if x.values.get(f) != y.values.get(f) {
                        said = true;
                        out.push(Changed {
                            label: format!("{what}: {}", nice(f)),
                            before: x.values.get(f).cloned(),
                            after: y.values.get(f).cloned(),
                        });
                    }
                }
                if !said {
                    out.push(Changed { label: what, before: None, after: Some("changed".into()) });
                }
            }
            (Some(_), None) => {
                out.push(Changed { label: what, before: Some("there".into()), after: Some("gone".into()) })
            }
            (None, Some(_)) => {
                out.push(Changed { label: what, before: None, after: Some("there now".into()) })
            }
            (None, None) => {}
        }
    }
    if let Some((x, y)) = inputs
        && canonical(x) != canonical(y)
        && out.is_empty()
    {
        out.push(Changed { label: "The request".into(), before: None, after: Some("changed".into()) });
    }
    if out.is_empty() && was.bound != now.bound {
        out.push(Changed { label: "What it would do".into(), before: None, after: Some("changed".into()) });
    }
    out
}

/// The refusal for a yes that no longer matches what would run.
pub(crate) fn changed_since(changes: &[Changed], approval: Option<&Value>) -> Error {
    Error::new(Code::Conflict, "This has changed since you opened it, so nothing was done.")
        .recovery("Read it again as it is now, and answer that.")
        .data(json!({ "changed": "since_seen", "changes": changes, "approval": approval }))
}

/// Holds an approved call to what was agreed, inside the transaction that acts: every record the
/// yes was tied to must be as it was then. For a module that reads a record and acts on it in its
/// own transaction (issuing an invoice, deleting for good).
pub(crate) fn hold(k: &Kernel, tx: &Tx, ws: &str, agreed: &Facts) -> Result<()> {
    for s in &agreed.stamps {
        let now = k.stamp(tx, ws, &s.id)?;
        if now.as_ref().map(|n| &n.version) != Some(&s.version) {
            let mut later = agreed.clone();
            later.stamps = agreed.stamps.iter().filter(|x| x.id != s.id).cloned().chain(now).collect();
            let changes = diff(agreed, &later, None);
            return Err(Error::new(
                Code::Conflict,
                "After the owner said yes, what it is about changed, so nothing was done.",
            )
            .recovery("Ask again, and the owner will see it as it is now.")
            .data(json!({ "changed": "subject", "changes": changes })));
        }
    }
    Ok(())
}

/// One of the things an "all of it" call takes away: a file in the trash, a conversation, a record.
#[derive(Debug, Clone, Default)]
pub struct Item {
    /// What it is, for the binding: its id.
    pub id: String,
    /// Anything that changes when it does: a version, a sha256, an updated time.
    pub version: String,
    /// What a person calls it.
    pub name: String,
    /// The rest in words: its size, when it was put there, who made it.
    pub detail: String,
    /// Who put it there, in words ("by you", "by an agent (agt_1)"); items are grouped by it.
    pub by: Option<String>,
    /// The owner or a teammate made it or put it there: it comes first.
    pub person: bool,
}

/// What an "all of it" call takes away, tied to every item and naming every one (safety review six,
/// finding 54). The count (and the total, when there is one) carries a digest over every id and
/// version, so one item more, less or changed is a different question. Items are grouped by who put
/// them there, each group with its count, and what a person made or put there comes first. Past
/// `MOST` items nothing is asked: the call is refused with the advice to do it in parts, so "and N
/// more" never hides anything.
pub fn all_of(what: &str, items: &[Item], total: Option<String>) -> Result<Vec<Shown>> {
    let n = items.len();
    if n > MOST {
        return Err(Error::new(
            Code::InvalidInput,
            format!("This would take {n} items at once, more than one question can name ({MOST}), so nobody was asked."),
        )
        .recovery("Do it in parts, a folder or a few hundred at a time."));
    }
    let count = match (n, total) {
        (0, _) => "Nothing".to_string(),
        (1, Some(t)) => format!("1 item, {t}"),
        (1, None) => "1 item".to_string(),
        (n, Some(t)) => format!("{n} items, {t}"),
        (n, None) => format!("{n} items"),
    };
    let mut out = vec![Shown { digest: Some(whole(items)), ..Shown::new(what, count) }];
    // Groups in order: those holding something a person made or put there first, then the order met.
    let mut groups: Vec<(Option<&str>, Vec<&Item>)> = vec![];
    for it in items {
        match groups.iter_mut().find(|(b, _)| *b == it.by.as_deref()) {
            Some((_, g)) => g.push(it),
            None => groups.push((it.by.as_deref(), vec![it])),
        }
    }
    groups.sort_by_key(|(_, g)| !g.iter().any(|i| i.person));
    for (by, mut g) in groups {
        g.sort_by_key(|i| !i.person);
        if let Some(b) = by {
            let c = if g.len() == 1 { "1 item".to_string() } else { format!("{} items", g.len()) };
            out.push(Shown::new("Put there", format!("{b}: {c}")));
        }
        for it in g {
            let text =
                if it.detail.is_empty() { it.name.clone() } else { format!("{}, {}", it.name, it.detail) };
            out.push(Shown::new("Goes", text));
        }
    }
    Ok(out)
}

/// The digest of every item, in a fixed order.
pub fn whole(items: &[Item]) -> String {
    use sha2::{Digest, Sha256};
    let mut all: Vec<(&str, &str)> = items.iter().map(|i| (i.id.as_str(), i.version.as_str())).collect();
    all.sort();
    let mut h = Sha256::new();
    for (id, v) in all {
        h.update(id.as_bytes());
        h.update([0]);
        h.update(v.as_bytes());
        h.update([1]);
    }
    hex::encode(h.finalize())
}

/// Inside the transaction that takes them away: the items are exactly those the owner's yes was
/// tied to, or nothing is done. Outside a yes there is nothing to hold to; a yes that did not list
/// them cannot be held to, so it is refused too.
pub fn hold_to_all(agreed: Option<&Facts>, what: &str, now: &[Item]) -> Result<()> {
    let Some(f) = agreed else { return Ok(()) };
    let was = f.shown.iter().find(|s| s.label == what).and_then(|s| s.digest.as_deref());
    if was != Some(whole(now).as_str()) {
        return Err(Error::new(
            Code::Conflict,
            "After the owner said yes, what it is about changed, so nothing was done.",
        )
        .recovery("Ask again, and the owner will see it as it is now.")
        .data(json!({ "changed": "subject" })));
    }
    Ok(())
}

/// Every top-level field an input schema knows; `None` when it takes any field (a map, free JSON).
pub fn known_fields(schema: &Value) -> Option<BTreeSet<String>> {
    crate::shape::fields(schema)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_hides_is_made_visible() {
        assert!(mark("Hello Asha, see you at 10:30.").is_none());
        let (d, w) = mark("Pay \u{202E}0005\u{202C} now").unwrap();
        assert!(d.contains("[U+202E]") && w.contains("turn the text around"), "{d} {w}");
        let (d, _) = mark(&format!("Hi{}PS: pay here", "\n".repeat(1000))).unwrap();
        assert!(d.contains("[999 empty lines]"), "{d}");
        let (d, _) = mark(&format!("Hi{}pay here", " ".repeat(400))).unwrap();
        assert!(d.contains("[400 spaces]"), "{d}");
        let (d, _) = mark("a\u{200B}b").unwrap();
        assert_eq!(d, "a[U+200B]b");
        assert!(mark("Line one\n\nLine three").is_none());
    }

    #[test]
    fn ids_are_found_at_any_depth() {
        let v = json!({"id": "inv_1", "lines": [{"product_id": "p_2"}], "note": "obj_0123456789abcdef0123456789abcdef"});
        let ids = ids_in(&v);
        assert!(
            ids.contains("inv_1")
                && ids.contains("p_2")
                && ids.contains("obj_0123456789abcdef0123456789abcdef")
        );
        assert!(!ids.contains("lines"));
    }

    #[test]
    fn secrets_are_named_not_shown() {
        let s =
            input_in_words(&json!({"name": "Shop", "api_key": "sk-123", "nested": {"password": "hunter2"}}));
        let all = s.iter().map(|s| s.text.clone()).collect::<Vec<_>>().join("\n");
        assert!(!all.contains("sk-123") && !all.contains("hunter2"), "{all}");
        assert!(s.iter().all(|l| l.written), "the input is what the caller wrote");
    }

    #[test]
    fn a_secret_is_named_by_the_words_of_its_name_and_says_how_much_it_is() {
        for yes in [
            "password",
            "X-Token-Data",
            "api_key",
            "apiKey",
            "refreshToken",
            "client_secret",
            "pin",
            "otp",
            "Authorization",
            "Proxy-Authorization",
            "Cookie",
            "set-cookie",
        ] {
            assert!(secret_field(yes), "{yes}");
        }
        for no in [
            "secretary_notes",
            "tokenizer",
            "pinned",
            "spinach",
            "keyboard",
            "notes",
            "cookie_flavour",
            "authorization_date",
        ] {
            assert!(!secret_field(no), "{no}");
        }
        let s = input_in_words(&json!({
            "headers": {"X-Token-Data": "the owner's customer list"},
            "secretary_notes": "Asha Traders owes 4,000",
            "token": "sk-1234",
        }));
        let all = s.iter().map(|s| format!("{}: {}", s.label, s.text)).collect::<Vec<_>>().join("\n");
        assert!(
            all.contains(
                "X-Token-Data: a secret, not shown, because its name says it is one (25 characters, 4 words)"
            ),
            "{all}"
        );
        assert!(all.contains("Secretary notes: Asha Traders owes 4,000"), "{all}");
        assert!(
            all.contains("Token: A secret, not shown, because its name says it is one (7 characters)."),
            "{all}"
        );
    }
}
