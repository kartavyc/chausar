//! The check installs the playbook into its throwaway engine with the sample answers, through
//! the owners' own operations, and reports what they refuse. Nothing here repeats another
//! module's rules: where a module is missing, everything it would have judged is blocked.

use crate::check::tools;
use crate::format::Playbook;
use crate::install::{plan, run};
use crate::report::{Level, Report, locate};
use crate::runtime;
use chausar_kernel::Kernel;
use std::collections::BTreeMap;

pub fn module_present(k: &Kernel, module: &str) -> bool {
    module == "market" || k.ops().iter().any(|o| tools::module_of(&o.spec.name) == Some(module))
}

/// The file an install item comes from.
fn file_of(pb: &Playbook, key: &str) -> String {
    let (kind, id) = key.split_once(':').unwrap_or((key, ""));
    match kind {
        "type" => "objects.yaml".into(),
        "skill" => format!("skills/{id}/SKILL.md"),
        "agent" => "team.yaml".into(),
        "routine" => "routines.yaml".into(),
        "dashboard" => "measure.yaml".into(),
        "permission" => "playbook.yaml".into(),
        "workflow" => pb
            .files
            .keys()
            .find(|p| p.starts_with("workflows/") && pb.files[*p].contains(&format!("\"{id}\"")))
            .cloned()
            .unwrap_or_else(|| format!("workflows/{id}.json")),
        _ => "playbook.yaml".into(),
    }
}

