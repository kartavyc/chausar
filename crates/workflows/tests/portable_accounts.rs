//! A shared workflow brings its steps, never the accounts they were set to. Invented data only.
mod common;
use chausar_kernel::{Ctx, Error, Module, Op, Setup, testkit};
use common::*;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default)]
struct Booking {
    calendar_id: String,
    title: String,
}

struct Calendar;
impl Module for Calendar {
    fn name(&self) -> &'static str {
        "calendar"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::read("calendar.book", "A test calendar"), |_: Ctx, _: Booking| async move {
            Ok::<_, Error>(json!({}))
        });
    }
}

async fn bench() -> Bench {
    let w = Arc::new(World::default());
    let mut parts = modules(&w, 0);
    parts.push(Box::new(Calendar));
    let k = testkit::kernel(parts).await;
    Bench { k, w }
}

fn chosen() -> Value {
    json!({
        "nodes": [
            start(),
            tool("book", "calendar.book", json!({"calendar_id": "private-calendar",
                "title": "Ask Pat about the private view"})),
            tool("free", "calendar.free", json!({"calendar_ids": ["private-one", "private-two"]})),
            tool("every", "calendar.events", json!({"calendar_ids": []})),
            node("browse", "browser", json!({"tool": "browser.open",
                "input": {"url": "https://shop.test", "profile": "private-profile"}})),
            tool("door", "tools.call", json!({"name": "browser.sites",
                "input": {"profile": "private-profile"}})),
            tool("ring", "phone.review", json!({"line_id": "private-line", "text": "Your order is ready"})),
            tool("mail", "inbox.send", json!({"to": "pat@shop.test", "text": "My line is busy",
                "from": {"connection_id": "private-connection", "account_id": "private-account"}})),
            tool("note", "shop.put", json!({"text": "Profile", "profile": "Careful buyer", "line_id": "Row 4"})),
        ],
        "edges": lines("start>book,book>free,free>every,every>browse,browse>door,door>ring,ring>mail,mail>note")
    })
}

fn input<'a>(definition: &'a Value, id: &str) -> &'a Value {
    let nodes = definition["nodes"].as_array().unwrap();
    &nodes.iter().find(|n| n["id"] == id).unwrap()["config"]["input"]
}

fn unbound(checked: &Value, node: &str) -> bool {
    checked["problems"].as_array().unwrap().iter().any(|p| {
        p["node"] == node && p["severity"] == "error" && p["message"] == "This step needs an account."
    })
}

fn assert_reset(definition: &Value) {
    assert_eq!(
        input(definition, "book"),
        &json!({"calendar_id": "", "title": "Ask Pat about the private view"})
    );
    assert_eq!(input(definition, "free")["calendar_ids"], json!(["", ""]));
    assert_eq!(input(definition, "every")["calendar_ids"], json!([]));
    assert_eq!(input(definition, "browse"), &json!({"url": "https://shop.test", "profile": ""}));
    assert_eq!(input(definition, "door")["input"]["profile"], "");
    assert_eq!(input(definition, "ring"), &json!({"line_id": "", "text": "Your order is ready"}));
    assert_eq!(
        input(definition, "mail"),
        &json!({"to": "pat@shop.test", "text": "My line is busy",
            "from": {"connection_id": "", "account_id": ""}})
    );
    // The same words mean something else in other steps.
    assert_eq!(
        input(definition, "note"),
        &json!({"text": "Profile", "profile": "Careful buyer", "line_id": "Row 4"})
    );
}

#[tokio::test]
async fn export_resets_every_choice_and_leaves_the_original_and_its_words_alone() {
    let b = bench().await;
    let w = b.op("workflows.save", json!({"title": "Visits", "definition": chosen()})).await;
    let before = b.op("workflows.get", json!({"id": w["id"]})).await;
    let file = b.op("workflows.export", json!({"id": w["id"]})).await;
    assert_reset(&file["definition"]);
    let after = b.op("workflows.get", json!({"id": w["id"]})).await;
    assert_eq!(after["definition"], before["definition"]);
    assert_eq!(after["hash"], before["hash"]);
    assert_eq!(input(&after["definition"], "book")["calendar_id"], "private-calendar");
    b.k.shutdown().await;
}

