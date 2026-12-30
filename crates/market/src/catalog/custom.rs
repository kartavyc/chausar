//! A business playbook as its owner has it now, to take along: the installed files with the owner's
//! own changes to workflows, agent instructions and skills, and their answers to the settings that
//! are prices and rules. Never in it: records, accounts and their secrets, consents, approvals,
//! conversations, or answers that name the owner. Before anything is written the owner sees every
//! file, every change, what was left out and why, and what code found in the changed text.
//!
//! What code can find: values of the records held here (names, addresses, numbers, typed exactly as
//! they are on the record), names by their parts (`parts`: "Kavya Exports" for "Kavya Exports Pvt
//! Ltd", "Mr Menon" for "Rohan Menon", in any script the record has them in), text shaped like a
//! key or password, email addresses and phone numbers, and the owner's own answers. A line that
//! names one part of a name only "may be about" that person and is answered by the owner line by
//! line (`not_about`). What it cannot: a person named in other words, a record that is not in
//! Chausar, a secret that looks like ordinary text. That is why every changed line is shown.

use crate::install::run::{ItemStatus, Placed};
use crate::store as installs;
use chausar_kernel::{Ctx, Error, Result};
use regex::Regex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketExportLook {
    pub filename: String,
    pub title: String,
    /// Every file that would be written, and whether the owner changed it.
    pub files: Vec<LookFile>,
    /// The owner's changes, each with the lines that are new.
    pub changed: Vec<LookChange>,
    /// What stays here, and why.
    pub left_out: Vec<String>,
    /// What code found in the file exactly as it would be written: every file, every name, and
    /// every text inside them however it is escaped. Any that blocks stops the export until it is
    /// changed; what could not be read blocks too, so nothing found means everything was read.
    pub findings: Vec<LookFinding>,
    pub blocked: bool,
    /// The digest of the exact file. Give it back to `market.export` as `seen`: what is written is
    /// exactly what was searched and shown, or nothing.
    pub fingerprint: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LookFile {
    pub path: String,
    pub changed: bool,
    pub bytes: usize,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LookChange {
    pub path: String,
    /// What it is, such as "Your workflow Today's reminders".
    pub what: String,
    /// The lines that are new or different. A line longer than the screen shows is cut here
    /// and marked with "…"; the file has it whole, and the search reads it whole.
    pub lines: Vec<String>,
    /// Some lines are cut on screen.
    #[serde(default)]
    pub shortened: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LookFinding {
    pub path: String,
    /// customer | secret | account | contact | yours
    pub kind: String,
    /// What was found, said for a person, without repeating a secret.
    pub text: String,
    pub blocks: bool,
    /// Where it is: the line and character in that file, its name, or text written with escapes.
    #[serde(default)]
    pub place: String,
    /// For a line that "may be about" someone: what the owner answers with, in `not_about`, when
    /// it is not about them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
}

/// The files of the playbook as the owner has it, the changes, what is left out, and the values
/// that must not leave (record values and the owner's own words).
pub struct Custom {
    pub playbook: String,
    pub version: String,
    pub title: String,
    pub summary: String,
    pub files: BTreeMap<String, String>,
    pub original: BTreeMap<String, String>,
    pub changed: Vec<LookChange>,
    pub left_out: Vec<String>,
    /// (what, value): the owner's text answers, said as the question.
    pub yours: Vec<(String, String)>,
}

fn kind_of(p: &Value) -> &str {
    p["kind"].as_str().unwrap_or("text")
}

/// Settings that are prices and rules travel; words that name the owner or their accounts do not.
const TRAVELS: &[&str] = &["money", "number", "integer", "percent", "hours", "select", "boolean"];

pub async fn customised(c: &Ctx, installation: &str) -> Result<Custom> {
    let ws = c.workspace()?.to_string();
    let inst = c.read(|db| installs::get(db, &ws, installation))?;
    if inst.kind != "playbook" {
        return Err(Error::invalid("That is not a business playbook."));
    }
    if inst.state == "removed" {
        return Err(Error::invalid("It was removed, so there is nothing of yours to take along."));
    }
    let original = inst.files.clone();
    let mut files = original.clone();
    let mut changed = vec![];
    let mut left_out = vec![];
    let mut yours = vec![];

    // The answers: prices and rules become the playbook's own, the rest stays here.
    let manifest_text = files.get("playbook.yaml").cloned().unwrap_or_default();
    let mut manifest: Value = serde_norway::from_str(&manifest_text)
        .map_err(|e| Error::internal("Its playbook.yaml could not be read.").detail(e))?;
    let mut stayed = vec![];
    if let Some(params) = manifest.get_mut("parameters").and_then(Value::as_array_mut) {
        for p in params.iter_mut() {
            let Some(id) = p["id"].as_str().map(str::to_string) else { continue };
            if kind_of(p) == "connection"
                && let Some(fields) = p.as_object_mut()
            {
                fields.remove("default");
            }
            let question = p["question"].as_str().unwrap_or(&id).to_string();
            let Some(given) = inst.answers.get(&id).filter(|v| !v.is_null()) else { continue };
            if TRAVELS.contains(&kind_of(p)) {
                // A setting with a default takes the owner's as its default. One without, such as
                // a price, stays a question for whoever installs it, with the owner's as its example.
                if p.get("default").is_some_and(|d| !d.is_null()) {
                    if p["default"] != *given {
                        p["default"] = given.clone();
                    }
                } else {
                    p["sample"] = Value::String(plain(given));
                }
            } else {
                if let Some(t) = given.as_str().filter(|t| t.trim().len() >= 3) {
                    yours.push((question.clone(), t.to_string()));
                }
                stayed.push(question);
            }
        }
    }
    if !stayed.is_empty() {
        left_out.push(format!(
            "Your answers to these questions, which name you, your business or your accounts; whoever installs it answers them again: {}",
            stayed.join(" ")
        ));
    }
    let new_manifest = serde_norway::to_string(&manifest).map_err(Error::internal)?;
    let was: Value = serde_norway::from_str(&manifest_text).unwrap_or_default();
    if was != manifest {
        let lines = new_lines(&serde_norway::to_string(&was).unwrap_or_default(), &new_manifest);
        files.insert("playbook.yaml".into(), new_manifest);
        changed.push(change("playbook.yaml".into(), "Your prices and settings".into(), lines));
    }

    // The parts the owner may have changed since: workflows, agent instructions, skills.
    let items: Vec<Placed> =
        inst.items.into_iter().map(serde_json::from_value).collect::<serde_json::Result<_>>()?;
    let agents: BTreeMap<String, String> = items
        .iter()
        .filter(|p| p.item.key.starts_with("agent:"))
        .filter_map(|p| Some((p.id.clone()?, p.item.key["agent:".len()..].to_string())))
        .collect();
    for p in &items {
        let key = p.item.key.as_str();
        // An update can already have recorded the missing part. Don't bring it back from a
        // file the playbook still ships. A part dropped by the package itself has no such file.
        if p.removed_by_owner
            && (key
                .strip_prefix("skill:")
                .is_some_and(|n| files.contains_key(&format!("skills/{n}/SKILL.md")))
                || key.strip_prefix("agent:").is_some_and(|n| agent_path(&files, n).is_some())
                || key.strip_prefix("workflow:").is_some_and(|n| workflow_file(&files, n).is_some()))
        {
            return Err(unread_part());
        }
        if p.status != ItemStatus::Done {
            continue;
        }
        let id = || p.id.as_deref().ok_or_else(unread_part);
        if let Some(name) = key.strip_prefix("workflow:") {
            let (path, mut file) = workflow_file(&files, name).ok_or_else(unread_part)?;
            // Use the workflow owner's portable definition. A failed read must not quietly
            // substitute the original file for the version the owner wanted to share.
            let was = file["definition"].clone();
            let mut def = portable_workflow(c, id()?).await?;
            unbake(&mut def, &agents);
            if same(&def, &was) {
                continue;
            }
            file["definition"] = def;
            let text = serde_json::to_string_pretty(&file).map_err(Error::internal)?;
            let lines = new_lines(&serde_json::to_string_pretty(&was).unwrap_or_default(), &text);
            // Deleting a step or an attachment need not add a line.
            files.insert(path.clone(), text);
            changed.push(change(path, format!("Your workflow {}", p.item.title), lines));
        } else if let Some(name) = key.strip_prefix("agent:") {
            let live = c.call("agents.get", json!({"id": id()?})).await?;
            let now = live["instructions"].as_str().ok_or_else(unread_part)?;
            let was = p.item.input["instructions"].as_str().unwrap_or_default();
            if now.trim() == was.trim() {
                continue;
            }
            let path = agent_path(&files, name).ok_or_else(unread_part)?;
            let before = files.get(&path).cloned().unwrap_or_default();
            files.insert(path.clone(), now.to_string());
            changed.push(change(
                path,
                format!("Your instructions for {}", p.item.title),
                new_lines(&before, now),
            ));
        } else if let Some(name) = key.strip_prefix("skill:") {
            let id = id()?;
            let live = c.call("skills.get", json!({"id": id})).await?;
            // skills.get also accepts a name. Never substitute another skill for a removed one.
            if live["id"] != id {
                return Err(Error::not_found("skill", id));
            }
            // Until activation the original can still be waiting for acceptance. No other
            // proposal is the owner's procedure, even if there is no accepted version.
            if live["current"].is_null()
                && live["state"] == "draft"
                && crate::install::keep::as_brought(&live["proposed"], &p.item.input)
            {
                continue;
            }
            let now = live["current"]["body"].as_str().ok_or_else(unread_part)?;
            let path = format!("skills/{name}/SKILL.md");
            let before = files.get(&path).ok_or_else(unread_part)?;
            let (_, body, _) = crate::load::front_matter(before).ok_or_else(unread_part)?;
            if now.trim() == body.trim() {
                continue;
            }
            let head = &before[..before.len() - body.len()];
            let text = format!("{head}{now}");
            // Removing or reordering lines changes the procedure without adding a new line.
            let lines = new_lines(before, &text);
            files.insert(path.clone(), text);
            changed.push(change(path, format!("Your skill {}", p.item.title), lines));
        }
    }
    left_out.extend([
        "Every record: your clients, their invoices, payments and anything else you keep. Their kinds go, empty.".to_string(),
        "Every connected account and mailbox, with its password or key, and whose account is whose.".into(),
        "Consents, approvals, messages sent or waiting, replies, conversations and run history.".into(),
        "What your agents remembered.".into(),
    ]);
    Ok(Custom {
        playbook: inst.ref_id.clone(),
        version: inst.version.clone(),
        title: inst.title.clone(),
        summary: manifest["summary"].as_str().unwrap_or_default().to_string(),
        files,
        original,
        changed,
        left_out,
        yours,
    })
}

fn unread_part() -> Error {
    Error::invalid("This part could not be read, so it could not be checked.")
}

fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        x => x.to_string(),
    }
}

/// The playbook's file for one workflow, found by the id written in it.
fn workflow_file(files: &BTreeMap<String, String>, name: &str) -> Option<(String, Value)> {
    files.iter().filter(|(p, _)| p.starts_with("workflows/") && p.ends_with(".json")).find_map(|(p, t)| {
        let v: Value = serde_json::from_str(t).ok()?;
        (v["id"].as_str() == Some(name)).then(|| (p.clone(), v))
    })
}

/// Standalone workflow files omit all outreach attachments. A playbook can also have a
/// *recipe* for an attachment, such as the invoice PDF made in the same run. Retain those
/// output references from the same version, never a stored file or a literal mixed into one.
async fn portable_workflow(c: &Ctx, id: &str) -> Result<Value> {
    static OUTPUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\{\{\s*nodes\.\w+\.output(?:\.\w+)+\s*\}\}$").expect("output reference")
    });
    let live = c.call("workflows.get", json!({"id": id})).await?;
    let mut file = c.call("workflows.export", json!({"id": id, "version": live["version"]})).await?;
    let mut def = file["definition"].take();
    let saved = live["definition"]["nodes"].as_array().into_iter().flatten();
    let exported = def["nodes"].as_array_mut().into_iter().flatten();
    for (node, copy) in saved.zip(exported) {
        if node["id"] != copy["id"] || node["config"]["tool"] != "outreach.start" {
            continue;
        }
        let steps = "/config/input/steps";
        let before = node.pointer(steps).and_then(Value::as_array).into_iter().flatten();
        let after = copy.pointer_mut(steps).and_then(Value::as_array_mut).into_iter().flatten();
        for (step, target) in before.zip(after) {
            let Some(files) = step["files"].as_array() else { continue };
            if !files.is_empty() && files.iter().all(|v| v.as_str().is_some_and(|s| OUTPUT.is_match(s))) {
                let mut restored = target.clone();
                if let Some(fields) = restored.as_object_mut() {
                    fields.insert("files".into(), json!(files));
                    if &restored == step {
                        *target = restored;
                    }
                }
            }
        }
    }
    Ok(def)
}

