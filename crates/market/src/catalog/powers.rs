//! What a package may do, worked out from its own files and this engine's operations, never from
//! what the package says about itself (rule 2). Worst first. Anything it would use that its
//! manifest does not name is a hidden power and stops the install.

use super::content;
use super::guard::Finding;
use super::package::{Package, PackageKind};
use chausar_kernel::{Effect, Kernel};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MarketPower")]
pub struct Power {
    pub effect: Effect,
    /// One line for the owner, such as "Send messages to people".
    pub words: String,
    /// The tools behind it, by title and name.
    #[serde(default)]
    pub tools: Vec<String>,
    /// What still holds it back, such as "Asks you first".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caution: Option<String>,
}

/// A sentence for the owner, kept in a `caution` field so the list of sentences to translate finds it.
struct Note {
    caution: &'static str,
}
/// One kind of power, with its words in a `words` field for the same reason.
struct Line {
    effect: Effect,
    words: &'static str,
}

pub fn words(e: Effect) -> &'static str {
    match e {
        Effect::Admin => "Change permissions, accounts or settings",
        Effect::Spend => "Spend money or paid credits",
        Effect::Publish => "Make things public",
        Effect::Send => "Send messages or data to people and services",
        Effect::Delete => "Delete things for good",
        Effect::Act => "Run programs or drive apps on this computer",
        Effect::Write => "Change your records",
        Effect::Fetch => "Read the web",
        Effect::Read => "Read your records",
    }
}

/// Tool names matched by a pattern: `*`, `area.*` or an exact name.
pub fn matches(pattern: &str, name: &str) -> bool {
    pattern == "*" || pattern == name || pattern.strip_suffix('*').is_some_and(|p| name.starts_with(p))
}

/// The tools a package would use, from its files.
pub fn used(p: &Package) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    match p.manifest.kind {
        PackageKind::Agent => {
            if let Ok((a, _)) = content::agent(p) {
                if a.tools.is_empty() {
                    out.insert("*".into());
                }
                out.extend(a.tools);
            }
        }
        PackageKind::Workflow => {
            if let Ok(w) = content::workflow(p) {
                for n in w["definition"]["nodes"].as_array().into_iter().flatten() {
                    let kind = n["kind"].as_str().unwrap_or_default();
                    match kind {
                        "tool" => out.extend(n["config"]["tool"].as_str().map(str::to_string)),
                        "agent" | "model" => {
                            out.insert("agents.ask".into());
                        }
                        "http" => {
                            out.insert("workflows.http".into());
                        }
                        "code" | "browser" | "computer" | "media" => {
                            out.insert(format!("workflow.{kind}"));
                        }
                        _ => {}
                    }
                }
            }
        }
        PackageKind::Dashboard => {
            if let Ok(d) = content::dashboard(p) {
                for pg in d["pages"].as_array().into_iter().flatten() {
                    for w in pg["widgets"].as_array().into_iter().flatten() {
                        let q = &w["query"];
                        if w["kind"] == "records" {
                            out.insert("objects.query".into());
                            out.insert("objects.type_get".into());
                            if w["options"].get("change").is_some() {
                                out.insert("objects.update".into());
                            }
                        } else if q.get("type").is_some() {
                            out.insert("objects.query".into());
                        } else if let Some(op) = q["op"].as_str() {
                            out.insert(op.into());
                        }
                    }
                }
            }
        }
        PackageKind::Mcp => {
            if let Ok(s) = content::server(p) {
                out.insert(format!("mcp.{}.*", s.name));
            }
        }
        _ => {}
    }
    out
}

