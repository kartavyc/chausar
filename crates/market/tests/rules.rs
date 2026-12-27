//! The checker's rules fire on broken copies of the small engine-test playbook, and its own
//! scenario passes.

use chausar_market::check::{self, CheckReport};
use chausar_market::report::Level;
use chausar_market::{Market, Modules, load};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_outreach::Outreach),
        Box::new(chausar_dashboards::Dashboards),
        Box::new(chausar_agents::Agents),
        Box::new(Market::new(modules)),
    ]
}

fn files() -> BTreeMap<String, String> {
    load::read_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books")).unwrap()
}

async fn run(files: &BTreeMap<String, String>, others: &[(String, BTreeMap<String, String>)]) -> CheckReport {
    let m: Modules = Arc::new(modules);
    let (k, home) = chausar_market::scratch_engine(&m).await;
    let r = check::check(&k, files, others).await;
    k.shutdown().await;
    let _ = std::fs::remove_dir_all(home);
    r
}

fn codes(r: &CheckReport) -> Vec<String> {
    r.problems.iter().filter(|p| p.level == Level::Error).map(|p| p.code.clone()).collect()
}

fn edit(f: &mut BTreeMap<String, String>, file: &str, from: &str, to: &str) {
    let t = f.get_mut(file).unwrap();
    assert!(t.contains(from), "{file}: {from}");
    *t = t.replacen(from, to, 1);
}

fn yaml(f: &mut BTreeMap<String, String>, file: &str, change: impl FnOnce(&mut Value)) {
    let t = f.get_mut(file).unwrap();
    let mut y: Value = serde_norway::from_str(t).unwrap();
    change(&mut y);
    *t = serde_norway::to_string(&y).unwrap();
}

fn expect(r: &CheckReport, want: &[&str]) {
    let c = codes(r);
    for w in want {
        assert!(c.iter().any(|x| x == w), "expected {w} in {c:?}");
    }
}

/// The fixture's own scenario passes, and the only errors are the depth rules a test playbook
/// does not try to meet.
#[tokio::test]
async fn the_fixture_scenario_passes() {
    let r = run(&files(), &[]).await;
    let depth =
        ["too_shallow", "unexplained_estimate", "missing_scenario", "no_prospecting", "no_repeat_run"];
    let other: Vec<String> = r
        .problems
        .iter()
        .filter(|p| p.level != Level::Warning && !depth.contains(&p.code.as_str()))
        .map(|p| format!("{:?} {} {} {}", p.level, p.code, p.file, p.message))
        .collect();
    assert!(other.is_empty(), "{}", other.join("\n"));
    assert_eq!(r.scenarios.len(), 1);
    assert_eq!(r.scenarios[0].failed, 0, "{:#?}", r.scenarios);
    assert!(r.scenarios[0].passed >= 3);
}

#[tokio::test]
async fn thin_and_unsafe_changes_are_refused() {
    let mut f = files();
    // A price with a default the owner never set.
    edit(
        &mut f,
        "playbook.yaml",
        "    kind: money\n    sample: \"3000\"",
        "    kind: money\n    default: \"3000\"\n    sample: \"3000\"",
    );
    // A step with no failure path and no owner.
    yaml(&mut f, "delivery.yaml", |y| {
        let s = y["steps"][0].as_object_mut().unwrap();
        s.remove("if_fails");
        s.remove("owner");
    });
    let r = run(&f, &[]).await;
    expect(&r, &["priced_default", "no_failure_path", "no_owner"]);
}

#[tokio::test]
async fn a_copied_playbook_is_refused() {
    let mut f = files();
    // Long enough lines to count as copying.
    let long = "When the client sends their receipts for the month we enter each one against the right account and keep the paper copy.\n";
    let i = f.get_mut("instructions/helper.md").unwrap();
    for _ in 0..3 {
        i.push_str(long);
    }
    let r = run(&f, &[("other".into(), f.clone())]).await;
    assert!(codes(&r).iter().any(|x| x == "copied_text"), "{:?}", codes(&r));
    // Structure any author writes the same way is not copying: the same workflows, states and
    // schedules with different words.
    let structure: std::collections::BTreeMap<String, String> = f
        .iter()
        .filter(|(p, _)| !p.starts_with("instructions/") && !p.starts_with("messages/"))
        .filter(|(p, _)| !matches!(p.as_str(), "business.yaml" | "sales.yaml" | "README.md"))
        .map(|(p, t)| (p.clone(), t.clone()))
        .collect();
    let mut own = files();
    own.retain(|p, _| !p.starts_with("samples/") && !p.starts_with("skills/") && !p.starts_with("research/"));
    let r = run(&own, &[("other".into(), structure)]).await;
    assert!(!codes(&r).iter().any(|x| x == "copied_text"), "{:?}", codes(&r));
}