/// Install with sample answers. Returns what was made, by item key, for the scenarios.
pub async fn install(k: &Kernel, pb: &Playbook, r: &mut Report) -> BTreeMap<String, String> {
    let text = pb.files.get("playbook.yaml").cloned().unwrap_or_default();
    for (i, m) in pb.manifest.requires.modules.iter().enumerate() {
        if !module_present(k, m) {
            r.push(
                Level::Blocked,
                "module_missing",
                "playbook.yaml",
                locate(&text, &format!("requires.modules.{i}")),
                "",
                format!("The {m} module is not in this engine, so nothing that depends on it was checked."),
            );
        }
    }
    let answers: BTreeMap<String, serde_json::Value> =
        runtime::sample_answers(pb, &BTreeMap::new()).into_iter().collect();
    let p = plan::plan(k, pb, &answers);
    // Mailboxes the fixtures name exist in the sandbox.
    if k.ops().get("sandbox.connect").is_some() {
        let ids: Vec<String> = pb
            .files
            .iter()
            .filter(|(p, _)| p.starts_with("fixtures/"))
            .filter_map(|(_, t)| serde_norway::from_str::<crate::format::FixtureFile>(t).ok())
            .flat_map(|f| f.records)
            .flat_map(|r| r.fields.into_values())
            .filter_map(|v| v.as_str().map(str::to_string))
            .filter(|v| v.starts_with("con_"))
            // And the mailboxes the owner's sample answers name.
            .chain(
                pb.manifest
                    .parameters
                    .iter()
                    .filter(|q| crate::check::kind_param(q.kind) == "connection")
                    .filter_map(|q| answers.get(&q.id).and_then(|v| v.as_str()).map(str::to_string)),
            )
            .collect();
        let accounts: Vec<crate::format::FixtureAccount> = pb
            .files
            .iter()
            .filter(|(p, _)| p.starts_with("fixtures/"))
            .filter_map(|(_, t)| serde_norway::from_str::<crate::format::FixtureFile>(t).ok())
            .flat_map(|f| f.accounts)
            .collect();
        let ids: Vec<String> = ids.into_iter().filter(|i| !accounts.iter().any(|a| &a.id == i)).collect();
        let _ = chausar_kernel::testkit::owner(k)
            .call("sandbox.connect", serde_json::json!({"ids": ids, "accounts": accounts}))
            .await;
    }
    let c = chausar_kernel::testkit::owner(k);
    connectors(&c, pb, r).await;
    let mut made = BTreeMap::new();
    // A real installation record, so the playbook's own operations work in workflow runs.
    let inst = chausar_kernel::new_id("ins");
    let ws = c.workspace().map(str::to_string).unwrap_or_default();
    let files = serde_json::to_string(&pb.files).unwrap_or_default();
    let ans = serde_json::Value::Object(answers.clone().into_iter().collect()).to_string();
    let saved = c.write(|tx| {
        tx.execute(
            "INSERT INTO market_installations(id, workspace_id, kind, ref_id, version, title, state, source, files, base_files, answers, items, created_at, updated_at)
             VALUES (?1, ?2, 'playbook', ?3, ?4, ?5, 'installing', '{}', ?6, ?6, ?7, '[]', ?8, ?8)",
            rusqlite::params![inst, ws, pb.manifest.id, pb.manifest.version, pb.manifest.title, files, ans, tx.now],
        )?;
        Ok(())
    });
    if saved.is_ok() {
        made.insert("$installation".to_string(), inst.clone());
    }
    // Why an item was not made, by its key: the item at the root of it, and what happened there.
    let mut not_made: BTreeMap<String, (String, String)> = BTreeMap::new();
    for item in p.items {
        let file = file_of(pb, &item.key);
        if let Some(m) = &item.missing_module {
            not_made.insert(
                item.key.clone(),
                (item.title.clone(), format!("the {m} module is not in this engine")),
            );
            r.push(
                Level::Blocked,
                "module_missing",
                &file,
                None,
                "",
                format!(
                    "{} was not checked: {} belongs to the {m} module, which this engine does not have yet.",
                    item.title, item.op
                ),
            );
            continue;
        }
        let input = match plan::resolve_refs(&item.input, &made, &inst) {
            Ok(v) => v,
            Err(why) => {
                // Not this item's fault: name the first thing it needs that was not made.
                let mut needs = vec![];
                refs(&item.input, &mut needs);
                let root = needs.iter().find_map(|n| not_made.get(n).cloned());
                let msg = match &root {
                    Some((t, cause)) => {
                        format!("{} was not made because {t} was not: {cause}. Fix that first.", item.title)
                    }
                    None => format!("{} was not made because {why}.", item.title),
                };
                r.push(Level::Blocked, "waiting_on", &file, None, "", msg);
                not_made.insert(item.key.clone(), root.unwrap_or((item.title.clone(), why)));
                // A workflow is still checked, assuming what it waits for will exist.
                if item.op == "workflows.save" && k.ops().get("workflows.validate").is_some() {
                    let mut agents = vec![];
                    let def = placeholders(&item.input, &made, &mut agents);
                    let def = plan::resolve_refs(&def, &made, &inst).unwrap_or(def);
                    let input =
                        serde_json::json!({"definition": def["definition"], "assume": {"agents": agents}});
                    if let Ok(out) = c.call("workflows.validate", no_nulls(input)).await {
                        problems(k, pb, &file, &item, &out, r);
                    }
                }
                continue;
            }
        };
        match c.call(&item.op, no_nulls(input)).await {
            Ok(out) => {
                run::settle(&c, &item.op, &item.input, &out).await;
                // The scenarios stand in for activation: a workflow that waits for an answer or a
                // record goes live in the throwaway engine, so a story can set it off. Schedules stay
                // off; the scenario moves the days itself.
                if item.op == "workflows.save" {
                    let listens = item
                        .input
                        .pointer("/definition/nodes")
                        .and_then(|v| v.as_array())
                        .into_iter()
                        .flatten()
                        .filter(|n| n.get("kind").and_then(|v| v.as_str()) == Some("trigger"))
                        .any(|n| {
                            matches!(
                                n.pointer("/config/on").and_then(|v| v.as_str()),
                                Some("event" | "message" | "object")
                            )
                        });
                    if let (true, Some(id)) = (listens, run::id_in(&out)) {
                        let _ = c
                            .call("workflows.publish", serde_json::json!({"id": id, "hash": out["hash"]}))
                            .await;
                    }
                }
                if let Some(id) = run::id_in(&out) {
                    made.insert(item.key.clone(), id);
                }
                // Owners that accept a draft say what is still wrong with it.
                problems(k, pb, &file, &item, &out, r);
            }
            Err(e) => {
                not_made.insert(
                    item.key.clone(),
                    (item.title.clone(), format!("{} refused it ({})", item.op, e.message)),
                );
                r.push(
                    Level::Error,
                    "refused",
                    &file,
                    None,
                    "",
                    format!(
                        "{} refused {}: {}{}",
                        item.op,
                        item.title,
                        e.message,
                        e.detail
                            .as_deref()
                            .or(e.recovery.as_deref())
                            .map(|d| format!(" ({d})"))
                            .unwrap_or_default()
                    ),
                );
            }
        }
    }
    // Installed, as the owner's activation would leave it, so what keeps the playbook's records
    // right (totals, the clock) works in the scenarios as it will for real.
    if saved.is_ok() {
        let _ = c.write(|tx| {
            tx.execute(
                "UPDATE market_installations SET state='active' WHERE id=?1",
                rusqlite::params![inst],
            )?;
            Ok(())
        });
    }
    // Every metric runs for real, so a query the business module refuses is an error here.
    if crate::check::probe::module_present(k, "business") {
        let mtext = pb.files.get("measure.yaml").cloned().unwrap_or_default();
        for (i, m) in pb.measure.metrics.iter().enumerate() {
            let res = crate::metrics::value(&c, pb, &m.id, crate::format::DEFAULT_TODAY, 0).await;
            if let Err(e) = res {
                r.push(
                    Level::Error,
                    "refused",
                    "measure.yaml",
                    locate(&mtext, &format!("metrics.{i}")),
                    "",
                    format!("The metric {} does not work: {}", m.id, e.message),
                );
            }
        }
    }
    made
}

