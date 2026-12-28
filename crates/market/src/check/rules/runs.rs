//! Does the playbook really run? The checks in the parent module prove that the files agree
//! with each other. These refuse what looks finished and does nothing: a workflow no scenario
//! runs, a choice or parameter or event that changes nothing, a field nothing fills, a message
//! missing what it needs or quoting a model's figures, an offer nothing delivers, no way of
//! finding customers, and a "no" that drops work on the floor.

use super::*;

/// Where each workflow lives.
fn file_of(c: &Ctx, id: &str) -> String {
    c.pb.files
        .keys()
        .find(|p| p.starts_with("workflows/") && c.pb.files[*p].contains(&format!("\"{id}\"")))
        .cloned()
        .unwrap_or_else(|| format!("workflows/{id}.json"))
}

pub fn run(c: &mut Ctx) {
    unrun_workflows(c);
    empty_choices(c);
    hidden_no(c);
    unused_parameters(c);
    unfired_events(c);
    unfilled_fields(c);
    engine_money(c);
    rendered(c);
    offer_backed(c);
    ungiven_values(c);
    prospecting(c);
    clock_rules(c);
    senders(c);
    removals(c);
}

/// Operations that really remove something a person could be named in.
const REMOVERS: &[&str] =
    &["objects.erase_fields", "outreach.forget_about", "privacy.forget", "objects.unlink"];

/// A message that tells someone something was removed is sent only by a workflow that removes it:
/// a step that empties fields, or an operation that erases. What the words claim beyond that is
/// for the author to keep true (docs/guides/playbooks.md).
fn removals(c: &mut Ctx) {
    let pb = c.pb;
    let words = ["removed", "deleted", "erased", "forgotten", "wiped"];
    for m in &pb.messages {
        let lower = m.body.to_lowercase();
        let Some(word) = words.iter().find(|w| lower.contains(*w)) else { continue };
        for w in &pb.workflows {
            let nodes = &w.definition.nodes;
            let renders = nodes.iter().any(|n| {
                n.config.get("tool").and_then(|v| v.as_str()) == Some("playbooks.render")
                    && n.config.pointer("/input/message").and_then(|v| v.as_str()) == Some(m.meta.id.as_str())
            });
            if !renders {
                continue;
            }
            let removes = nodes.iter().any(|n| {
                let tool = n.config.get("tool").and_then(|v| v.as_str()).unwrap_or_default();
                REMOVERS.contains(&tool)
                    || (tool == "objects.update"
                        && n.config
                            .pointer("/input/fields")
                            .and_then(|v| v.as_object())
                            .is_some_and(|f| f.values().any(|v| v.is_null())))
            });
            if !removes {
                let file = file_of(c, &w.id);
                c.err(
                    "unbacked_removal",
                    &file,
                    "definition",
                    format!("{} says something was {word}, but {} removes nothing before sending it.", m.meta.id, w.id),
                )
                .fix("Add the step that removes it (empty the fields, or an erasing operation), or say only what is really done.");
            }
        }
    }
}

/// Who a message leaves from. Words to a client's own customers leave from that client's mailbox
/// (`from: {whose: {type, id}}`), never from the business's own account, and `whose` names one of
/// the playbook's own types.
fn senders(c: &mut Ctx) {
    use crate::format::Audience;
    let pb = c.pb;
    for w in &pb.workflows {
        let file = file_of(c, &w.id);
        let nodes = &w.definition.nodes;
        for (i, n) in nodes.iter().enumerate() {
            if n.config.get("tool").and_then(|v| v.as_str()) != Some("outreach.start") {
                continue;
            }
            let at = format!("definition.nodes.{i}");
            let input = n.config.get("input").cloned().unwrap_or_default();
            let from = input.get("from").cloned().unwrap_or_default();
            if let Some(ty) = from.pointer("/whose/type").and_then(|v| v.as_str())
                && !pb.objects.types.iter().any(|t| t.name == ty)
            {
                c.err(
                        "unknown_whose",
                        &file,
                        &at,
                        format!("{} sends from the mailbox of a {ty}, which is not one of this playbook's types.", n.title),
                    )
                    .fix("Name the type of the client whose mailbox it is, such as the one the owner marks each mailbox as belonging to.");
            }
            // The messages this step sends: those rendered by the steps its words come from.
            let text = input.to_string();
            let to_customers = nodes
                .iter()
                .filter(|r| r.config.get("tool").and_then(|v| v.as_str()) == Some("playbooks.render"))
                .filter(|r| text.contains(&format!("nodes.{}.output", r.id)))
                .filter_map(|r| r.config.pointer("/input/message").and_then(|v| v.as_str()))
                .filter_map(|m| pb.messages.iter().find(|x| x.meta.id == m))
                .find(|m| m.meta.audience == Audience::ClientCustomer);
            if let Some(m) = to_customers
                && from.get("whose").is_none()
            {
                c.err(
                        "customers_from_own_account",
                        &file,
                        &at,
                        format!(
                            "{} writes {} to a client's customers from an account of the business's own. Their customers know the client, not you, and a mailbox chosen by name could be another client's.",
                            n.title, m.meta.id
                        ),
                    )
                    .fix("Send it with from: {whose: {type: <client type>, id: <the client>}}, so it leaves only from the mailbox the owner marked as that client's.");
            }
            invoice_attached(c, &file, &at, n, nodes, &input);
        }
    }
}