#[tokio::test]
async fn the_review_rules_fire() {
    let mut f = files();
    // An agent that may approve on the owner's behalf.
    edit(&mut f, "team.yaml", "tools: [objects.get]", "tools: [outreach.approve, objects.get]");
    // Nothing fills a field.
    edit(
        &mut f,
        "objects.yaml",
        "      - {name: plan, title: Plan, kind: select, options: [monthly, pilot]}",
        "      - {name: plan, title: Plan, kind: select, options: [monthly, pilot]}\n      - {name: notes, title: Notes, kind: text}",
    );
    // A question nothing reads.
    edit(
        &mut f,
        "playbook.yaml",
        "  - id: desk_mailbox",
        "  - id: unused_answer\n    question: What colour is the shop?\n    kind: text\n    sample: blue\n  - id: desk_mailbox",
    );
    let r = run(&f, &[]).await;
    expect(&r, &["approve_by_machine", "field_never_filled", "unused_parameter"]);
}

/// The money rule agreed after the review: an amount code can work out is never written by an
/// agent, and a total the engine keeps is written by nothing else.
#[tokio::test]
async fn money_is_never_written_by_an_agent() {
    let mut f = files();
    yaml(&mut f, "delivery.yaml", |y| {
        y["steps"][0]["produces"].as_array_mut().unwrap().push(json!("tb_client.paid_total"));
    });
    let r = run(&f, &[]).await;
    expect(&r, &["engine_field_written"]);

    let mut f = files();
    yaml(&mut f, "delivery.yaml", |y| y["steps"][0]["owner"] = json!("helper"));
    let r = run(&f, &[]).await;
    expect(&r, &["agent_writes_money"]);
}

/// Onboarding answers are stored only after a person's choice.
#[tokio::test]
async fn an_ungated_form_is_refused() {
    let mut f = files();
    let w = r#"{"id": "apply", "title": "Store answers", "summary": "Stores the answers at once.", "definition": {
      "inputs": [{"id": "client_id", "label": "Client", "kind": "text", "required": false}],
      "nodes": [
        {"id": "start", "kind": "trigger", "title": "Started", "config": {"on": "manual"}, "position": {"x": 0, "y": 0}},
        {"id": "apply", "kind": "tool", "title": "Store", "config": {"tool": "playbooks.form_apply", "input": {"installation": "{{ settings.playbook }}", "record": "{{ trigger.client_id }}", "answers": {}}}, "position": {"x": 200, "y": 0}},
        {"id": "done", "kind": "end", "title": "Done", "config": {}, "position": {"x": 400, "y": 0}}
      ],
      "edges": [{"from": "start", "to": "apply"}, {"from": "apply", "to": "done"}]}}"#;
    f.insert("workflows/apply.json".into(), w.into());
    let r = run(&f, &[]).await;
    expect(&r, &["ungated_form"]);
}

#[tokio::test]
async fn the_owners_refusals_are_reported_against_the_file() {
    let mut f = files();
    edit(
        &mut f,
        "workflows/welcome.json",
        r#"{"from": "go", "to": "done"}"#,
        r#"{"from": "go", "to": "nowhere"}"#,
    );
    let r = run(&f, &[]).await;
    assert!(
        r.problems.iter().any(|p| p.level == Level::Error && p.file == "workflows/welcome.json"),
        "{:#?}",
        r.problems
    );
}

/// A playbook asking for deleting or changing permissions is reported in the words installing
/// refuses it with.
#[tokio::test]
async fn asking_for_admin_or_delete_is_reported() {
    let mut f = files();
    yaml(&mut f, "playbook.yaml", |y| {
        y["permissions"] = json!([
            {"id": "a", "title": "Read your invoices", "why": "So reminders carry the right amount and date.", "rule": "allow", "tools": ["permissions.save"], "agents": ["helper"]},
            {"id": "b", "title": "Tidy up", "why": "So old records do not pile up over the months.", "rule": "allow", "tools": ["workflows.remove"], "agents": ["helper"]}
        ]);
    });
    let r = run(&f, &[]).await;
    let said: Vec<&str> =
        r.problems.iter().filter(|p| p.code == "grant_refused").map(|p| p.message.as_str()).collect();
    assert!(said.iter().any(|m| m.contains("changes permissions")), "{said:?}");
    assert!(said.iter().any(|m| m.contains("deletes things for good")), "{said:?}");
}