/// Map the problems an owner's operation found in a workflow to the file and step.
fn problems(
    k: &Kernel,
    pb: &Playbook,
    file: &str,
    item: &plan::Item,
    out: &serde_json::Value,
    r: &mut Report,
) {
    let text = pb.files.get(file).cloned().unwrap_or_default();
    let nodes =
        item.input.pointer("/definition/nodes").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    for p in out.get("problems").and_then(|v| v.as_array()).into_iter().flatten() {
        let node = p.get("node").and_then(|v| v.as_str());
        let idx =
            node.and_then(|n| nodes.iter().position(|x| x.get("id").and_then(|v| v.as_str()) == Some(n)));
        let at = match (idx, p.get("field").and_then(|v| v.as_str())) {
            (Some(i), Some(f)) => format!("definition.nodes.{i}.config.{f}"),
            (Some(i), None) => format!("definition.nodes.{i}"),
            _ => "definition".into(),
        };
        let line = locate(&text, &at)
            .or_else(|| idx.and_then(|i| locate(&text, &format!("definition.nodes.{i}"))))
            .filter(|l| *l > 6)
            .or_else(|| {
                node.and_then(|n| {
                    text.lines().position(|l| l.contains(&format!("\"id\": \"{n}\""))).map(|i| i + 1)
                })
            });
        // A step that uses an operation this engine lacks is blocked, not wrong.
        let tool = idx.and_then(|i| nodes[i].pointer("/config/tool")).and_then(|v| v.as_str());
        let missing = tool.is_some_and(|t| k.ops().get(t).is_none());
        let level = match (missing, p.get("severity").and_then(|v| v.as_str())) {
            (true, _) => Level::Blocked,
            (false, Some("error")) => Level::Error,
            _ => Level::Warning,
        };
        let msg = p.get("message").and_then(|v| v.as_str()).unwrap_or_default();
        let fix = p.get("fix").and_then(|v| v.as_str()).unwrap_or_default();
        let code = p.get("code").and_then(|v| v.as_str()).unwrap_or("problem");
        let pr = r.push(
            level,
            "refused",
            file,
            line,
            "",
            format!("{}{} ({code}): {msg}", item.op, node.map(|n| format!(", step {n}")).unwrap_or_default()),
        );
        if !fix.is_empty() {
            pr.fix = Some(fix.to_string());
        }
    }
}

