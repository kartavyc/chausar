//! `from` can say whose mailbox: the owner said which mailbox belongs to which client
//! (`connections.belongs`), and a message is sent from it only when it is about that client. Never
//! another account instead, and never a client's mailbox for somebody else's record.

mod common;
use chausar_kernel::Code;
use common::{Desk, connection};
use serde_json::{Value, json};

async fn org(d: &Desk, name: &str) -> String {
    d.ok("objects.create", json!({ "type": "organisation", "fields": { "name": name } })).await["id"]
        .as_str()
        .unwrap()
        .to_string()
}
/// Somebody at that client: a record that points to it with its relation field.
async fn at(d: &Desk, name: &str, client: &str) -> String {
    d.ok("objects.create", json!({ "type": "person", "fields": { "name": name, "organisation": client } }))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string()
}
fn whose(id: &str) -> Value {
    json!({ "whose": { "type": "organisation", "id": id } })
}
fn plan(from: Value, about: Option<(&str, &str)>) -> Value {
    let mut p = json!({
        "recipient": { "name": "Asha Rao", "address": "asha@example.com", "channel": "gmail" }, "purpose": "outreach",
        "steps": [{ "subject": "Your order", "text": "Hello Asha, your order is ready." }]
    });
    if !from.is_null() {
        p["from"] = from;
    }
    if let Some((t, i)) = about {
        p["about"] = json!({ "type": t, "id": i });
    }
    p
}
fn say(e: &chausar_kernel::Error) -> String {
    format!("{} {}", e.message, e.recovery.clone().unwrap_or_default())
}
/// Meera Textiles and Oak Joinery, each with a mailbox, and somebody at each.
struct Clients {
    meera: String,
    oak: String,
    asha: String,
    ravi: String,
}
async fn clients(d: &Desk) -> Clients {
    d.inbox.connect(connection("con_meera", "gmail", "hello@meera.example"));
    d.inbox.connect(connection("con_oak", "gmail", "hello@oak.example"));
    let (meera, oak) = (org(d, "Meera Textiles").await, org(d, "Oak Joinery").await);
    d.inbox.belongs("con_meera", Some(("organisation", &meera)));
    d.inbox.belongs("con_oak", Some(("organisation", &oak)));
    let (asha, ravi) = (at(d, "Asha Rao", &meera).await, at(d, "Ravi Nair", &oak).await);
    Clients { meera, oak, asha, ravi }
}