/// A question to a model that the scenario did not script fails at once, naming the scenario
/// step and the question, instead of waiting for a model that the check never asks.
#[tokio::test(flavor = "multi_thread")]
async fn an_unscripted_question_fails_at_once_and_says_where() {
    let mut f = files();
    let w = r#"{"id": "ask", "title": "Ask a question", "summary": "Asks an agent one thing.", "definition": {
      "inputs": [],
      "nodes": [
        {"id": "start", "kind": "trigger", "title": "Started", "config": {"on": "manual"}, "position": {"x": 0, "y": 0}},
        {"id": "think", "kind": "tool", "title": "Think", "config": {"tool": "agents.ask", "input": {"prompt": "Which shelf do the receipts go on?"}}, "position": {"x": 200, "y": 0}},
        {"id": "done", "kind": "end", "title": "Done", "config": {}, "position": {"x": 400, "y": 0}}
      ],
      "edges": [{"from": "start", "to": "think"}, {"from": "think", "to": "done"}]}}"#;
    f.insert("workflows/ask.json".into(), w.into());
    f.insert("tests/ask.yaml".into(), "id: ask\ntitle: An unscripted question\nkind: normal\nfixtures: []\nsteps:\n  - workflow: {id: ask, input: {}, expect: {}}\n".into());
    let started = std::time::Instant::now();
    let r =
        tokio::time::timeout(std::time::Duration::from_secs(90), run(&f, &[])).await.expect("the check hung");
    assert!(started.elapsed().as_secs() < 60);
    let said: Vec<String> = r.problems.iter().map(|p| p.message.clone()).collect();
    let hit = said.iter().find(|m| m.contains("No scripted reply")).unwrap_or_else(|| panic!("{said:#?}"));
    assert!(hit.contains("tests/ask.yaml") && hit.contains("step 1") && hit.contains("Which shelf"), "{hit}");
}

/// A workflow made of the given nodes and edges, started by hand.
fn workflow(id: &str, nodes: Value, edges: Value) -> String {
    let mut all = vec![
        json!({"id": "start", "kind": "trigger", "title": "Started", "config": {"on": "manual"}, "position": {"x": 0, "y": 0}}),
    ];
    all.extend(nodes.as_array().unwrap().iter().cloned());
    json!({"id": id, "title": format!("Test {id}"), "summary": "A workflow made for one rule's test.", "definition": {
        "inputs": [{"id": "client_id", "label": "Client", "kind": "text", "required": false}],
        "nodes": all, "edges": edges}})
    .to_string()
}

fn node(id: &str, kind: &str, config: Value) -> Value {
    json!({"id": id, "kind": kind, "title": id, "config": config, "position": {"x": 0, "y": 0}})
}

fn end(id: &str) -> Value {
    node(id, "end", json!({}))
}

/// The errors with this code, as "file: message", so a failure says what fired where.
fn said(r: &CheckReport, code: &str) -> Vec<String> {
    r.problems
        .iter()
        .filter(|p| p.level == Level::Error && p.code == code)
        .map(|p| format!("{}: {}", p.file, p.message))
        .collect()
}

fn refused(r: &CheckReport, code: &str, file: &str, words: &str) {
    let s = said(r, code);
    assert!(
        s.iter().any(|m| m.starts_with(file) && m.contains(words)),
        "{code} on {file} with \"{words}\": {s:#?}\nall: {:?}",
        codes(r)
    );
}