/// A letter whose subject names an issued invoice goes with that invoice: the step carries the
/// `file_id` of a `money.document_file` step, and a condition before it lets the letter go only
/// when that file is not a draft. Without it the customer is told about an invoice they cannot see,
/// or is sent a draft as if it were the invoice.
fn invoice_attached(
    c: &mut Ctx,
    file: &str,
    at: &str,
    n: &crate::format::WorkflowNode,
    nodes: &[crate::format::WorkflowNode],
    input: &serde_json::Value,
) {
    let pb = c.pb;
    let text = input.to_string();
    let Some(m) = nodes
        .iter()
        .filter(|r| r.config.get("tool").and_then(|v| v.as_str()) == Some("playbooks.render"))
        .filter(|r| text.contains(&format!("nodes.{}.output", r.id)))
        .filter_map(|r| r.config.pointer("/input/message").and_then(|v| v.as_str()))
        .filter_map(|m| pb.messages.iter().find(|x| x.meta.id == m))
        .find(|m| {
            m.meta.subject.as_deref().is_some_and(|s| s.replace(' ', "").contains("invoice.fields.number"))
        })
    else {
        return;
    };
    let files = input
        .get("steps")
        .and_then(|s| s.as_array())
        .into_iter()
        .flatten()
        .filter_map(|s| s.get("files"))
        .map(|f| f.to_string().replace(' ', ""))
        .collect::<String>();
    let made = nodes
        .iter()
        .filter(|d| d.config.get("tool").and_then(|v| v.as_str()) == Some("money.document_file"))
        .find(|d| files.contains(&format!("nodes.{}.output.file_id", d.id)));
    let Some(made) = made else {
        c.err(
            "invoice_not_attached",
            file,
            at,
            format!(
                "{} sends {}, a letter about an issued invoice, without the invoice. The customer is told about a document they do not have.",
                n.title, m.meta.id
            ),
        )
        .fix("Add a money.document_file step for the invoice and put files: [\"{{ nodes.<that step>.output.file_id }}\"] on the step that sends the letter.");
        return;
    };
    let draft = format!("nodes.{}.output.draft", made.id);
    let missing = format!("nodes.{}.output.missing", made.id);
    // One condition must hold all of: not a draft, and nothing missing. A file that lacks what an
    // invoice must carry (CGST rule 46) never goes to a customer.
    let holds = |path: &str, op: &str| {
        nodes.iter().filter(|d| d.kind == "condition").any(|d| {
            d.config.get("rules").and_then(|r| r.as_array()).into_iter().flatten().any(|r| {
                r.get("value").and_then(|v| v.as_str()).is_some_and(|v| v.replace(' ', "").contains(path))
                    && r.get("op").and_then(|v| v.as_str()) == Some(op)
            })
        })
    };
    if !holds(&draft, "is_false") {
        c.err(
            "invoice_draft_unchecked",
            file,
            at,
            format!(
                "{} attaches what {} returns without first checking that it is not a draft, so a draft could go to the customer as the invoice.",
                n.title, made.title
            ),
        )
        .fix(format!(
            "Put a condition before it with {{value: \"{{{{ {draft} }}}}\", op: is_false}}, and tell the owner on the other branch that the invoice has no finished PDF."
        ));
    }
    if !holds(&missing, "empty") {
        c.err(
            "invoice_incomplete_unchecked",
            file,
            at,
            format!(
                "{} attaches what {} returns without first checking that nothing is missing from it, so an invoice without its GSTIN, address or place of supply could go to the customer.",
                n.title, made.title
            ),
        )
        .fix(format!(
            "Add {{value: \"{{{{ {missing} }}}}\", op: empty}} to the same condition, and tell the owner on the other branch what is missing ({{{{ {missing} }}}})."
        ));
    }
}