/// Where team.yaml keeps an agent's instructions.
fn agent_path(files: &BTreeMap<String, String>, name: &str) -> Option<String> {
    let team: Value = serde_norway::from_str(files.get("team.yaml")?).ok()?;
    let a = team["agents"].as_array()?.iter().find(|a| a["id"].as_str() == Some(name))?;
    let p = a["instructions"].as_str()?;
    Some(if p.starts_with("instructions/") { p.to_string() } else { format!("instructions/{p}") })
}

/// Take out what installing put into a workflow: this installation's id, the owner's answers, and
/// agent ids of this workspace, which go back to the playbook's own names.
fn unbake(def: &mut Value, agents: &BTreeMap<String, String>) {
    if let Some(values) = def.pointer_mut("/settings/values").and_then(Value::as_object_mut) {
        values.remove("playbook");
        values.remove("params");
        if values.is_empty()
            && let Some(s) = def.get_mut("settings").and_then(Value::as_object_mut)
        {
            s.remove("values");
        }
    }
    if def.get("settings").and_then(Value::as_object).is_some_and(|s| s.is_empty())
        && let Some(d) = def.as_object_mut()
    {
        d.remove("settings");
    }
    if let Some(nodes) = def.get_mut("nodes").and_then(Value::as_array_mut) {
        for n in nodes {
            if let Some(a) = n.pointer("/config/agent_id").and_then(Value::as_str).and_then(|a| agents.get(a))
            {
                n["config"]["agent_id"] = json!(a);
            }
        }
    }
}

