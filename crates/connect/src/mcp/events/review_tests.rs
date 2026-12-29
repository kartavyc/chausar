use super::*;
use chausar_kernel::{Clock, Module, Secret, testkit};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Selection(Mutex<Option<McpEventWatch>>);

struct Fixture(Arc<Selection>);

#[async_trait::async_trait]
impl Module for Fixture {
    fn name(&self) -> &'static str {
        "mcp_event_review_fixture"
    }

    fn register(&self, s: &mut Setup) {
        s.provide(self.0.clone());
        s.provide(Arc::new(ResolveWatch(|ctx, _, at| {
            if !matches!(&ctx.actor, Actor::Workflow { workflow_id, run_id, step: Some(step), .. }
                if workflow_id == &at.id && run_id == &format!("check:{}", at.id) && step == "check")
                || at.at != ctx.k.now()
            {
                return Err(Error::new(Code::NotAllowedNow, "Only a due routine can poll for MCP events."));
            }
            let selected = ctx.k.ext::<Selection>().unwrap().0.lock().unwrap().clone();
            Ok(DueWatch { watch: selected.ok_or_else(server_changed)?, anchor: ctx.k.now() })
        })));
    }
}

#[tokio::test]
async fn poll_review_names_the_current_selector_and_does_not_unseal_progress_or_credentials() {
    let selection = Arc::new(Selection::default());
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(crate::Connect::with(vec![])), Box::new(Fixture(selection.clone()))],
    );
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let url = "https://parcels.example.invalid/mcp";
    let server = owner
        .call(
            "mcp.add",
            json!({"name":"Parcels","transport":{
                "kind":"http", "url":url, "headers":{"Authorization":"Bearer synthetic-header-value"}
            }}),
        )
        .await
        .unwrap();
    let id = server["id"].as_str().unwrap();
    let connection = owner.read(|db| epoch(db, &get(db, ws, id)?)).unwrap();
    let watch = McpEventWatch {
        server_id: id.into(),
        name: "parcel.created".into(),
        arguments: serde_json::from_value(
            json!({"depot":"north","filter":{"api_token":"hidden-selector-value","after":null}}),
        )
        .unwrap(),
        connection,
        definition: "synthetic-definition".into(),
    };
    let routine = "rtn_test";
    let progress = Secret::new(json!({"cursor":"opaque-cursor-value"}).to_string());
    k.db().write(|tx| k.vault().put(tx, &mcp_events::progress_key(routine), &progress)).unwrap();
    *selection.0.lock().unwrap() = Some(watch.clone());
    let input = json!({"id":routine,"at":k.now()});
    assert!(owner.facts(POLL, &input).await.unwrap().1.unread.is_some());
    let checker = k.ctx(
        Actor::Workflow {
            workflow_id: routine.into(),
            run_id: format!("check:{routine}"),
            step: Some("check".into()),
            reach: None,
        },
        Some(ws),
    );
    owner
        .call(
            "permissions.save",
            json!({"policy":{
                "title":"Review parcel reads", "rule":"ask", "scope":{"tools":[POLL]}
            }}),
        )
        .await
        .unwrap();
    let err = checker.call(POLL, input).await.unwrap_err();
    assert_eq!(err.code, Code::ApprovalRequired);
    let err = err.data.unwrap();
    let approval = &err["approval_id"];
    let pending = owner.call("approvals.get", json!({"id":approval})).await.unwrap();
    let facts = &pending["facts"];
    let lines = facts["shown"].as_array().unwrap();
    let line = |label: &str| &lines.iter().find(|line| line["label"] == label).unwrap()["text"];
    assert_eq!(line("MCP connection"), format!("Parcels ({url})").as_str());
    assert_eq!(line("MCP event"), "parcel.created");
    assert_eq!(line("Scheduled routine"), routine);
    let arguments: Value = serde_json::from_str(line("MCP event arguments").as_str().unwrap()).unwrap();
    assert_eq!(arguments, json!({"depot":"north","filter":{"api_token":"[redacted]","after":null}}));
    assert_eq!(line("Note"), "Read up to 10 events from the last 2 days for this scheduled check.");
    assert_eq!(facts["content"], mcp_events::watch_key(&watch).unwrap().as_str());
    for hidden in ["opaque-cursor-value", "synthetic-header-value", "hidden-selector-value"] {
        assert!(!pending.to_string().contains(hidden));
    }

    selection.0.lock().unwrap().as_mut().unwrap().arguments.insert("depot".into(), json!("south"));
    let seen = &facts["bound"];
    assert!(seen.is_string());
    let stale =
        owner.call("approvals.answer", json!({"id":approval,"seen":seen,"approve":true})).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    let current = owner.call("approvals.get", json!({"id":approval})).await.unwrap();
    assert_eq!(current["state"], "pending");
    assert_ne!(&current["facts"]["bound"], seen);
    k.shutdown().await;
}
