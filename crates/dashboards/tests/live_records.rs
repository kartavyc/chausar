//! Private live tables use the reader's records and never enter a saved or shared report.
use chausar_business::Business;
use chausar_dashboards::Dashboards;
use chausar_kernel::{
    Ctx,
    testkit::{self, agent, owner},
};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
fn table() -> Value {
    json!({"id":"live","kind":"records","title":"Contact list","options":{"columns":["city"]},
        "query":{"records":{"type":"customer","where":[{"field":"city","op":"eq","value":"Pune"}],"sort":[{"field":"title","dir":"asc"}],"limit":25}}})
}
fn save(w: Value) -> Value {
    json!({"title":"Operations","pages":[{"title":"Daily","widgets":[w]}]})
}
#[tokio::test]
async fn live_tables_refresh_without_copying_rows_into_exports_snapshots_or_versions() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let c = owner(&k);
    let mut doc = save(table());
    doc["pages"][0]["widgets"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"text","id":"title","title":"Public summary","options":{"text":"Welcome"}}));
    let board = ok(&c, "dashboards.save", doc).await;
    let input = json!({"id":board["id"]});
    let initial = ok(&c, "dashboards.data", input.clone()).await;
    assert_eq!(initial["live"]["total"], 0, "{initial}");
    let row=ok(&agent(&k,"one"),"objects.create",json!({"type":"customer","fields":{"name":"Private contact","city":"Pune","email":"hidden@example.org"}})).await;
    let data = ok(&c, "dashboards.data", input.clone()).await;
    assert_eq!(data["live"]["rows"][0]["title"], "Private contact");
    assert_eq!(data["live"]["rows"][0]["fields"], json!({"city":"Pune"}));
    for op in [
        "dashboards.versions",
        "dashboards.snapshot",
        "dashboards.snapshots",
        "dashboards.publish_preview",
        "dashboards.export",
    ] {
        let result = ok(&c, op, input.clone()).await;
        assert!(!result.to_string().contains("Private contact"), "{op}");
        if matches!(op, "dashboards.publish_preview" | "dashboards.export") {
            assert!(result.to_string().contains("Welcome"));
            assert!(!result.to_string().contains("Contact list"));
            assert!(!result.to_string().contains("Pune"));
        }
    }
    ok(&c, "objects.update", json!({"id":row["id"],"fields":{"city":"Delhi"}})).await;
    assert_eq!(ok(&c, "dashboards.data", input).await["live"]["total"], 0);
}

#[tokio::test]
async fn live_tables_only_allow_existing_scalar_fields_and_reject_empty_public_pages() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let c = owner(&k);
    let d = ok(&c, "dashboards.save", save(table())).await;
    for op in ["dashboards.export", "dashboards.publish_preview"] {
        c.call(op, json!({"id":d["id"]})).await.expect_err(op);
    }
    for (path, value) in [
        ("/options/columns", json!(["unknown"])),
        ("/options/columns", json!(["city", "city"])),
        ("/query/records/limit", json!(5000)),
        ("/query", json!({"op":"objects.archive"})),
        ("/query/records", json!({"type":"customer","rows":[{"name":"not real"}]})),
    ] {
        let mut w = table();
        *w.pointer_mut(path).unwrap() = value;
        c.call("dashboards.save", save(w)).await.expect_err(path);
    }
}

#[tokio::test]
async fn a_reader_denied_the_source_cannot_get_it_through_a_dashboard() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let c = owner(&k);
    let reader = agent(&k, "assistant");
    ok(&c, "objects.create", json!({"type":"customer","fields":{"name":"Private contact","city":"Pune"}}))
        .await;
    let d = ok(&c, "dashboards.save", save(table())).await;
    let id = json!({"id":d["id"]});
    let first = ok(&reader, "dashboards.data", id.clone()).await;
    assert_eq!(first["live"]["rows"][0]["title"], "Private contact");
    ok(&c,"permissions.save",json!({"policy":{"title":"No records for this assistant","rule":"deny","scope":{"tools":["objects.query"],"agent_ids":["assistant"]}}})).await;
    reader.call("objects.query", json!({"type":"customer"})).await.expect_err("blocked read");
    let after = ok(&reader, "dashboards.data", id.clone()).await;
    assert!(after["live"]["error"].is_string(), "{after}");
    assert!(!after.to_string().contains("Private contact"));
    assert_eq!(ok(&c, "dashboards.data", id).await["live"]["rows"][0]["title"], "Private contact");
}

struct Draft;
impl chausar_kernel::Module for Draft {
    fn name(&self) -> &'static str {
        "draft_test"
    }
    fn register(&self, s: &mut chausar_kernel::Setup) {
        s.ops.add(chausar_kernel::Op::read("agents.ask", "Ask"), |_: Ctx, input: Value| async move {
            let prompt = input["prompt"].as_str().unwrap();
            assert!(!prompt.contains("Pune"));
            let mut widgets = vec![json!({"id":"live","title":"Today","kind":"records"})];
            if !prompt.contains("previous answer") {
                widgets.push(json!({"title":"Invalid","kind":"stat"}));
            }
            Ok(json!({"data":{"title":"Revised","pages":[{"title":"View","widgets":widgets}]}}))
        });
    }
}

#[tokio::test]
async fn drafting_keeps_live_filters_out_of_both_prompts_and_restores_them_on_save() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards), Box::new(Draft)]).await;
    let c = owner(&k);
    let d = ok(&c, "dashboards.save", save(table())).await;
    let revised = ok(&c, "dashboards.draft", json!({"id":d["id"],"prompt":"Change the title"})).await;
    let w = &revised["dashboard"]["pages"][0]["widgets"][0];
    assert_eq!(w["title"], "Today");
    assert_eq!(w["query"], table()["query"]);
}