/// Equal in what a workflow does: its steps and how they connect, not where they sit on the canvas.
fn same(a: &Value, b: &Value) -> bool {
    fn strip(v: &Value) -> Value {
        match v {
            Value::Object(o) => Value::Object(
                o.iter()
                    .filter(|(k, x)| !x.is_null() && !matches!(k.as_str(), "position" | "layout"))
                    .map(|(k, x)| (k.clone(), strip(x)))
                    .collect(),
            ),
            Value::Array(a) => Value::Array(a.iter().map(strip).collect()),
            Value::Number(n) => n.as_f64().map_or(v.clone(), |f| json!(f)),
            x => x.clone(),
        }
    }
    strip(a) == strip(b)
}

/// Lines in `after` that `before` does not have, whole.
fn new_lines(before: &str, after: &str) -> Vec<String> {
    let key = |l: &str| l.trim().trim_end_matches(',').to_string();
    let old: BTreeSet<String> = before.lines().map(key).collect();
    after
        .lines()
        .filter(|l| !l.trim().is_empty() && !old.contains(&key(l)))
        .map(|l| l.trim().to_string())
        .collect()
}

/// How much of one line the screen shows.
const SHOWN: usize = 400;

/// A change as the screen shows it: long lines cut and marked, and said to be.
fn change(path: String, what: String, lines: Vec<String>) -> LookChange {
    let shortened = lines.iter().any(|l| l.chars().count() > SHOWN);
    let lines = lines
        .into_iter()
        .map(|l| {
            if l.chars().count() > SHOWN {
                format!("{}…", l.chars().take(SHOWN).collect::<String>())
            } else {
                l
            }
        })
        .collect();
    LookChange { path, what, lines, shortened }
}

