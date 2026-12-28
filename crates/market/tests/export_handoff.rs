//! A record edit can land both between workflow steps and while the move is checking its guard.

use chausar_kernel::{Code, Ctx, Module, Op, Setup, testkit};
use chausar_market::{Market, Modules, check, load};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::sync::Notify;

async fn call(c: &Ctx, tool: &str, input: Value) -> Value {
    c.call(tool, input).await.unwrap_or_else(|error| panic!("{tool}: {error:?}"))
}

#[derive(Clone, Default)]
struct GuardRead {
    reached: Arc<Notify>,
    resume: Arc<Notify>,
}

#[async_trait::async_trait]
impl Module for GuardRead {
    fn name(&self) -> &'static str {
        "guard_read"
    }

    fn register(&self, s: &mut Setup) {
        let gate = self.clone();
        s.ops.add(Op::read("outreach.about", "Read test outreach"), move |_: Ctx, _: Value| {
            let gate = gate.clone();
            async move {
                // The move has already read the record it will use for the guard.
                gate.reached.notify_one();
                gate.resume.notified().await;
                Ok(json!({"sequences": []}))
            }
        });
    }
}

#[tokio::test]
async fn move_rechecks_the_reviewed_version_in_the_transition_transaction() {
    let gate = GuardRead::default();
    let k = testkit::kernel(vec![
        Box::new(chausar_business::Business),
        Box::new(Market::new(Vec::new)),
        Box::new(gate.clone()),
    ])
    .await;
    let c = testkit::owner(&k);
    let editor = testkit::owner(&k);
    call(
        &c,
        "objects.type_save",
        json!({
            "name": "tb_client", "title": "Client", "plural": "Clients", "title_field": "name",
            "fields": [{"key": "name", "title": "Name", "kind": "text"}],
            "states": {"states": [{"name": "prospect", "title": "Prospect"}, {"name": "active", "title": "Active", "terminal": true}],
                       "transitions": [{"from": "prospect", "event": "start", "to": "active"}]}
        }),
    )
    .await;
    let client =
        call(&c, "objects.create", json!({"type": "tb_client", "fields": {"name": "Linden Shop"}})).await;
    let id = &client["id"];
    let files = load::read_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books"))
        .expect("test playbook");
    let mut input = json!({"files": files, "record": id, "event": "start", "version": client["version"]});
    let (move_result, edited) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(c.call("playbooks.move", input.clone()), async {
            gate.reached.notified().await;
            let edited =
                call(&editor, "objects.update", json!({"id": id, "fields": {"name": "Linden Books"}})).await;
            gate.resume.notify_one();
            edited
        })
    })
    .await
    .expect("the edit lands after the move's read");

    let err = move_result.expect_err("the competing edit wins");
    assert_eq!(err.code, Code::Conflict);
    assert_eq!(err.data, Some(json!({"version": edited["version"]})));
    let current = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(current["version"], edited["version"]);
    assert_eq!(current["state"], "prospect");

    // A fresh review of the edited record can still move it.
    input["version"] = edited["version"].clone();
    gate.resume.notify_one();
    let moved = call(&c, "playbooks.move", input.clone()).await;
    assert_eq!(moved["state"], "active");

    // The previous version conflicts even when the event would fail the guard on the new state.
    gate.resume.notify_one();
    let err = c.call("playbooks.move", input).await.expect_err("the move is stale");
    assert_eq!(err.code, Code::Conflict);
    assert_eq!(err.data, Some(json!({"version": moved["version"]})));
    k.shutdown().await;
}

async fn handoff_with_edit(from: &str, to: &str, edit: Value, expected_steps: Value, saved: Value) {
    const SCENARIO: &str = "tests/changed-after-signoff.yaml";
    const WORKFLOW: &str = "workflows/record-handoff.json";
    const SHIPMENT: &str = "$record:ep_shipment:LARK-EDIT";
    let mut files = load::read_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../playbooks/export-document-preparation"),
    )
    .expect("export playbook");
    files.retain(|name, _| !name.starts_with("tests/") || name == SCENARIO);
    let scenario = files.get_mut(SCENARIO).unwrap();
    scenario.truncate(scenario.find("  # A changed engagement").expect("shipment with signoff"));
    for step in [
        json!({"workflow": {
            "id": "record-handoff",
            "input": {"shipment_id": SHIPMENT, "receipt": "Receipt for the approved version"},
            "choices": {"confirm": "record"},
            "expect": {"output": {"output": {"status": "held"}, "steps": expected_steps}}
        }}),
        json!({"call": {"op": "objects.get", "input": {"id": SHIPMENT}, "expect": {"output": saved}}}),
    ] {
        scenario.push_str(&format!("  - {step}\n"));
    }

    // Insert a real edit at a predictable point in a test copy of the shipped workflow.
    let mut workflow: Value = serde_json::from_str(&files[WORKFLOW]).unwrap();
    workflow["definition"]["nodes"].as_array_mut().unwrap().push(json!({
        "id": "competing_edit", "kind": "tool", "title": "Apply the competing edit",
        "config": {"tool": "objects.update", "input": edit}, "position": {"x": 3600, "y": 450}
    }));
    let edges = workflow["definition"]["edges"].as_array_mut().unwrap();
    let edge = edges.iter_mut().find(|edge| edge["from"] == from && edge["to"] == to).expect("test boundary");
    edge["to"] = json!("competing_edit");
    edges.push(json!({"from": "competing_edit", "to": to}));
    files.insert(WORKFLOW.into(), workflow.to_string());

    let modules: Modules = Arc::new(chausar_engine::modules);
    let (k, home) = chausar_market::scratch_engine(&modules).await;
    let report = check::check(&k, &files, &[]).await;
    k.shutdown().await;
    let _ = std::fs::remove_dir_all(home);
    let scenario = report.scenarios.iter().find(|s| s.id == "changed-after-signoff").expect("scenario ran");
    assert_eq!((scenario.failed, scenario.blocked), (0, 0), "{:#?}", report.problems);
}

#[tokio::test(flavor = "multi_thread")]
async fn engagement_edit_after_the_question_holds_before_saving_the_receipt() {
    handoff_with_edit(
        "confirm",
        "file_now",
        json!({"id": "{{ nodes.client.output.id }}", "fields": {"forwarder": "North Pier Freight Review Desk"}}),
        json!([
            {"node_id": "competing_edit", "state": "done"},
            {"node_id": "final_compare", "output": {"result": false}},
            {"node_id": "evidence", "state": "skipped"}
        ]),
        json!({"state": "open", "version": 2}),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn receipt_replacement_after_save_holds_the_handoff() {
    handoff_with_edit(
        "evidence",
        "handoff",
        json!({
            "id": "{{ nodes.evidence.output.id }}", "version": "{{ nodes.evidence.output.version }}",
            "fields": {"handoff_ref": "Different receipt recorded after confirmation"}
        }),
        json!([
            {"node_id": "evidence", "output": {"version": 3, "fields": {"handoff_ref": "Receipt for the approved version"}}},
            {"node_id": "competing_edit", "output": {"version": 4}},
            {"node_id": "handoff", "error": {"code": "conflict", "data": {"version": 4}}}
        ]),
        json!({"state": "open", "version": 4, "fields": {"handoff_ref": "Different receipt recorded after confirmation"}}),
    )
    .await;
}