/// Put each unmade `$ref:` back as its key, and collect the agents among them.
fn placeholders(
    v: &serde_json::Value,
    made: &BTreeMap<String, String>,
    agents: &mut Vec<String>,
) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::String(s) => match s.strip_prefix("$ref:") {
            Some(key) => match made.get(key) {
                Some(id) => Value::String(id.clone()),
                None => {
                    if key.starts_with("agent:") {
                        agents.push(key.to_string());
                    }
                    Value::String(key.to_string())
                }
            },
            None => v.clone(),
        },
        Value::Array(a) => Value::Array(a.iter().map(|x| placeholders(x, made, agents)).collect()),
        Value::Object(o) => {
            Value::Object(o.iter().map(|(k, x)| (k.clone(), placeholders(x, made, agents))).collect())
        }
        _ => v.clone(),
    }
}

/// The item keys an input refers to with `$ref:`.
fn refs(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::String(s) => out.extend(s.strip_prefix("$ref:").map(str::to_string)),
        serde_json::Value::Array(a) => a.iter().for_each(|x| refs(x, out)),
        serde_json::Value::Object(o) => o.values().for_each(|x| refs(x, out)),
        _ => {}
    }
}

/// The playbook's connectors and their tools, looked up in the real catalogue.
async fn connectors(c: &chausar_kernel::Ctx, pb: &Playbook, r: &mut Report) {
    if c.k.ops().get("connectors.list").is_none() {
        return;
    }
    let cat = match c.call("connectors.list", serde_json::json!({})).await {
        Ok(v) => v,
        Err(e) => {
            r.push(
                Level::Blocked,
                "catalogue",
                "connectors.yaml",
                None,
                "",
                format!("The connector catalogue did not answer: {}", e.message),
            );
            return;
        }
    };
    let text = pb.files.get("connectors.yaml").cloned().unwrap_or_default();
    let cards = cat["connectors"].as_array().cloned().unwrap_or_default();
    for (i, x) in pb.connectors.connectors.iter().enumerate() {
        let Some(card) = cards.iter().find(|k| k["id"] == x.id.as_str()) else {
            let known: Vec<&str> = cards.iter().filter_map(|k| k["id"].as_str()).collect();
            r.push(
                Level::Error,
                "unknown_connector",
                "connectors.yaml",
                locate(&text, &format!("connectors.{i}.id")),
                "",
                format!("There is no connector \"{}\" in the catalogue. It has: {}.", x.id, known.join(", ")),
            );
            continue;
        };
        let verbs: Vec<&str> =
            card["verbs"].as_array().into_iter().flatten().filter_map(|v| v["tool"].as_str()).collect();
        for (j, t) in x.tools.iter().enumerate() {
            if !verbs.contains(&t.as_str()) {
                r.push(
                    Level::Error,
                    "unknown_connector_tool",
                    "connectors.yaml",
                    locate(&text, &format!("connectors.{i}.tools.{j}")),
                    "",
                    format!("The {} connector has no tool {t}. It has: {}.", x.id, verbs.join(", ")),
                );
            }
        }
    }
}

/// Leave out empty settings, as a person writing the input would.
pub fn no_nulls(v: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Object(o) => Value::Object(
            o.into_iter().filter(|(_, x)| !x.is_null()).map(|(k, x)| (k, no_nulls(x))).collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(no_nulls).collect()),
        x => x,
    }
}