static SECRET: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"\bsk-[A-Za-z0-9_-]{16,}", "an AI service key"),
        (r"\b(ghp|gho|ghs|github_pat)_[A-Za-z0-9_]{16,}", "a GitHub token"),
        (r"\bxox[abprs]-[A-Za-z0-9-]{10,}", "a Slack token"),
        (r"\bAKIA[0-9A-Z]{16}\b", "an Amazon key"),
        (r"\b(rk|sk|pk)_(live|test)_[A-Za-z0-9]{10,}", "a payment service key"),
        (r"-----BEGIN [A-Z ]*PRIVATE KEY-----", "a private key"),
        (r"(?i)\bbearer\s+[A-Za-z0-9._~+/=-]{16,}", "a sign-in token"),
        (
            r#"(?i)\b(api[_-]?key|token|secret|password|passwd|pwd)\b["']?\s*[:=]\s*["']?[^\s"'{}]{8,}"#,
            "a password or key",
        ),
        (r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}", "a signed token"),
    ]
    .into_iter()
    .map(|(r, w)| (Regex::new(r).expect("pattern"), w))
    .collect()
});
static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+").expect("pattern"));
static PHONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\+?\d[\d \-()]{8,}\d)").expect("pattern"));
static CONNECTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bcon_[0-9a-f]{16,}").expect("pattern"));

/// Addresses that belong to no one: the reserved example names.
fn invented(address: &str) -> bool {
    let d = address.rsplit('@').next().unwrap_or_default().to_lowercase();
    ["example", "test", "invalid", "localhost"].iter().any(|t| d.ends_with(&format!(".{t}")))
        || ["example.com", "example.org", "example.net"].contains(&d.as_str())
}

/// What the records here hold that could name someone: titles and the free-text, email, phone,
/// address and link fields of every kind of record, archived ones too, as typed. Every page is
/// read; if any part cannot be, it says so, and the export stops.
pub async fn held(c: &Ctx) -> std::result::Result<Vec<(String, String)>, String> {
    const PAGE: usize = 500;
    let mut out = vec![];
    let types = c.call("objects.types", json!({"include_archived":true})).await.map_err(|e| e.message)?;
    for t in types.as_array().into_iter().flatten() {
        let Some(name) = t["name"].as_str() else { continue };
        let fields: Vec<&str> = t["fields"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|f| {
                matches!(f["kind"].as_str(), Some("text" | "email" | "phone" | "long_text" | "url" | "json"))
            })
            .filter_map(|f| f["key"].as_str())
            .collect();
        let title = t["title"].as_str().unwrap_or(name).to_lowercase();
        let mut offset = 0;
        loop {
            let q = json!({"type": name, "limit": PAGE, "offset": offset, "include_archived": true});
            let rows = c.call("objects.query", q).await.map_err(|e| format!("{title}: {}", e.message))?;
            let page = rows["rows"].as_array().cloned().unwrap_or_default();
            for r in &page {
                let mut add = |v: &Value| {
                    let mut texts = vec![];
                    strings(v, &mut texts);
                    for s in texts {
                        let s = s.trim();
                        if s.chars().filter(|c| c.is_alphanumeric()).count() >= 4 {
                            out.push((title.clone(), s.to_string()));
                        }
                    }
                };
                add(&r["title"]);
                for f in &fields {
                    add(&r["fields"][*f]);
                }
            }
            offset += page.len();
            let total = rows["total"].as_u64().unwrap_or(0) as usize;
            if page.is_empty() || offset >= total {
                if offset < total {
                    return Err(format!("{title}: only {offset} of {total} could be read"));
                }
                break;
            }
        }
    }
    Ok(out)
}

/// Every string in a value: keys and values, at any depth.
fn strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(o) => o.iter().for_each(|(k, x)| {
            out.push(k.clone());
            strings(x, out)
        }),
        _ => {}
    }
}

/// One text the search reads: a file, its name, the whole file as written, or a text found inside
/// one of them once its escapes are read.
struct Piece {
    path: String,
    text: String,
    /// Where it sits, for the owner: "" for a file's own text (the line is worked out), else words.
    at: String,
}