/// What it may do, worst first, and what is wrong: tools this engine lacks, powers it hides.
pub fn powers(k: &Kernel, p: &Package) -> (Vec<Power>, Vec<Finding>) {
    let mut by: BTreeMap<Effect, BTreeSet<String>> = BTreeMap::new();
    let mut problems = vec![];
    let ops = k.ops();
    let used = used(p);
    for t in &used {
        if !p.manifest.may.iter().any(|m| matches(m, t) || m == t) {
            problems.push(Finding {
                file: "package.yaml".into(),
                text: format!("Would use {t} but does not say so in what it may do."),
                blocks: true,
            });
        }
        if t.starts_with("mcp.") || t.starts_with("workflow.") {
            continue;
        }
        let hits: Vec<_> = ops.iter().filter(|o| matches(t, &o.spec.name)).collect();
        if hits.is_empty() {
            problems.push(Finding {
                file: "package.yaml".into(),
                text: format!("Uses {t}, which this Chausar does not have."),
                blocks: true,
            });
        }
        for o in hits {
            let label = if t == "*" || t.ends_with('*') {
                t.clone()
            } else {
                format!("{} ({})", o.spec.title, o.spec.name)
            };
            by.entry(o.spec.effect).or_default().insert(label);
        }
    }
    let mut out: Vec<Power> = by
        .into_iter()
        .rev()
        .map(|(effect, tools)| Power {
            effect,
            words: words(effect).into(),
            tools: tools.into_iter().collect(),
            caution: None,
        })
        .collect();
    match p.manifest.kind {
        PackageKind::Agent => {
            if used.contains("*") {
                out.insert(
                    0,
                    Power {
                        effect: Effect::Admin,
                        words: "Use every tool Chausar has".into(),
                        tools: vec!["*".into()],
                        caution: None,
                    },
                );
            }
            let held =
                Note { caution: "Asks you first: it starts out asking before anything leaves Chausar." };
            for x in out.iter_mut().filter(|x| x.effect > Effect::Write) {
                x.caution = Some(held.caution.into());
            }
        }
        PackageKind::Workflow => {
            if let Ok(w) = content::workflow(p) {
                workflow_extra(&w, &mut out);
            }
        }
        PackageKind::Skill => out.push(Power {
            effect: Effect::Read,
            words: "Give your agents steps to follow. The skill itself adds no tool; anything installed with it is listed with its own powers.".into(),
            tools: vec![],
            caution: None,
        }),
        PackageKind::Mcp => {
            if let Ok(s) = content::server(p) {
                mcp_powers(&s, &mut out);
            }
        }
        _ => {}
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.effect));
    (out, problems)
}

fn workflow_extra(w: &Value, out: &mut Vec<Power>) {
    let nodes = w["definition"]["nodes"].as_array().cloned().unwrap_or_default();
    let has = |k: &str| nodes.iter().any(|n| n["kind"] == k);
    let trig = |on: &str| nodes.iter().any(|n| n["kind"] == "trigger" && n["config"]["on"] == on);
    if trig("webhook") {
        out.push(Power {
            effect: Effect::Send,
            words: "Can be started from the internet by anyone who has its address".into(),
            tools: vec![],
            caution: None,
        });
    }
    if trig("schedule") {
        out.push(Power {
            effect: Effect::Write,
            words: "Runs by itself on a schedule once you publish it".into(),
            tools: vec![],
            caution: None,
        });
    }
    if has("code") || has("browser") || has("computer") || has("media") {
        out.push(Power {
            effect: Effect::Act,
            words: words(Effect::Act).into(),
            tools: vec![],
            caution: None,
        });
    }
    if has("http") {
        out.push(Power {
            effect: Effect::Send,
            words: "Call web addresses".into(),
            tools: vec!["workflows.http".into()],
            caution: None,
        });
    }
    let held = Note { caution: "Nothing runs until you publish it. Until then it is a draft from outside." };
    for x in out.iter_mut() {
        x.caution.get_or_insert_with(|| held.caution.into());
    }
}

fn mcp_powers(s: &content::ServerFile, out: &mut Vec<Power>) {
    out.clear();
    let t = &s.tools;
    let held = Note {
        caution: "Chausar counts each of its tools as sending until you say otherwise, so agents ask you first.",
    };
    let lines = [
        (Line { effect: Effect::Spend, words: "Move or spend money" }, &t.spends),
        (Line { effect: Effect::Act, words: "Run code it is given" }, &t.runs_code),
        (Line { effect: Effect::Send, words: "Send, post or publish through the service" }, &t.sends),
        (Line { effect: Effect::Delete, words: "Delete things in the service" }, &t.deletes),
        (
            Line { effect: Effect::Write, words: "Change things in the service or on this computer" },
            &t.changes,
        ),
        (Line { effect: Effect::Read, words: "Read from the service or this computer" }, &t.reads),
    ];
    for (line, tools) in lines {
        if !tools.is_empty() {
            out.push(Power {
                effect: line.effect,
                words: line.words.into(),
                tools: tools.clone(),
                caution: Some(held.caution.into()),
            });
        }
    }
    match s.transport["kind"].as_str() {
        Some("stdio") => out.push(Power {
            effect: Effect::Act,
            words: format!(
                "Runs the program {} on this computer, outside Chausar's own limits",
                s.transport["command"].as_str().unwrap_or("?")
            ),
            tools: vec![],
            caution: s
                .fetches
                .as_ref()
                .map(|f| format!("The first start downloads {f}. Chausar cannot check what it receives.")),
        }),
        _ => out.push(Power {
            effect: Effect::Send,
            words: format!(
                "Sends what agents give it to {}",
                host(s.transport["url"].as_str().unwrap_or(""))
            ),
            tools: vec![],
            caution: None,
        }),
    }
}

pub fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let h = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    h.rsplit('@').next().unwrap_or(h).to_string()
}