/// Section E of docs/reviews/reference-playbook.md, one broken copy of tidy-books at a time:
/// each rule refuses what it should, and says where. The reference playbook passes all of them
/// (tests/reference.rs asserts no errors at all).
#[tokio::test(flavor = "multi_thread")]
async fn section_e_each_rule_refuses_what_it_should() {
    // A workflow no scenario runs.
    let mut f = files();
    f.insert(
        "workflows/idle.json".into(),
        workflow("idle", json!([end("done")]), json!([{"from": "start", "to": "done"}])),
    );
    let r = run(&f, &[]).await;
    refused(&r, "workflow_not_run", "workflows/idle.json", "No scenario runs the workflow idle");

    // An agent step with no scripted answer, and one scripted in the wrong shape.
    let think = node(
        "think",
        "agent",
        json!({"agent_id": "helper", "prompt": "Read the shop's name from the reply.", "answer": [{"id": "shop", "label": "Shop", "kind": "text"}, {"id": "hours", "label": "Hours", "kind": "number"}]}),
    );
    let mut f = files();
    f.insert(
        "workflows/read.json".into(),
        workflow(
            "read",
            json!([think, end("done")]),
            json!([{"from": "start", "to": "think"}, {"from": "think", "to": "done"}]),
        ),
    );
    f.insert("tests/read.yaml".into(), "id: read\ntitle: Reading a reply\nkind: normal\nfixtures: []\nsteps:\n  - workflow: {id: read, input: {}, expect: {}}\n".into());
    let r = run(&f, &[]).await;
    refused(&r, "agent_unscripted", "workflows/read.json", "think");
    let mut f2 = f.clone();
    f2.insert(
        "tests/read.yaml".into(),
        "id: read\ntitle: Reading a reply\nkind: normal\nfixtures: []\nsteps:\n  - workflow: {id: read, input: {}, answers: {think: {shop: Asha Stores, hours: many, colour: blue}}, expect: {}}\n".into(),
    );
    let r = run(&f2, &[]).await;
    refused(&r, "answer_shape", "tests/read.yaml", "think.hours should be number");
    refused(&r, "answer_shape", "tests/read.yaml", "declares no answer field colour");

    // A person's choice that changes nothing, a stage change nothing makes, a question nothing
    // reads and a field nothing fills.
    let mut f = files();
    edit(
        &mut f,
        "workflows/welcome.json",
        r#"{"from": "ask", "port": "decline", "to": "no"}"#,
        r#"{"from": "ask", "port": "decline", "to": "go"}"#,
    );
    edit(
        &mut f,
        "objects.yaml",
        "        - {from: active, event: end, to: ended, by: [owner]}",
        "        - {from: active, event: end, to: ended, by: [owner]}\n        - {from: active, event: pause, to: prospect, by: [system]}",
    );
    edit(
        &mut f,
        "playbook.yaml",
        "  - id: desk_mailbox",
        "  - id: unused_answer\n    question: What colour is the shop?\n    kind: text\n    sample: blue\n  - id: desk_mailbox",
    );
    edit(
        &mut f,
        "objects.yaml",
        "      - {name: plan, title: Plan, kind: select, options: [monthly, pilot]}",
        "      - {name: plan, title: Plan, kind: select, options: [monthly, pilot]}\n      - {name: notes, title: Notes, kind: text}",
    );
    let r = run(&f, &[]).await;
    refused(
        &r,
        "choice_changes_nothing",
        "workflows/welcome.json",
        "Every choice in ask leads to the same place",
    );
    refused(&r, "event_never_fired", "objects.yaml", "pause");
    refused(&r, "unused_parameter", "playbook.yaml", "unused_answer");
    refused(&r, "field_never_filled", "objects.yaml", "notes");

    // A message rendered without a value it reads, and money in a message from an agent's answer.
    let mut f = files();
    f.insert(
        "messages/hours-note.md".into(),
        "---\nid: hours-note\ntitle: Hours this month\nchannel: email\naudience: client\npurpose: Tell a client the hours spent this month.\nsubject: \"Your hours this month\"\napproval: always\nvariables: [fields, params, hours, total]\n---\nHello {{ fields.name }},\n\nWe spent {{ hours }} hours on your books this month, which comes to {{ total }}.\n\nRegards,\n{{ params.business_name }}\n".into(),
    );
    let think = node(
        "think",
        "agent",
        json!({"agent_id": "helper", "prompt": "Add up the month's hours.", "answer": [{"id": "total", "label": "Total", "kind": "money"}]}),
    );
    let render = node(
        "note",
        "tool",
        json!({"tool": "playbooks.render", "input": {"installation": "{{ settings.playbook }}", "record": "{{ trigger.client_id }}", "message": "hours-note", "with": {"total": "{{ nodes.think.output.total }}"}}}),
    );
    f.insert(
        "workflows/hours.json".into(),
        workflow("hours", json!([think, render, end("done")]), json!([{"from": "start", "to": "think"}, {"from": "think", "to": "note"}, {"from": "note", "to": "done"}])),
    );
    let r = run(&f, &[]).await;
    refused(&r, "render_missing_value", "workflows/hours.json", "hours-note reads hours");
    refused(&r, "agent_figures", "workflows/hours.json", "hours-note shows total from an agent's answer");

    // A part of the offer nothing delivers.
    let mut f = files();
    edit(
        &mut f,
        "business.yaml",
        "    - {what: A welcome and start, by: [welcome]}",
        "    - {what: A welcome and start, by: [welcome]}\n    - {what: A yearly tax review, by: [tax-review]}",
    );
    let r = run(&f, &[]).await;
    refused(&r, "offer_unbacked", "business.yaml", "A yearly tax review");

    // No routine that finds customers: tidy-books has none, and is refused for it.
    let r = run(&files(), &[]).await;
    assert!(!said(&r, "no_prospecting").is_empty(), "{:?}", codes(&r));

    // A condition whose "no" goes nowhere.
    let mut f = files();
    let get = node("get", "tool", json!({"tool": "objects.get", "input": {"id": "{{ trigger.client_id }}"}}));
    let cond = node(
        "active",
        "condition",
        json!({"rules": [{"left": "{{ nodes.get.output.state }}", "op": "eq", "right": "active"}]}),
    );
    f.insert(
        "workflows/check.json".into(),
        workflow("check", json!([get, cond, end("done")]), json!([{"from": "start", "to": "get"}, {"from": "get", "to": "active"}, {"from": "active", "port": "yes", "to": "done"}])),
    );
    let r = run(&f, &[]).await;
    refused(&r, "hidden_no", "workflows/check.json", "Nothing happens when active is \"no\"");

    // Writing to a client's customers from the business's own mailbox, and naming a mailbox
    // owner that is not one of the playbook's types.
    let mut f = files();
    f.insert(
        "messages/to-customer.md".into(),
        "---\nid: to-customer\ntitle: A note to a client's customer\nchannel: email\naudience: client_customer\npurpose: Ask a client's customer for a missing receipt.\nsubject: \"A receipt for {{ fields.name }}\"\napproval: always\nvariables: [fields, params]\n---\nHello,\n\nWe keep the books for {{ fields.name }}. Could you send the receipt for last month's order?\n\nRegards,\n{{ params.business_name }}\n".into(),
    );
    let render = node(
        "note",
        "tool",
        json!({"tool": "playbooks.render", "input": {"installation": "{{ settings.playbook }}", "record": "{{ trigger.client_id }}", "message": "to-customer"}}),
    );
    let send = |from: Value| {
        node(
            "send",
            "tool",
            json!({"tool": "outreach.start", "input": {"recipient": {"address": "buyer@example.invalid", "channel": "email"}, "from": from, "about": {"type": "tb_client", "id": "{{ trigger.client_id }}"}, "purpose": "receipt_request", "steps": [{"subject": "{{ nodes.note.output.subject }}", "text": "{{ nodes.note.output.body }}"}], "approval": "each"}}),
        )
    };
    let edges = json!([{"from": "start", "to": "note"}, {"from": "note", "to": "send"}, {"from": "send", "to": "done"}]);
    f.insert(
        "workflows/own.json".into(),
        workflow(
            "own",
            json!([render.clone(), send(json!({"connection_id": "con_desk"})), end("done")]),
            edges.clone(),
        ),
    );
    f.insert(
        "workflows/stranger.json".into(),
        workflow(
            "stranger",
            json!([
                render,
                send(json!({"whose": {"type": "shop_owner", "id": "{{ trigger.client_id }}"}})),
                end("done")
            ]),
            edges,
        ),
    );
    let r = run(&f, &[]).await;
    refused(&r, "customers_from_own_account", "workflows/own.json", "to-customer");
    refused(&r, "unknown_whose", "workflows/stranger.json", "shop_owner");
    assert!(said(&r, "customers_from_own_account").iter().all(|m| !m.starts_with("workflows/stranger.json")));
}