/// Escapes read: `\n \t \" \\ \/ \uXXXX \xNN`, `%NN` and `&#NN; &#xNN;`. `None` when there were none.
fn unescape(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut any = false;
    let hex =
        |cs: &[char]| u32::from_str_radix(&cs.iter().collect::<String>(), 16).ok().and_then(char::from_u32);
    while i < b.len() {
        let c = b[i];
        if c == '\\' && i + 1 < b.len() {
            let n = b[i + 1];
            let one = match n {
                'n' => Some('\n'),
                't' => Some('\t'),
                'r' => Some('\r'),
                '"' | '\\' | '/' | '\'' => Some(n),
                _ => None,
            };
            if let Some(x) = one {
                out.push(x);
                i += 2;
                any = true;
                continue;
            }
            if n == 'u'
                && i + 6 <= b.len()
                && let Some(x) = hex(&b[i + 2..i + 6])
            {
                out.push(x);
                i += 6;
                any = true;
                continue;
            }
            if n == 'x'
                && i + 4 <= b.len()
                && let Some(x) = hex(&b[i + 2..i + 4])
            {
                out.push(x);
                i += 4;
                any = true;
                continue;
            }
        }
        if c == '%'
            && i + 3 <= b.len()
            && let Some(x) = hex(&b[i + 1..i + 3])
        {
            out.push(x);
            i += 3;
            any = true;
            continue;
        }
        if c == '&'
            && i + 2 < b.len()
            && b[i + 1] == '#'
            && let Some(end) = b[i..].iter().position(|x| *x == ';')
        {
            let body: String = b[i + 2..i + end].iter().collect();
            let x = match body.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok(),
                None => body.parse().ok(),
            };
            if let Some(x) = x.and_then(char::from_u32) {
                out.push(x);
                i += end + 1;
                any = true;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    any.then_some(out)
}

/// A text and every text inside it: parsed as JSON or YAML when it is one, escapes read, to any
/// depth. A file named as JSON or YAML that does not parse cannot be read, and says so.
fn inside(path: &str, text: &str, depth: usize, out: &mut Vec<Piece>, unread: &mut Vec<String>) {
    if depth > 6 {
        unread.push(path.to_string());
        return;
    }
    let mut more = vec![];
    if let Some(u) = unescape(text) {
        more.push(u);
    }
    let t = text.trim_start();
    let parsed: Option<Value> =
        if path.ends_with(".json") && depth == 0 || t.starts_with('{') || t.starts_with('[') {
            serde_json::from_str(text).ok()
        } else {
            None
        };
    let parsed = parsed.or_else(|| {
        if depth == 0 && (path.ends_with(".yaml") || path.ends_with(".yml")) {
            serde_norway::from_str::<Value>(text).ok()
        } else {
            None
        }
    });
    if depth == 0 && parsed.is_none() && [".json", ".yaml", ".yml"].iter().any(|x| path.ends_with(x)) {
        unread.push(path.to_string());
    }
    if let Some(v) = parsed {
        strings(&v, &mut more);
    }
    // A markdown file's header is YAML.
    if depth == 0
        && let Some(head) = text.strip_prefix("---\n").and_then(|r| r.split_once("\n---")).map(|x| x.0)
        && let Ok(v) = serde_norway::from_str::<Value>(head)
    {
        strings(&v, &mut more);
    }
    for m in more {
        if m != text && !m.is_empty() {
            out.push(Piece {
                path: path.into(),
                text: m.clone(),
                at: "in text written with escapes inside it".into(),
            });
            inside(path, &m, depth + 1, out, unread);
        }
    }
}

/// Every text the file is made of, as written and once read, and the files that could not be read.
fn pieces(written: &str) -> (Vec<Piece>, Vec<String>) {
    let mut out = vec![];
    let mut unread = vec![];
    match serde_json::from_str::<Value>(written) {
        Ok(v) => {
            let files = v["files"].as_object().cloned().unwrap_or_default();
            if files.is_empty() {
                unread.push("the file".into());
            }
            for (path, t) in &files {
                out.push(Piece { path: path.clone(), text: path.clone(), at: "its name".into() });
                let Some(t) = t.as_str() else {
                    unread.push(path.clone());
                    continue;
                };
                out.push(Piece { path: path.clone(), text: t.to_string(), at: String::new() });
                inside(path, t, 0, &mut out, &mut unread);
            }
            let mut rest = v.clone();
            rest.as_object_mut().map(|o| o.remove("files"));
            let mut outside = vec![];
            strings(&rest, &mut outside);
            for text in outside {
                out.push(Piece { path: "the file".into(), text, at: "beside its files".into() });
            }
        }
        Err(_) => unread.push("the file".into()),
    }
    // Last, the bytes exactly as written, for anything only they show.
    out.push(Piece { path: "the file".into(), text: written.to_string(), at: String::new() });
    (out, unread)
}

/// The text with every run of white space made one space (`joined`), or with runs that hold a line
/// break taken out (`tight`, for what was split over lines), and for each byte of it the byte of
/// the text it came from.
fn view(t: &str, tight: bool) -> (String, Vec<usize>) {
    let mut s = String::with_capacity(t.len());
    let mut map = Vec::with_capacity(t.len());
    let mut run: Option<(usize, bool)> = None;
    let flush = |s: &mut String, map: &mut Vec<usize>, run: Option<(usize, bool)>| {
        if let Some((at, broke)) = run
            && !(tight && broke)
        {
            s.push(' ');
            map.push(at);
        }
    };
    for (i, c) in t.char_indices() {
        if c.is_whitespace() {
            let broke = matches!(c, '\n' | '\r');
            run = Some(match run {
                Some((at, b)) => (at, b || broke),
                None => (i, broke),
            });
            continue;
        }
        flush(&mut s, &mut map, run.take());
        let at = s.len();
        s.push(c);
        map.extend(std::iter::repeat_n(i, s.len() - at));
    }
    (s, map)
}

fn place(p: &Piece, byte: usize) -> String {
    if !p.at.is_empty() {
        return p.at.clone();
    }
    let before = &p.text[..byte.min(p.text.len())];
    let line = before.matches('\n').count() + 1;
    let ch = before.rsplit('\n').next().unwrap_or_default().chars().count() + 1;
    format!("line {line}, character {ch}")
}

/// Secrets shaped like one token, found even when a line break was put inside them: all but the
/// sign-in token and the password, which are words and a value.
fn token_shaped(n: usize) -> bool {
    !matches!(n, 6 | 7)
}

/// Look through the file exactly as it would be written for what must not leave. `held` is what
/// the records here hold, or why they could not all be read. What came with the playbook as
/// installed (`original`) is not the owner's and is not reported, except secrets and accounts.
pub fn findings(
    written: &str,
    original: &BTreeMap<String, String>,
    yours: &[(String, String)],
    held: &std::result::Result<Vec<(String, String)>, String>,
) -> Vec<LookFinding> {
    let mut out: Vec<LookFinding> = vec![];
    let mut seen = BTreeSet::new();
    let mut add = |path: &str, kind: &str, text: String, blocks: bool, place: String| {
        // The whole file is read last; what it shows again is already said for its own file.
        if path == "the file" && out.iter().any(|f| f.kind == kind && f.text == text) {
            return;
        }
        if seen.insert((path.to_string(), kind.to_string(), text.clone())) {
            out.push(LookFinding {
                path: path.into(),
                kind: kind.into(),
                text,
                blocks,
                place,
                id: String::new(),
            });
        }
    };
    if let Err(why) = held {
        add(
            "",
            "unread",
            format!(
                "Your records could not all be read ({why}), so the file could not be checked against them."
            ),
            true,
            String::new(),
        );
    }
    let held = held.as_ref().map(|h| h.as_slice()).unwrap_or_default();
    // What the playbook came with, read the same way.
    let mut was = String::new();
    let mut plain_words = BTreeSet::new();
    let mut came: BTreeMap<&str, Came> = BTreeMap::new();
    for (p, t) in original {
        let mut ps = vec![Piece { path: p.clone(), text: t.clone(), at: String::new() }];
        inside(p, t, 0, &mut ps, &mut vec![]);
        let own = came.entry(p.as_str()).or_default();
        own.lines.insert(squeezed(p));
        for x in ps {
            was.push_str(&view(&x.text, false).0.to_lowercase());
            was.push('\n');
            own.lines.extend(x.text.lines().map(squeezed));
            own.tight.push_str(&squeezed(&x.text));
            own.tight.push('\n');
            plain_words.extend(ordinary_in(&x.text));
        }
    }
    let was_tight: String = was.chars().filter(|c| !c.is_whitespace()).collect();
    let bare =
        |m: &str| -> String { m.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase() };
    let (ps, unread) = pieces(written);
    for path in unread {
        add(
            &path,
            "unread",
            "This part could not be read, so it could not be checked.".into(),
            true,
            String::new(),
        );
    }
    let values: Vec<(String, String, String)> = held
        .iter()
        .map(|(what, v)| (what.clone(), v.clone(), view(v, false).0.to_lowercase()))
        .filter(|(_, _, v)| !was.contains(v.as_str()))
        .collect();
    // Each review and each download uses the current answers and original package.
    // Whether an answer was already in that package is independent of the piece being read.
    let answers: Vec<_> = yours
        .iter()
        .map(|(question, value)| (question, view(value, false).0.to_lowercase()))
        .filter(|(_, value)| !was.contains(value.as_str()))
        .collect();
    let was_run = format!(" {} ", words(&was).join(" "));
    let named = names(held, &plain_words);
    let mut by_word: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (n, name) in named.iter().enumerate() {
        for part in &name.parts {
            by_word.entry(part.as_str()).or_default().push(n);
        }
    }
    let (mut maybe, mut maybe_seen) = (vec![], BTreeSet::new());
    for p in &ps {
        let (joined, jmap) = view(&p.text, false);
        let (tight, tmap) = view(&p.text, true);
        let lower = joined.to_lowercase();
        let at_j = |i: usize| place(p, jmap.get(i).copied().unwrap_or(0));
        for (what, value, v) in &values {
            // Lower-casing can move bytes; look for it in the lower-case text and place it roughly.
            if let Some(i) = lower.find(v.as_str()) {
                add(
                    &p.path,
                    "customer",
                    format!("“{value}” is on one of your {what} records."),
                    true,
                    at_j(i),
                );
            }
        }
        // A name without its legal ending or title is the record's, unless the playbook came with it.
        let run = format!(" {} ", words(&lower).join(" "));
        let mut sure = BTreeSet::new();
        for (n, name) in named.iter().enumerate() {
            if values.iter().any(|(_, _, v)| lower.contains(v.as_str()) && v.contains(name.whole.as_str())) {
                sure.insert(n);
                continue;
            }
            let whole = words(&name.whole);
            let together = format!(" {} ", whole.join(" "));
            if whole.len() > 1 && run.contains(&together) && !was_run.contains(&together) {
                let i = lower.find(whole[0].as_str()).unwrap_or(0);
                add(
                    &p.path,
                    "customer",
                    format!("“{}” is on one of your {} records.", name.value, name.what),
                    true,
                    at_j(i),
                );
                sure.insert(n);
            }
        }
        // A part of it alone may be somebody else, and the owner says which: every line that did not
        // come with the playbook, one by one. A word the playbook uses somewhere is no excuse: its
        // own examples have people in them too.
        let mut start = 0;
        for line in p.text.split_inclusive('\n') {
            let at = start;
            start += line.len();
            if p.at.is_empty() && p.path == "the file"
                || came.get(p.path.as_str()).is_some_and(|c| c.has(line))
            {
                continue;
            }
            let mut asked = BTreeSet::new();
            for w in words(line) {
                let Some(whose) = by_word.get(w.as_str()) else { continue };
                let whose: Vec<usize> = whose.iter().copied().filter(|n| !sure.contains(n)).collect();
                let full = line.trim();
                let shown = around(full, &w);
                let mut ask = |text: String, who: &str| {
                    let id =
                        hex::encode(&Sha256::digest(format!("{}\0{full}\0{who}", p.path).as_bytes())[..8]);
                    if maybe_seen.insert((p.path.clone(), id.clone())) {
                        maybe.push(LookFinding {
                            path: p.path.clone(),
                            kind: "maybe".into(),
                            text,
                            blocks: true,
                            place: place(p, at),
                            id,
                        });
                    }
                };
                if whose.len() > 2 {
                    // A question for each of them would be the same question again and again.
                    let n = whose.len();
                    // As it stands in the line, not in small letters.
                    let as_is = full
                        .split(|c: char| !c.is_alphanumeric() && !w.contains(c))
                        .find(|x| x.to_lowercase() == w)
                        .unwrap_or(&w);
                    ask(
                        format!(
                            "“{shown}” may be about one of {n} names on your records with “{as_is}” in them."
                        ),
                        &w,
                    );
                    continue;
                }
                for n in whose {
                    if asked.insert(n) {
                        let Name { what, value, .. } = &named[n];
                        ask(format!("“{shown}” may be about {value}, on one of your {what} records."), value);
                    }
                }
            }
        }
        for (n, (re, what)) in SECRET.iter().enumerate() {
            let mut hit =
                re.find_iter(&joined).map(|m| (m.as_str().to_string(), jmap[m.start()])).collect::<Vec<_>>();
            if token_shaped(n) {
                hit.extend(re.find_iter(&tight).map(|m| (m.as_str().to_string(), tmap[m.start()])));
            }
            for (m, i) in hit {
                if !was_tight.contains(&bare(&m)) {
                    add(&p.path, "secret", format!("Something that looks like {what}."), true, place(p, i));
                }
            }
        }
        for (t, map) in [(&joined, &jmap), (&tight, &tmap)] {
            if let Some(m) = CONNECTION.find(t) {
                add(
                    &p.path,
                    "account",
                    "One of your connected accounts, by its id.".into(),
                    true,
                    place(p, map[m.start()]),
                );
            }
        }
        for m in EMAIL.find_iter(&joined) {
            if !invented(m.as_str()) && !was.contains(&m.as_str().to_lowercase()) {
                add(&p.path, "contact", format!("The email address {}.", m.as_str()), false, at_j(m.start()));
            }
        }
        for m in PHONE.find_iter(&joined) {
            let digits = m.as_str().chars().filter(char::is_ascii_digit).count();
            if (10..=15).contains(&digits) && !was.contains(m.as_str()) {
                add(
                    &p.path,
                    "contact",
                    format!("The phone number {}.", m.as_str().trim()),
                    false,
                    at_j(m.start()),
                );
            }
        }
        for (question, value) in &answers {
            if let Some(i) = lower.find(value.as_str()) {
                add(&p.path, "yours", format!("Your own answer to “{question}”."), false, at_j(i));
            }
        }
    }
    out.extend(maybe);
    out
}

/// The words of a text, lower case, in any script: letters, digits and the marks that belong to them.
fn words(t: &str) -> Vec<String> {
    t.to_lowercase()
        .split(|c: char| {
            c.is_whitespace() || c.is_ascii_punctuation() || "‘’“”–—…।॥,;:!?()[]{}«»".contains(c)
        })
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// What a name is called by besides itself, never a part on its own.
const ENDINGS: [&str; 22] = [
    "pvt", "private", "ltd", "limited", "llp", "llc", "inc", "co", "corp", "company", "plc", "gmbh", "pte",
    "&", "and", "the", "mr", "mrs", "ms", "dr", "shri", "smt",
];
/// Ordinary words, which are never taken as a name by themselves however a record uses them.
const ORDINARY: &str = "about above after again all also and any are back bank been before being best \
between both but buy can city come could day days does done down each even every few find first for \
from full get give good great had has have her here him his home how into its just keep know last late \
less like line long look made main make many may more most much must name new next not now off old \
once one only open other our out over own paid part pay pays per place plan please price rate read real \
road said same say see sell sent she should show since some still such take than that the their them \
then there these they this those through time today too two under until upon use very want was way \
well were what when where which while who why will with work would year yes yet you your \
owes owe rupees amount total client customer customers business office shop store team sales account \
accounts invoice invoices payment payments order orders service services traders trading exports \
imports enterprises industries solutions group sons brothers agency agencies house india indian \
north south east west new street nagar market morning evening monday tuesday wednesday thursday \
friday saturday sunday january february march april june july august september october november december";

/// A name held here: the kind of record it is on, as it stands there, without its ending or title,
/// and its parts.
struct Name {
    what: String,
    value: String,
    whole: String,
    parts: Vec<String>,
}

/// The names held here. Only short values are names (five words at most, no address or link, more
/// letters than digits). A part is a word of three letters or more, in any script, that is not an
/// ending or title, not an ordinary word (`ORDINARY`) and not one the playbook uses as such
/// (`ordinary_in`).
fn names(held: &[(String, String)], plain: &BTreeSet<String>) -> Vec<Name> {
    let ordinary: BTreeSet<&str> = ORDINARY.split_whitespace().collect();
    let mut out = vec![];
    let mut done = BTreeSet::new();
    for (what, v) in held {
        let letters = v.chars().filter(|c| c.is_alphabetic()).count();
        let digits = v.chars().filter(|c| c.is_numeric()).count();
        if v.contains('@') || v.contains("://") || letters <= digits || words(v).len() > 5 {
            continue;
        }
        let kept: Vec<String> = words(v).into_iter().filter(|w| !ENDINGS.contains(&w.as_str())).collect();
        // "Ravi Menon" and "Ravi Menon & Co" are one question.
        if !done.insert(kept.join(" ")) {
            continue;
        }
        let parts: Vec<String> = kept
            .iter()
            .filter(|w| {
                w.chars().filter(|c| c.is_alphabetic()).count() >= 3
                    && !ordinary.contains(w.as_str())
                    && !plain.contains(*w)
            })
            .cloned()
            .collect();
        if !parts.is_empty() || kept.len() > 1 {
            out.push(Name { what: what.clone(), value: v.clone(), whole: kept.join(" "), parts });
        }
    }
    out
}

/// Words a text uses as ordinary ones: written small, and not in an address, a file's name or an
/// id. "warm" in a playbook is a word; "Ravi" in its example is somebody, and so may the owner's be.
/// A script without capitals cannot tell them apart, so there nothing is taken for ordinary.
fn ordinary_in(t: &str) -> Vec<String> {
    t.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.contains(['@', '/', '\\', '_', '.', ':', '=']))
        .flat_map(|w| w.split(|c: char| !c.is_alphanumeric()))
        .filter(|w| w.chars().any(char::is_lowercase) && !w.chars().any(char::is_uppercase))
        .map(str::to_string)
        .collect()
}

/// What one file of the playbook said when it came.
#[derive(Default)]
struct Came {
    lines: BTreeSet<String>,
    tight: String,
}
impl Came {
    /// This line came with it. Written again, a long text can be broken elsewhere, so a long line
    /// may also stand inside another.
    fn has(&self, line: &str) -> bool {
        let l = squeezed(line);
        l.is_empty() || self.lines.contains(&l) || l.chars().count() >= 40 && self.tight.contains(&l)
    }
}

fn squeezed(t: &str) -> String {
    t.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()
}

/// A line as the owner reads it: whole, or when it is long, the part of it around `word`.
fn around(line: &str, word: &str) -> String {
    let all: Vec<char> = line.chars().collect();
    if all.len() <= 160 {
        return line.to_string();
    }
    let lower: String = all.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let at = lower.find(word).map_or(0, |b| lower[..b].chars().count());
    let from = at.saturating_sub(60);
    let to = (from + 160).min(all.len());
    let cut = |yes: bool| if yes { "…" } else { "" };
    format!("{}{}{}", cut(from > 0), all[from..to].iter().collect::<String>().trim(), cut(to < all.len()))
}

/// The file exactly as `market.export` writes it: the playbook's files as the owner has them, its
/// package manifest, and the owner's signature when they made a key.
pub struct Written {
    pub filename: String,
    pub files: BTreeMap<String, String>,
    pub text: String,
    pub content: String,
    pub signed: bool,
}

pub fn written(c: &Ctx, ws: &str, custom: &Custom) -> Result<Written> {
    use super::package::{self, Change, Manifest, Needs, PackageKind, Publisher};
    let me = c.read(|db| super::store::identity(db, ws))?;
    let publisher = match &me {
        Some(m) => Publisher { id: m.publisher_id.clone(), name: m.name.clone() },
        None => Publisher { id: "unsigned".into(), name: "Not signed".into() },
    };
    let mut files = custom.files.clone();
    files.remove(package::MANIFEST);
    files.remove(package::SIGNATURE);
    let manifest: Value =
        serde_norway::from_str(files.get("playbook.yaml").map_or("", |s| s.as_str())).unwrap_or_default();
    let m = Manifest {
        format: package::FORMAT.into(),
        kind: PackageKind::Playbook,
        id: custom.playbook.clone(),
        version: custom.version.clone(),
        title: custom.title.chars().take(80).collect(),
        summary: custom.summary.chars().take(200).collect(),
        description: String::new(),
        category: "business".into(),
        publisher: publisher.clone(),
        licence: manifest["licence"].as_str().unwrap_or("LicenseRef-Shared").to_string(),
        homepage: None,
        engine: format!(">={}", env!("CARGO_PKG_VERSION")),
        needs: Needs::default(),
        cost: None,
        may: vec![],
        changes: vec![Change {
            version: custom.version.clone(),
            text: format!("Customised by its owner: {} changes.", custom.changed.len()),
        }],
        fits: vec![],
        tags: vec![],
    };
    files.insert(package::MANIFEST.into(), serde_norway::to_string(&m).map_err(Error::internal)?);
    let content = package::hash_files(&files);
    let mut signed = false;
    if me.is_some()
        && let Some(seed) =
            c.k.vault().get(&super::share::vault_name(ws))?.and_then(|s| super::sign::seed_from(s.expose()))
    {
        files.insert(package::SIGNATURE.into(), super::sign::sign(&seed, &publisher.id, &content));
        signed = true;
    }
    // Read back as any package would be, so a file that would not come in again is never written.
    package::parse(files.clone())?;
    let text = package::to_file(&files);
    let filename = format!("{}-{}-yours.chausar.json", custom.playbook, custom.version);
    Ok(Written { filename, files, text, content, signed })
}

/// The digest of exactly what is written, name and bytes.
pub fn fingerprint(w: &Written) -> String {
    let mut h = Sha256::new();
    h.update(w.filename.as_bytes());
    h.update([0]);
    h.update(w.text.as_bytes());
    hex::encode(h.finalize())
}

/// `not_about`: the lines that "may be about" someone that the owner said are not, by their `id`.
pub async fn look(c: &Ctx, installation: &str, not_about: &[String]) -> Result<(Written, MarketExportLook)> {
    let ws = c.workspace()?.to_string();
    let custom = customised(c, installation).await?;
    let held = held(c).await;
    let w = written(c, &ws, &custom)?;
    let mut findings = findings(&w.text, &custom.original, &custom.yours, &held);
    // The name the file is saved under travels too.
    for f in self::findings(
        &format!("{{\"files\":{{{}:\"\"}}}}", json!(w.filename)),
        &custom.original,
        &[],
        &Ok(vec![]),
    ) {
        if f.kind != "unread" {
            findings.push(LookFinding { path: "the file's name".into(), ..f });
        }
    }
    for f in findings.iter_mut().filter(|f| f.kind == "maybe" && not_about.contains(&f.id)) {
        f.blocks = false;
    }
    let changed_paths: BTreeSet<&str> = custom.changed.iter().map(|x| x.path.as_str()).collect();
    let look = MarketExportLook {
        filename: w.filename.clone(),
        title: custom.title.clone(),
        files: w
            .files
            .iter()
            .map(|(p, t)| LookFile {
                path: p.clone(),
                changed: changed_paths.contains(p.as_str()),
                bytes: t.len(),
            })
            .collect(),
        changed: custom.changed.clone(),
        left_out: custom.left_out.clone(),
        blocked: findings.iter().any(|f| f.blocks),
        findings,
        fingerprint: fingerprint(&w),
    };
    Ok((w, look))
}