/// Every workflow runs in some scenario, and every agent step in it has a scripted answer of
/// the declared shape.
fn unrun_workflows(c: &mut Ctx) {
    let pb = c.pb;
    for w in pb.workflows.iter().filter(|w| started_by_hand(w)) {
        let file = file_of(c, &w.id);
        let runs: Vec<(&Scenario, usize, &serde_json::Map<String, serde_json::Value>)> = pb
            .tests
            .iter()
            .flat_map(|t| t.steps.iter().enumerate().map(move |(i, s)| (t, i, s)))
            .filter_map(|(t, i, s)| match s {
                TestStep::Workflow { id, answers, .. } if *id == w.id => Some((t, i, answers)),
                _ => None,
            })
            .collect();
        if runs.is_empty() {
            c.err(
                "workflow_not_run",
                &file,
                "id",
                format!("No scenario runs the workflow {}. Whatever it does is unproven.", w.id),
            )
            .fix("Add a workflow step for it to a scenario, with scripted answers for its agent steps.");
            continue;
        }
        for (i, n) in w.definition.nodes.iter().enumerate().filter(|(_, n)| n.kind == "agent") {
            let declared: Vec<(String, String, bool)> = n
                .config
                .get("answer")
                .and_then(|a| a.as_array())
                .into_iter()
                .flatten()
                .map(|f| {
                    (
                        f["id"].as_str().unwrap_or_default().to_string(),
                        f["kind"].as_str().unwrap_or("text").to_string(),
                        f["required"].as_bool().unwrap_or(true),
                    )
                })
                .collect();
            if !runs.iter().any(|(_, _, a)| a.contains_key(&n.id)) {
                c.err("agent_unscripted", &file, &format!("definition.nodes.{i}"), format!("No scenario gives a scripted answer for the agent step {}.", n.id))
                    .fix("Give `answers: {<step>: {...}}` in a workflow step that reaches it, in the shape the step declares.");
            }
            for (t, si, a) in &runs {
                let Some(given) = a.get(&n.id) else { continue };
                let path = format!("steps.{si}");
                let Some(obj) = given.as_object() else {
                    c.err(
                        "answer_shape",
                        &t.path,
                        &path,
                        format!("The scripted answer for {} must be an object of its answer fields.", n.id),
                    );
                    continue;
                };
                for k in obj.keys().filter(|k| !declared.iter().any(|d| &d.0 == *k)) {
                    c.err("answer_shape", &t.path, &path, format!("{} declares no answer field {k}.", n.id));
                }
                for (id, kind, req) in &declared {
                    match obj.get(id) {
                        None if *req => {
                            c.err(
                                "answer_shape",
                                &t.path,
                                &path,
                                format!("The scripted answer for {} lacks {id}.", n.id),
                            );
                        }
                        Some(v) if !fits(kind, v) => {
                            c.err(
                                "answer_shape",
                                &t.path,
                                &path,
                                format!("{}.{id} should be {kind}, not {v}.", n.id),
                            );
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

/// A workflow a person or a routine starts. One started by an event (a reply, a record changing)
/// is judged after the scenarios, by whether it really ran.
pub fn started_by_hand(w: &crate::format::WorkflowFile) -> bool {
    w.definition
        .nodes
        .iter()
        .filter(|n| n.kind == "trigger")
        .all(|n| n.config.get("on").and_then(|v| v.as_str()).is_none_or(|o| o == "manual"))
}

fn fits(kind: &str, v: &serde_json::Value) -> bool {
    match kind {
        "number" | "integer" | "money" => {
            v.is_number() || v.as_str().is_some_and(|s| crate::expr::Num::parse(s).is_some())
        }
        "boolean" | "yes_no" => v.is_boolean(),
        "json" | "object" => v.is_object() || v.is_array(),
        "list" | "choices" => v.is_array(),
        _ => v.is_string() || v.is_null(),
    }
}

/// A person's choice must lead somewhere different from the others.
fn empty_choices(c: &mut Ctx) {
    let pb = c.pb;
    for w in &pb.workflows {
        let file = file_of(c, &w.id);
        let d = &w.definition;
        for (i, n) in d.nodes.iter().enumerate().filter(|(_, n)| n.kind == "human") {
            let ids: Vec<String> = n
                .config
                .get("choices")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|x| x["id"].as_str().map(str::to_string))
                .collect();
            if ids.len() < 2 {
                continue;
            }
            let target = |id: &str| -> Option<String> {
                d.edges.iter().find(|e| e.from == n.id && e.port.as_deref() == Some(id)).map(|e| e.to.clone())
            };
            let ends = |t: &Option<String>| {
                t.as_ref().is_none_or(|t| d.nodes.iter().any(|x| &x.id == t && x.kind == "end"))
            };
            let ts: Vec<Option<String>> = ids.iter().map(|x| target(x)).collect();
            for (id, t) in ids.iter().zip(&ts) {
                if t.is_none() {
                    c.err(
                        "choice_changes_nothing",
                        &file,
                        &format!("definition.nodes.{i}"),
                        format!("The choice \"{id}\" in {} leads nowhere: draw its own way out.", n.id),
                    );
                }
            }
            let distinct: BTreeSet<&Option<String>> = ts.iter().collect();
            if ts.iter().all(|t| t.is_some()) && (distinct.len() < 2 || ts.iter().all(ends)) {
                c.err("choice_changes_nothing", &file, &format!("definition.nodes.{i}"), format!("Every choice in {} leads to the same place, so choosing changes nothing.", n.id))
                    .fix("Make each choice do what it says: set the field, move the record, or start the next step.");
            }
        }
    }
}

/// A condition's `no` and a switch's `other` must go somewhere, so nothing is dropped unseen.
fn hidden_no(c: &mut Ctx) {
    let pb = c.pb;
    for w in &pb.workflows {
        let file = file_of(c, &w.id);
        let d = &w.definition;
        for (i, n) in d.nodes.iter().enumerate() {
            let port = match n.kind.as_str() {
                "condition" => "no",
                "switch" => "other",
                _ => continue,
            };
            if !d.edges.iter().any(|e| e.from == n.id && e.port.as_deref() == Some(port)) {
                c.err("hidden_no", &file, &format!("definition.nodes.{i}"), format!("Nothing happens when {} is \"{port}\", so that work disappears without anyone knowing.", n.id))
                    .fix(format!("Draw the {port} way out: record why, tell the owner, or end it on purpose with an end step that says so."));
            }
        }
    }
}

/// All text a parameter could be read from.
fn all_text(c: &Ctx) -> String {
    c.pb.files.values().cloned().collect::<Vec<_>>().join("\n")
}

/// A parameter nothing reads changes nothing.
fn unused_parameters(c: &mut Ctx) {
    let pb = c.pb;
    let text = all_text(c);
    let priced: BTreeSet<&str> = pb
        .business
        .pricing
        .components
        .iter()
        .flat_map(|x| std::iter::once(x.price.as_str()).chain(x.part_month.as_deref()))
        .collect();
    for (i, p) in pb.manifest.parameters.iter().enumerate() {
        let id = &p.id;
        let used = priced.contains(id.as_str())
            || pb.billing.due_days.as_deref() == Some(id)
            || pb.billing.tax_treatment.as_deref() == Some(id)
            || pb.billing.tax_rate.as_deref() == Some(id)
            || pb.billing.service_code.as_deref() == Some(id)
            || pb.billing.reverse_charge.as_deref() == Some(id)
            || pb.measure.metrics.iter().any(|m| m.target.as_deref() == Some(id))
            || text.contains(&format!("params.{id}"))
            || text.contains(&format!("settings.params.{id}"));
        if !used {
            c.err(
                "unused_parameter",
                "playbook.yaml",
                &format!("parameters.{i}"),
                format!("Nothing reads the answer to {id}, so changing it changes nothing."),
            )
            .fix("Use it (params.<id> in a rule, message, schedule or workflow), or remove the question.");
        }
    }
}

/// Which events workflows and the clock fire.
fn fired_events(c: &Ctx) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for w in &c.pb.workflows {
        for n in &w.definition.nodes {
            let t = n.config.get("tool").and_then(|v| v.as_str()).unwrap_or_default();
            if matches!(t, "objects.move" | "playbooks.move")
                && let Some(e) = n.config.pointer("/input/event").and_then(|v| v.as_str())
            {
                out.insert(e.to_string());
            }
        }
    }
    out.extend(c.pb.sales.process.iter().filter_map(|s| s.if_silent.clone()));
    out
}

/// `market.departure` reconciles the desk file after a Careers stage event.
fn desk_departure_fires(c: &Ctx, object: &str, tr: &TransitionDef) -> bool {
    if c.pb.manifest.id != "job-search-service"
        || object != "js_client"
        || !tr.by.iter().any(|by| by == "system")
        || c.k.ops().get("objects.move").is_none()
    {
        return false;
    }
    let source = match (tr.from.as_str(), tr.event.as_str(), tr.to.as_str()) {
        ("enquired" | "invited" | "joining" | "active", "leave", "leaving") => "careers.candidate_close",
        ("leaving", "reopen", "active") | ("leaving", "restart", "invited") => "careers.candidate_reopen",
        _ => return false,
    };
    c.k.ops().get(source).is_some()
}

/// A stage change agents or the system are meant to make needs a producer.
fn unfired_events(c: &mut Ctx) {
    let fired = fired_events(c);
    let pb = c.pb;
    let mut said = BTreeSet::new();
    for (ti, t) in pb.objects.types.iter().enumerate() {
        let Some(st) = &t.states else { continue };
        for (i, tr) in st.transitions.iter().enumerate() {
            let machine = tr.by.iter().any(|b| matches!(b.as_str(), "agent" | "system"));
            if machine
                && !fired.contains(&tr.event)
                && !desk_departure_fires(c, &t.name, tr)
                && said.insert((t.name.clone(), tr.event.clone()))
            {
                c.err(
                    "event_never_fired",
                    "objects.yaml",
                    &format!("types.{ti}.states.transitions.{i}"),
                    format!(
                        "{}: {} is meant to happen without the owner, but no workflow, wait or engine job makes it.",
                        t.title, tr.event
                    ),
                )
                .fix("Fire it from a workflow step (playbooks.move), or give it only to the owner.");
            }
        }
    }
}

/// Every stored field is filled by something.
fn unfilled_fields(c: &mut Ctx) {
    let pb = c.pb;
    let split = |s: &str| s.split_once('.').map(|(a, b)| (a.to_string(), b.to_string()));
    let mut have: BTreeSet<(String, String)> = BTreeSet::new();
    if uses_job_search_tool(pb, job_search_fee::TOOL) {
        have.insert(("js_client".into(), "fee_charge".into()));
    }
    for r in &pb.sales.research {
        have.extend(r.fills.iter().filter_map(|f| split(f)));
    }
    let o = &pb.sales.onboarding;
    have.extend(o.form.iter().map(|f| (o.object_type.clone(), f.field.clone())));
    for s in &pb.delivery.steps {
        have.extend(s.produces.iter().filter_map(|f| split(f)));
    }
    let mut by_name: BTreeSet<String> = BTreeSet::new();
    for w in &pb.workflows {
        for n in &w.definition.nodes {
            // A file imported in code fills the fields its columns are mapped to.
            if n.config.get("tool").and_then(|v| v.as_str()) == Some("objects.import")
                && let (Some(ty), Some(m)) = (
                    n.config.pointer("/input/type").and_then(|v| v.as_str()),
                    n.config.pointer("/input/mapping").and_then(|v| v.as_object()),
                )
            {
                have.extend(m.values().filter_map(|f| f.as_str()).map(|f| (ty.to_string(), f.to_string())));
            }
            let Some(fs) = n.config.pointer("/input/fields").and_then(|v| v.as_object()) else { continue };
            match n.config.pointer("/input/type").and_then(|v| v.as_str()) {
                Some(ty) => have.extend(fs.keys().map(|k| (ty.to_string(), k.clone()))),
                None => by_name.extend(fs.keys().cloned()),
            }
        }
    }
    for (ti, t) in pb.objects.types.iter().enumerate() {
        for (i, f) in t.fields.iter().enumerate() {
            let filled = matches!(f.kind.as_str(), "computed" | "relation")
                || f.rollup.is_some()
                || have.contains(&(t.name.clone(), f.name.clone()))
                || by_name.contains(&f.name);
            if !filled {
                c.err("field_never_filled", "objects.yaml", &format!("types.{ti}.fields.{i}"), format!("Nothing fills {}.{}, so it stays empty.", t.name, f.name))
                    .fix("Fill it from research, the onboarding form, a workflow step, or make it computed or a rollup; or remove it. The check sees a field as filled only when its name is written out: a value in an objects.import mapping, or a key under fields in a step's input. A mapping built by an expression is not read.");
            }
        }
    }
}

/// Money that code can work out is never written by an agent, and totals the engine keeps are
/// written by nobody else.
fn engine_money(c: &mut Ctx) {
    let pb = c.pb;
    let field = |ty: &str, name: &str| {
        pb.objects.types.iter().find(|t| t.name == ty).and_then(|t| t.fields.iter().find(|f| f.name == name))
    };
    let engine_only = |f: &crate::format::Field| f.rollup.is_some() || f.kind == "computed";
    let agents: BTreeSet<&str> = pb.team.agents.iter().map(|a| a.id.as_str()).collect();
    for (si, s) in pb.delivery.steps.iter().enumerate() {
        for (pi, p) in s.produces.iter().enumerate() {
            let Some((ty, name)) = p.split_once('.') else { continue };
            let Some(f) = field(ty, name) else { continue };
            if engine_only(f) {
                c.err("engine_field_written", "delivery.yaml", &format!("steps.{si}.produces.{pi}"), format!("{} says it produces {p}, which the playbook works out itself. Nothing else may write it.", s.title))
                    .fix("Remove it from produces; produce the records it is worked out from.");
            } else if f.kind == "money" && agents.contains(s.owner.as_str()) {
                c.err("agent_writes_money", "delivery.yaml", &format!("steps.{si}.produces.{pi}"), format!("{} has an agent produce the amount {p}. Amounts come from records and code, never from a model.", s.title))
                    .fix("Make it a rollup of the records it adds up, a computed field, or have the owner or a document import enter it.");
            }
        }
    }
    for w in &pb.workflows {
        let file = format!("workflows/{}.json", w.id);
        let agent_nodes: Vec<&str> =
            w.definition.nodes.iter().filter(|n| n.kind == "agent").map(|n| n.id.as_str()).collect();
        for n in &w.definition.nodes {
            let Some(fs) = n.config.pointer("/input/fields").and_then(|v| v.as_object()) else { continue };
            let ty = n.config.pointer("/input/type").and_then(|v| v.as_str());
            for (name, v) in fs {
                let f = match ty {
                    Some(ty) => field(ty, name),
                    None => pb.objects.types.iter().find_map(|t| t.fields.iter().find(|f| &f.name == name)),
                };
                let Some(f) = f else { continue };
                let text = v.to_string();
                if engine_only(f) {
                    c.err("engine_field_written", &file, "", format!("Step {} writes {name}, which the playbook works out itself. Nothing else may write it.", n.id))
                        .fix("Write the records it is worked out from instead.");
                } else if f.kind == "money"
                    && agent_nodes.iter().any(|a| text.contains(&format!("nodes.{a}.")))
                {
                    c.err("agent_writes_money", &file, "", format!("Step {} stores {name} from an agent's answer. Amounts come from records and code, never from a model.", n.id))
                        .fix("Make it a rollup or a computed field, or take it from the record or document it came from.");
                }
            }
        }
    }
}

/// Names a rendered message may read without being given them.
fn own_roots(c: &Ctx, ty: Option<&str>) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = [
        "fields",
        "params",
        "state",
        "record",
        "today",
        "now",
        "timezone",
        "currency",
        "outreach",
        "metrics",
        "listed",
        "report",
        "mailboxes",
        "item",
    ]
    .map(String::from)
    .into();
    if let Some(t) = ty.and_then(|t| c.type_of(t)) {
        out.insert(t.name.clone());
        out.extend(t.fields.iter().filter(|f| f.kind == "relation").map(|f| f.name.clone()));
    }
    out
}

/// A rendered message gets every value it uses, in the right shape, and no figures from a model.
fn rendered(c: &mut Ctx) {
    let pb = c.pb;
    let agents: BTreeMap<String, String> = pb
        .workflows
        .iter()
        .flat_map(|w| {
            w.definition
                .nodes
                .iter()
                .filter(|n| n.kind == "agent")
                .map(move |n| (format!("{}:{}", w.id, n.id), n.config.to_string()))
        })
        .collect();
    for w in &pb.workflows {
        let file = file_of(c, &w.id);
        for (i, n) in w.definition.nodes.iter().enumerate() {
            if n.config.get("tool").and_then(|v| v.as_str()) != Some("playbooks.render") {
                continue;
            }
            let input = n.config.get("input").cloned().unwrap_or_default();
            let mut ids: Vec<String> = input
                .get("message")
                .and_then(|v| v.as_str())
                .map(|m| vec![m.to_string()])
                .unwrap_or_default();
            ids.extend(
                input
                    .get("sequence")
                    .and_then(|v| v.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_string)),
            );
            let with = input.get("with").and_then(|v| v.as_object()).cloned().unwrap_or_default();
            // The record's type, when the render names a record from a query of one type.
            let ty =
                pb.objects
                    .types
                    .iter()
                    .find(|t| {
                        w.definition.nodes.iter().any(|x| {
                            x.config.pointer("/input/type").and_then(|v| v.as_str()) == Some(&t.name)
                        })
                    })
                    .map(|t| t.name.clone());
            let mut said: BTreeSet<String> = BTreeSet::new();
            for m in ids {
                let Some(msg) = pb.messages.iter().find(|x| x.meta.id == m) else { continue };
                let Ok(t) = Template::parse(&msg.body) else { continue };
                let mut paths = t.paths();
                if let Some(s) = msg.meta.subject.as_deref().and_then(|s| Template::parse(s).ok()) {
                    paths.extend(s.paths());
                }
                // The record's type: the one the workflow queries, or else every type that has all
                // the fields the message reads.
                let mut roots =
                    own_roots(c, if input.get("record").is_some() { ty.as_deref() } else { None });
                if input.get("record").is_some() {
                    let read: BTreeSet<&str> = paths
                        .iter()
                        .filter_map(|p| p.strip_prefix("fields."))
                        .map(|f| f.split('.').next().unwrap_or(f))
                        .collect();
                    for t in pb
                        .objects
                        .types
                        .iter()
                        .filter(|t| read.iter().all(|f| t.fields.iter().any(|x| x.name == *f)))
                    {
                        roots.extend(own_roots(c, Some(&t.name)));
                    }
                }
                for p in paths {
                    let root_of = p.split('.').next().unwrap_or_default().to_string();
                    if !said.insert(format!("{m}:{root_of}")) && with.contains_key(&root_of) {
                        continue;
                    }
                    let mut parts = p.split('.');
                    let root = parts.next().unwrap_or_default().to_string();
                    let deeper = parts.next().is_some();
                    if roots.contains(&root) && !(root == "item") {
                        if root == "report"
                            && input.get("since_last_report").and_then(|v| v.as_bool()) != Some(true)
                        {
                            c.err(
                                "render_missing_value",
                                &file,
                                &format!("definition.nodes.{i}"),
                                format!("{m} reads {p}, which only a report since the last one has."),
                            )
                            .fix("Render it with since_last_report: true and the record it reports to.");
                        }
                        if root == "metrics" || root == "listed" {
                            let id = p.split('.').nth(1).unwrap_or_default();
                            if !pb.measure.metrics.iter().any(|x| x.id == id) {
                                c.err(
                                    "render_missing_value",
                                    &file,
                                    &format!("definition.nodes.{i}"),
                                    format!("{m} reads {p}, but there is no metric {id}."),
                                );
                            }
                        }
                        continue;
                    }
                    let Some(given) = with.get(&root) else {
                        c.err(
                            "render_missing_value",
                            &file,
                            &format!("definition.nodes.{i}"),
                            format!("{m} reads {p}, but {} does not give it in `with`.", n.id),
                        )
                        .fix("Give it in `with`, or work it out in code with a metric (metrics.<id>).");
                        continue;
                    };
                    let src = given.to_string();
                    let from_agent = agents.keys().any(|k| {
                        let node = k.split(':').nth(1).unwrap_or_default();
                        k.starts_with(&format!("{}:", w.id)) && src.contains(&format!("nodes.{node}.output"))
                    });
                    if from_agent {
                        c.err("agent_figures", &file, &format!("definition.nodes.{i}"), format!("{m} shows {root} from an agent's answer. Money, counts and dates in a message come from records, worked out in code."))
                            .fix("Use metrics.<id> in the message, or a tool step's output.");
                    } else if deeper
                        && given.is_string()
                        && !src.contains("output")
                        && !src.contains("{{ item")
                    {
                        c.err(
                            "render_missing_value",
                            &file,
                            &format!("definition.nodes.{i}"),
                            format!(
                                "{m} reads {p}, but {root} is given as plain text, so it has no {}.",
                                p.split('.').nth(1).unwrap_or_default()
                            ),
                        );
                    }
                }
            }
        }
    }
}

/// A value a message reads that nothing in the playbook ever gives: no workflow passes it, the
/// engine does not add it (record, params, metrics, outreach, today), and it is not the invoice
/// the billing engine fills in.
fn ungiven_values(c: &mut Ctx) {
    let pb = c.pb;
    let mut given: BTreeSet<String> = own_roots(c, None);
    for t in &pb.objects.types {
        given.insert(t.name.clone());
        given.extend(t.fields.iter().filter(|f| f.kind == "relation").map(|f| f.name.clone()));
    }
    for w in &pb.workflows {
        for n in &w.definition.nodes {
            if let Some(m) = n.config.pointer("/input/with").and_then(|v| v.as_object()) {
                given.extend(m.keys().cloned());
            }
        }
    }
    let billed: BTreeSet<&str> = pb.billing.invoices.iter().map(|b| b.message.as_str()).collect();
    for m in &pb.messages {
        let Ok(t) = Template::parse(&m.body) else { continue };
        let mut said = BTreeSet::new();
        for p in t.paths() {
            let root = p.split('.').next().unwrap_or_default().to_string();
            let engine = (root == "invoice" && billed.contains(m.meta.id.as_str()))
                || root == "form"
                || (root == "said"
                    && m.meta.id == job_search_fee::MESSAGE
                    && uses_job_search_tool(pb, job_search_fee::QUOTE));
            if !given.contains(&root) && !engine && said.insert(root.clone()) {
                c.err("value_never_given", &m.path, "", format!("{} reads {root}, but nothing in the playbook gives it, so it would render empty or fail.", m.meta.id))
                    .fix("Give it from a workflow's render step, or use a record field, an answer or a metric.");
            }
        }
    }
}

/// Each promise in the offer names what delivers it.
fn offer_backed(c: &mut Ctx) {
    let pb = c.pb;
    let mut known: BTreeSet<String> = BTreeSet::new();
    known.extend(pb.delivery.steps.iter().map(|s| s.id.clone()));
    known.extend(pb.workflows.iter().map(|w| w.id.clone()));
    known.extend(pb.routines.routines.iter().map(|r| r.id.clone()));
    known.extend(pb.billing.invoices.iter().map(|b| b.id.clone()));
    for (list, items) in
        [("deliverables", &pb.business.offer.deliverables), ("includes", &pb.business.offer.includes)]
    {
        for (i, it) in items.iter().enumerate() {
            let at = format!("offer.{list}.{i}");
            match it {
                OfferItem::Plain(w) => {
                    c.err("offer_unbacked", "business.yaml", &at, format!("\"{w}\" names nothing that delivers it."))
                        .fix("Write it as {what, by: [step, workflow, routine or billing ids]}; promise only what something does.");
                }
                OfferItem::Backed { what, by } => {
                    if by.is_empty() {
                        c.err(
                            "offer_unbacked",
                            "business.yaml",
                            &at,
                            format!("\"{what}\" names nothing that delivers it."),
                        );
                    }
                    for b in by.iter().filter(|b| !known.contains(*b)) {
                        c.err("offer_unbacked", "business.yaml", &at, format!("\"{what}\" is said to be delivered by {b}, which is not a step, workflow, routine or billing rule."));
                    }
                    // A workflow named here must be run by a scenario; that is checked with workflows.
                }
            }
        }
    }
}

/// Some routine looks for customers: it runs a workflow that records who it found and prepares a
/// first message to them (outreach.start), for the owner to approve. Who it finds may be the
/// customers themselves or people who refer them.
fn prospecting(c: &mut Ctx) {
    let pb = c.pb;
    let qt = &pb.sales.qualification.object_type;
    let finds = pb.routines.routines.iter().any(|r| {
        let Some(wid) = r.action.get("workflow").and_then(|v| v.as_str()) else { return false };
        pb.workflows.iter().find(|w| w.id == wid).is_some_and(|w| {
            let uses = |t: &str| {
                w.definition.nodes.iter().any(|n| n.config.get("tool").and_then(|v| v.as_str()) == Some(t))
            };
            // Records are made by a step, or by an agent of the playbook that may create them.
            let agent_creates = w.definition.nodes.iter().filter(|n| n.kind == "agent").any(|n| {
                let id = n.config.get("agent_id").and_then(|v| v.as_str()).unwrap_or_default();
                pb.team.agents.iter().any(|a| a.id == id && a.tools.iter().any(|t| t == "objects.create"))
            });
            (uses("objects.create") || agent_creates) && uses("outreach.start")
        })
    });
    if !finds {
        c.err("no_prospecting", "routines.yaml", "routines", format!("No routine looks for customers. A playbook must find {qt} records, or the people who refer them, itself, and prepare first messages; not only advise the owner how to."))
            .fix("Add a routine that runs a workflow which researches prospects, creates them and prepares first messages for approval.");
    }
}

/// The clock's rules are expressions, and exceptions it raises say how to recognise them.
fn clock_rules(c: &mut Ctx) {
    let pb = c.pb;
    let default_type = pb.sales.onboarding.object_type.clone();
    for (list, plays) in [("retention", &pb.sales.retention), ("upsell", &pb.sales.upsell)] {
        for (i, p) in plays.iter().enumerate() {
            let ty = p.object_type.clone().unwrap_or_else(|| default_type.clone());
            let at = format!("{list}.{i}.when");
            if crate::expr::parse(&p.when).is_err() {
                c.err("prose_rule", "sales.yaml", &at, format!("\"{}\" is not a rule the clock can work out.", p.when))
                    .fix("Write it as an expression over the record, such as state == 'active' and metrics.<id> > 0.");
                continue;
            }
            let mut roots = c.record_roots(&ty);
            roots.push(("metrics", None));
            roots.push(("record", None));
            c.expr("sales.yaml", &at, &p.when.clone(), &roots);
        }
    }
    for (i, s) in pb.sales.process.iter().enumerate() {
        if let Some(m) = &s.follow_up
            && !c.message(m)
        {
            c.err(
                "unknown_message",
                "sales.yaml",
                &format!("process.{i}.follow_up"),
                format!("There is no message {m}."),
            );
        }
        if let (Some(ev), Some((ty, _))) = (&s.if_silent, s.state.split_once('.')) {
            let ok = c
                .type_of(ty)
                .and_then(|t| t.states.as_ref())
                .is_some_and(|st| st.transitions.iter().any(|t| &t.event == ev));
            if !ok {
                c.err(
                    "unknown_event",
                    "sales.yaml",
                    &format!("process.{i}.if_silent"),
                    format!("{ty} has no event {ev}."),
                );
            }
        }
    }
    for (i, ex) in pb.delivery.exceptions.iter().enumerate() {
        if ex.raise_after_hours.is_some() && ex.detect.is_none() {
            c.err(
                "exception_undetected",
                "delivery.yaml",
                &format!("exceptions.{i}"),
                format!(
                    "{} is to be raised after {} hours, but nothing says how to recognise it.",
                    ex.id,
                    ex.raise_after_hours.unwrap_or(0)
                ),
            )
            .fix("Add detect: {type, state, if} so the daily clock finds it.");
        }
        if let Some(d) = &ex.detect {
            if c.type_of(&d.object_type).is_none() {
                c.err(
                    "unknown_type",
                    "delivery.yaml",
                    &format!("exceptions.{i}.detect"),
                    format!("There is no type {}.", d.object_type),
                );
            }
            if let Some(r) = &d.rule {
                let mut roots = c.record_roots(&d.object_type);
                roots.push(("metrics", None));
                c.expr("delivery.yaml", &format!("exceptions.{i}.detect.if"), &r.clone(), &roots);
            }
        }
    }
    for (i, r) in pb.routines.routines.iter().enumerate() {
        if r.schedule.get("timezone").and_then(|v| v.as_str()).is_some() {
            c.warn(
                "fixed_timezone",
                "routines.yaml",
                &format!("routines.{i}.schedule"),
                "The time zone is fixed in the file. Leave it out to use the workspace's.",
            );
        }
    }
}