/// A monthly price says how a part month is charged, and a letter that says something was
/// removed is sent only by a workflow that removes it.
#[tokio::test(flavor = "multi_thread")]
async fn part_months_and_removals_are_checked() {
    let mut f = files();
    edit(&mut f, "business.yaml", ", part_month: part_months}", "}");
    edit(&mut f, "playbook.yaml", "  - id: part_months\n", "  - id: part_months_unused\n");
    let r = run(&f, &[]).await;
    refused(&r, "part_month", "business.yaml", "Monthly bookkeeping");

    let mut f = files();
    f.insert(
        "messages/goodbye.md".into(),
        "---\nid: goodbye\ntitle: Goodbye\nchannel: email\naudience: client\npurpose: Say the books are closed.\nsubject: \"Goodbye\"\napproval: always\nvariables: [fields, params]\n---\nHello {{ fields.name }},\n\nWe have removed your details from our records.\n\nRegards,\n{{ params.business_name }}\n".into(),
    );
    let render = node(
        "note",
        "tool",
        json!({"tool": "playbooks.render", "input": {"installation": "{{ settings.playbook }}", "record": "{{ trigger.client_id }}", "message": "goodbye"}}),
    );
    f.insert(
        "workflows/bye.json".into(),
        workflow(
            "bye",
            json!([render, end("done")]),
            json!([{"from": "start", "to": "note"}, {"from": "note", "to": "done"}]),
        ),
    );
    let r = run(&f, &[]).await;
    refused(&r, "unbacked_removal", "workflows/bye.json", "goodbye says something was removed");
}