#[tokio::test(flavor = "multi_thread")]
async fn whose_picks_that_clients_mailbox_and_the_approval_shows_it() {
    let d = Desk::new().await;
    let c = clients(&d).await;
    // About somebody at the client, and about the client itself.
    for about in [("person", c.asha.as_str()), ("organisation", c.meera.as_str())] {
        let mut p = plan(whose(&c.meera), Some(about));
        p["purpose"] = json!("outreach");
        p["recipient"]["address"] = json!(format!("{}@example.com", about.0));
        let s = d.ok("outreach.start", p).await;
        assert_eq!(s["from"]["connection_id"], "con_meera", "{s:#}");
        let id = s["id"].as_str().unwrap();
        let shown = d.get(id).await;
        assert_eq!(shown["sender"], "hello@meera.example, Meera Textiles's mailbox", "{shown:#}");
        let msgs = d.ok("outreach.prepared", json!({})).await;
        let mine = msgs["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap();
        assert_eq!(mine["sender"], "hello@meera.example, Meera Textiles's mailbox");
        d.send_next(id, 1).await;
    }
    let left = d.inbox.left();
    assert_eq!(left.len(), 2);
    assert!(left.iter().all(|m| m.from == "con_meera"), "{left:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn another_clients_record_or_mailbox_is_refused_never_swapped() {
    let d = Desk::new().await;
    let c = clients(&d).await;
    let bad = |e: &chausar_kernel::Error| e.code == Code::InvalidInput;
    // The run is fed the other client's id, both ways of saying it.
    for (from, about) in [
        (whose(&c.meera), ("person", c.ravi.as_str())),
        (whose(&c.oak), ("person", c.asha.as_str())),
        (json!({ "connection_id": "con_meera" }), ("person", c.ravi.as_str())),
        (json!({ "connection_id": "con_oak" }), ("organisation", c.meera.as_str())),
    ] {
        let e = d.err("outreach.start", plan(from.clone(), Some(about))).await;
        assert!(bad(&e), "{from} about {about:?}: {e:?}");
        assert!(say(&e).contains("mailbox"), "{}", say(&e));
        let v = d
            .ok("outreach.preflight", json!({ "channel": "gmail", "to": "asha@example.com", "from": from, "about": { "type": about.0, "id": about.1 }, "text": "Hello Asha, your order is ready.", "purpose": "outreach" }))
            .await;
        assert_eq!(v["ok"], false, "{from} about {about:?}: {v:#}");
    }
    // A client's mailbox for a message that is about nobody, or about a record with no tie to them.
    let nobody = d.ok("objects.create", json!({ "type": "person", "fields": { "name": "Stranger" } })).await
        ["id"]
        .as_str()
        .unwrap()
        .to_string();
    for (from, about) in [
        (json!({ "connection_id": "con_meera" }), None),
        (json!({ "connection_id": "con_meera" }), Some(("person", nobody.as_str()))),
        (whose(&c.meera), None),
    ] {
        let e = d.err("outreach.start", plan(from, about)).await;
        assert!(bad(&e), "{e:?}");
    }
    // Without `from`, a client's mailbox is never taken: here it is the only one that could send.
    d.inbox.0.lock().unwrap().connections.retain(|x| x["id"] != "con_mail");
    d.inbox.belongs("con_oak", None);
    d.inbox.0.lock().unwrap().connections.retain(|x| x["id"] != "con_oak");
    let e = d.err("outreach.start", plan(Value::Null, None)).await;
    assert_eq!(e.code, Code::AuthRequired, "{e:?}");
    d.settle_down().await;
    assert!(d.inbox.left().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn without_from_a_free_mailbox_is_used_and_a_clients_is_left_alone() {
    let d = Desk::new().await;
    let _ = clients(&d).await;
    let s = d.ok("outreach.start", plan(Value::Null, None)).await;
    assert_eq!(s["from"]["connection_id"], "con_mail", "{s:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_mailboxes_or_none_or_a_broken_one_are_refused_with_what_to_do() {
    let d = Desk::new().await;
    let c = clients(&d).await;
    // A second mailbox of the same client on the same channel.
    d.inbox.connect(connection("con_meera2", "gmail", "accounts@meera.example"));
    d.inbox.belongs("con_meera2", Some(("organisation", &c.meera)));
    let e = d.err("outreach.start", plan(whose(&c.meera), Some(("person", &c.asha)))).await;
    assert!(bad_input(&e) && say(&e).contains("Meera Textiles has more than one mailbox"), "{}", say(&e));
    // The id of one of them settles it.
    let s = d
        .ok("outreach.start", plan(json!({ "connection_id": "con_meera2" }), Some(("person", &c.asha))))
        .await;
    assert_eq!(s["from"]["connection_id"], "con_meera2");
    // A client with none, and nothing falls back to another account.
    let none = org(&d, "Quiet Cottage").await;
    let who = at(&d, "Dev Patel", &none).await;
    let mut p = plan(whose(&none), Some(("person", &who)));
    p["recipient"]["address"] = json!("dev@example.com");
    let e = d.err("outreach.start", p).await;
    assert!(bad_input(&e) && say(&e).contains("Quiet Cottage has no mailbox connected yet"), "{}", say(&e));
    // Its only mailbox needs signing in again: that is said, and no other is used.
    d.inbox.belongs("con_meera2", None);
    d.inbox.0.lock().unwrap().connections.retain(|x| x["id"] != "con_meera2");
    for x in d.inbox.0.lock().unwrap().connections.iter_mut().filter(|x| x["id"] == "con_meera") {
        x["state"] = json!("needs_signin");
    }
    let mut p = plan(whose(&c.meera), Some(("person", &c.asha)));
    p["recipient"]["address"] = json!("asha2@example.com");
    let e = d.err("outreach.start", p).await;
    assert_eq!(e.code, Code::AuthRequired, "{}", say(&e));
    // Both ways of saying it, or neither.
    for from in [
        json!({ "connection_id": "con_mail", "whose": { "type": "organisation", "id": c.meera } }),
        json!({}),
    ] {
        let e = d.err("outreach.start", plan(from, Some(("person", &c.asha)))).await;
        assert!(bad_input(&e), "{e:?}");
    }
    // A client that is not a record.
    let e = d
        .err(
            "outreach.start",
            plan(
                json!({ "whose": { "type": "organisation", "id": "obj_nothing" } }),
                Some(("person", &c.asha)),
            ),
        )
        .await;
    assert!(bad_input(&e), "{e:?}");
}
fn bad_input(e: &chausar_kernel::Error) -> bool {
    e.code == Code::InvalidInput
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mailbox_that_changes_hands_after_the_yes_holds_the_message() {
    let d = Desk::new().await;
    let c = clients(&d).await;
    let s = d.ok("outreach.start", plan(whose(&c.meera), Some(("person", &c.asha)))).await;
    let id = s["id"].as_str().unwrap().to_string();
    d.approve(&id, 1).await;
    // Before it is due, the owner says the mailbox is Oak Joinery's.
    d.inbox.belongs("con_meera", Some(("organisation", &c.oak)));
    d.k.clock().advance(30 * chausar_kernel::MINUTE);
    d.settle_down().await;
    assert!(d.inbox.left().is_empty(), "nothing leaves from another client's mailbox");
    let v = d.get(&id).await;
    let blocks = v["steps"][0]["checks"]["blocks"].as_array().cloned().unwrap_or_default();
    let said = format!("{v:#}");
    assert!(blocks.iter().any(|b| b["code"] == "sender_client"), "{said}");
    assert!(said.contains("now belongs to another client"), "{said}");
    // Put back, and approved again, it goes from the mailbox it was approved for.
    d.inbox.belongs("con_meera", Some(("organisation", &c.meera)));
    d.send_next(&id, 1).await;
    assert_eq!(d.inbox.left().len(), 1);
    assert_eq!(d.inbox.left()[0].from, "con_meera");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mailbox_made_a_clients_after_the_yes_holds_a_message_about_somebody_else() {
    let d = Desk::new().await;
    let c = clients(&d).await;
    // Written from a free mailbox, about somebody at Oak Joinery.
    let s =
        d.ok("outreach.start", plan(json!({ "connection_id": "con_mail" }), Some(("person", &c.ravi)))).await;
    let id = s["id"].as_str().unwrap().to_string();
    d.approve(&id, 1).await;
    d.inbox.belongs("con_mail", Some(("organisation", &c.meera)));
    d.k.clock().advance(30 * chausar_kernel::MINUTE);
    d.settle_down().await;
    let v = d.get(&id).await;
    assert!(d.inbox.left().is_empty(), "{v:#}");
    assert!(format!("{v:#}").contains("now belongs to another client"), "{v:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_message_is_checked_the_same_way() {
    let d = Desk::new().await;
    let c = clients(&d).await;
    let ask = |from: Value, about: &str| json!({ "channel": "gmail", "to": "asha@example.com", "from": from, "about": { "type": "person", "id": about }, "text": "Hello Asha, your order is ready.", "purpose": "outreach" });
    let good = d.ok("outreach.preflight", ask(whose(&c.meera), &c.asha)).await;
    let codes: Vec<&str> =
        good["blocks"].as_array().unwrap().iter().map(|b| b["code"].as_str().unwrap()).collect();
    assert!(
        !codes.contains(&"sender_client")
            && !codes.contains(&"sender_gone")
            && !codes.contains(&"sender_missing"),
        "{good:#}"
    );
    let bad = d.ok("outreach.preflight", ask(json!({ "connection_id": "con_oak" }), &c.asha)).await;
    assert_eq!(bad["ok"], false);
    assert!(bad["blocks"].as_array().unwrap().iter().any(|b| b["code"] == "sender_client"), "{bad:#}");
}

/// A step of a real workflow cannot have its connection filled in while it runs, but it can name whose
/// mailbox it is: the owner said which one belongs to which client, and code resolves it.
#[tokio::test(flavor = "multi_thread")]
async fn a_workflow_names_whose_mailbox_and_the_run_is_fed_another_clients_id() {
    let d = Desk::with_more(vec![Box::new(chausar_workflows::Workflows)]).await;
    let c = clients(&d).await;
    d.ok("permissions.save", json!({ "policy": { "title": "The workflow may write", "rule": "allow", "scope": { "tools": ["outreach.start"] } } })).await;
    let def = json!({
        "nodes": [
            { "id": "start", "kind": "trigger", "config": { "on": "manual" } },
            { "id": "write", "kind": "tool", "config": { "tool": "outreach.start", "input": {
                "recipient": { "name": "Asha Rao", "address": "asha@example.com", "channel": "gmail" },
                "purpose": "outreach",
                "from": { "whose": { "type": "organisation", "id": "{{ trigger.client }}" } },
                "about": { "type": "person", "id": "{{ trigger.person }}" },
                "steps": [{ "subject": "Your order", "text": "Hello Asha, your order is ready." }]
            } } }
        ],
        "edges": [{ "from": "start", "to": "write" }]
    });
    let w = d.ok("workflows.save", json!({ "title": "Tell the client's customer", "definition": def })).await;
    d.ok("workflows.publish", json!({ "id": w["id"] })).await;
    let run = |client: String, person: String| {
        let d = &d;
        let id = w["id"].clone();
        async move {
            let r = d
                .ok("workflows.run", json!({ "id": id, "input": { "client": client, "person": person } }))
                .await;
            for _ in 0..400 {
                let v = d.ok("workflows.run_get", json!({ "id": r["id"] })).await;
                if ["done", "failed"].contains(&v["state"].as_str().unwrap()) {
                    return v;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            panic!("the run never ended");
        }
    };
    // The right client: a message is prepared from their mailbox, and goes only after a person says yes.
    let v = run(c.meera.clone(), c.asha.clone()).await;
    assert_eq!(v["state"], "done", "{v:#}");
    let msgs = d.ok("outreach.prepared", json!({})).await;
    let m = &msgs["messages"].as_array().unwrap()[0];
    assert_eq!(m["from"]["connection_id"], "con_meera", "{msgs:#}");
    assert_eq!(m["sender"], "hello@meera.example, Meera Textiles's mailbox");
    d.settle_down().await;
    assert!(d.inbox.left().is_empty());
    // Fed another client's id for the same person: refused, and nothing is prepared from anywhere.
    let before = msgs["messages"].as_array().unwrap().len();
    let v = run(c.oak.clone(), c.asha.clone()).await;
    assert_eq!(v["state"], "failed", "{v:#}");
    assert!(format!("{v:#}").contains("mailbox"), "{v:#}");
    let after = d.ok("outreach.prepared", json!({})).await["messages"].as_array().unwrap().len();
    assert_eq!(before, after);
    // A client nobody connected a mailbox for.
    let v = run(org(&d, "Quiet Cottage").await, c.asha.clone()).await;
    assert_eq!(v["state"], "failed", "{v:#}");
}