#[tokio::test]
async fn import_resets_choices_left_in_an_older_or_hand_written_file() {
    let b = bench().await;
    let file = json!({"format": "chausar.workflow", "version": 1, "title": "Visits", "definition": chosen()});
    let copy = b.op("workflows.import", file).await;
    let saved = b.op("workflows.get", json!({"id": copy["id"]})).await;
    assert_reset(&saved["definition"]);
    for node in ["book", "free", "browse", "door", "ring", "mail"] {
        assert!(unbound(&copy, node), "{node}: {}", copy["problems"]);
    }
    assert!(!unbound(&copy, "every") && !unbound(&copy, "note"));
    assert!(b.owner().call("workflows.publish", json!({"id": copy["id"]})).await.is_err());
    b.k.shutdown().await;
}

#[tokio::test]
async fn a_round_trip_goes_live_only_after_an_account_is_chosen_again() {
    let b = bench().await;
    let definition = json!({
        "nodes": [start(), tool("book", "calendar.book", json!({"calendar_id": "private-calendar"}))],
        "edges": lines("start>book")
    });
    let id = b.live(definition.clone()).await;
    let file = b.op("workflows.export", json!({"id": id})).await;
    let copy = b.op("workflows.import", file).await;
    assert!(unbound(&copy, "book"), "{}", copy["problems"]);
    assert!(b.owner().call("workflows.publish", json!({"id": copy["id"]})).await.is_err());

    let mut rebound = definition;
    rebound["nodes"][1]["config"]["input"]["calendar_id"] = json!("my-calendar");
    let changed = b
        .op("workflows.save", json!({"id": copy["id"], "definition": rebound, "revision": copy["revision"]}))
        .await;
    b.op("workflows.publish", json!({"id": copy["id"], "hash": changed["hash"]})).await;
    b.k.shutdown().await;
}

#[tokio::test]
async fn an_emptied_or_missing_setting_cannot_fall_back_to_another_account() {
    let b = bench().await;
    let definition = json!({
        "settings": {"values": {"desk": {"calendar": "private-calendar"}}},
        "nodes": [start(), tool("book", "calendar.book", json!({"calendar_id": "{{ settings.desk.calendar }}"}))],
        "edges": lines("start>book")
    });
    let id = b.live(definition.clone()).await;
    let file = b.op("workflows.export", json!({"id": id})).await;
    assert_eq!(input(&file["definition"], "book")["calendar_id"], "{{ settings.desk.calendar }}");
    assert_eq!(file["definition"]["settings"]["values"]["desk"]["calendar"], Value::Null);

    let mut missing = file.clone();
    missing["definition"]["settings"] = json!({});
    let mut old = file.clone();
    old["definition"] = definition.clone();
    for shared in [file, missing, old] {
        let copy = b.op("workflows.import", shared).await;
        assert!(unbound(&copy, "book"), "{}", copy["problems"]);
        let saved = b.op("workflows.get", json!({"id": copy["id"]})).await;
        assert!(!saved["definition"].to_string().contains("private-"));
        assert!(b.owner().call("workflows.publish", json!({"id": copy["id"]})).await.is_err());
    }

    let copy = b.op("workflows.import", b.op("workflows.export", json!({"id": id})).await).await;
    let mut rebound = definition;
    rebound["settings"]["values"]["desk"]["calendar"] = json!("my-calendar");
    let changed = b
        .op("workflows.save", json!({"id": copy["id"], "definition": rebound, "revision": copy["revision"]}))
        .await;
    b.op("workflows.publish", json!({"id": copy["id"], "hash": changed["hash"]})).await;
    b.k.shutdown().await;
}
