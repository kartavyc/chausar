//! An account that belongs to a record, usually a client: only a person says whose it is, it is
//! never chosen by guessing, a new message from it must be about that client, and when the record
//! goes it sends nothing until a person says whose it is. Each rule is tried from the other side.

mod common;

use chausar_kernel::{Actor, Autonomy, Code, Ctx, Error, Kernel, Module, NewEvent, Op, Setup, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const LEVELS: [Autonomy; 4] =
    [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous];

/// The business module's `objects.get`, with invented records: two clients and an order of each.
#[derive(Default, Clone)]
struct Records {
    gone: Arc<Mutex<Vec<String>>>,
}
#[async_trait::async_trait]
impl Module for Records {
    fn name(&self) -> &'static str {
        "records_stub"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::read("objects.type_get", "Stub type"), |_: Ctx, i: Value| async move {
            let relation = |key: &str, removed: bool| json!({ "key": key, "kind": "relation", "removed": removed });
            Ok::<Value, Error>(match i["name"].as_str() {
                Some("order") => json!({ "name": "order", "fields": [relation("customer", false), relation("old_client", true), { "key": "note", "kind": "text", "removed": false }] }),
                Some("customer") => json!({ "name": "customer", "fields": [] }),
                _ => return Err(Error::not_found("type", "x")),
            })
        });
        // What the engine remembers each order holding, which is what it holds: nobody moved one.
        s.ops.add(Op::read("objects.whose", "Stub whose"), |_: Ctx, i: Value| async move {
            let owner = match i["id"].as_str().unwrap_or_default() {
                "ord_meera" => "cli_meera",
                "ord_ananya" => "cli_ananya",
                _ => return Ok::<Value, Error>(json!([])),
            };
            Ok(json!([{ "type": "customer", "remembered": [owner], "now": [owner], "fields": ["customer"], "how": "first", "at": 0 }]))
        });
        let gone = self.gone.clone();
        s.ops.add(Op::read("objects.get", "Stub get"), move |_: Ctx, i: Value| {
            let gone = gone.clone();
            async move {
                let id = i["id"].as_str().unwrap_or_default().to_string();
                let (ty, title, owner) = match id.as_str() {
                    "cli_meera" => ("customer", "Meera Textiles", None),
                    "cli_ananya" => ("customer", "Ananya Looms", None),
                    "ord_meera" => ("order", "Order 14", Some("cli_meera")),
                    "ord_ananya" => ("order", "Order 9", Some("cli_ananya")),
                    // A bare link to Ananya, a hidden field and a text field naming her: none is a relation field.
                    "ord_stray" => ("order", "Order 77", None),
                    _ => return Err(Error::not_found("record", &id)),
                };
                // Its type declares a relation field `customer`; the order holds its client there.
                let fields = match (owner, id.as_str()) {
                    (Some(o), _) => json!({ "customer": o }),
                    (None, "ord_stray") => json!({ "old_client": "cli_ananya", "note": "cli_ananya", "customer": null }),
                    _ => json!({}),
                };
                Ok::<Value, Error>(json!({ "id": id, "type": ty, "title": title, "archived": gone.lock().unwrap().contains(&id), "fields": fields }))
            }
        });
    }
}

async fn setup(level: Autonomy) -> (Kernel, Records) {
    struct Level(Autonomy);
    #[async_trait::async_trait]
    impl Module for Level {
        fn name(&self) -> &'static str {
            "test_level"
        }
        fn register(&self, s: &mut Setup) {
            let l = self.0;
            s.autonomy(move |_, _, _| Ok(l));
        }
    }
    let r = Records::default();
    let k = testkit::kernel(vec![
        Box::new(chausar_connect::Connect::default()),
        Box::new(Outreach::default()),
        Box::new(r.clone()),
        Box::new(Level(level)),
    ])
    .await;
    (k, r)
}

/// Got past every check of ours: done, or waiting for a yes at the levels that ask.
fn passed(r: Result<Value, Error>, what: &str) {
    match r {
        Ok(_) => {}
        Err(e) if e.code == Code::ApprovalRequired => {}
        Err(e) => panic!("{what}: {e:?}"),
    }
}

fn belongs(client: &str, ty: &str) -> Value {
    json!({ "type": ty, "id": client })
}

fn workflow(k: &Kernel) -> Ctx {
    k.ctx(
        Actor::Workflow { workflow_id: "wf_test".into(), run_id: "run_test".into(), step: None, reach: None },
        Some(&testkit::first_workspace(k)),
    )
}

fn thread_from(k: &Kernel, conn: &str, from: &str) -> String {
    use chausar_connect::connection;
    use chausar_connect::connector::Inbound;
    let ws = testkit::first_workspace(k);
    let it: Inbound = serde_json::from_value(
        json!({ "external_id": format!("m-{from}"), "thread": "", "from": from, "text": "Hello", "sent_at": k.now() }),
    )
    .unwrap();
    k.db()
        .write(|tx| {
            let c = connection::get(tx, &ws, conn)?;
            chausar_connect::inbox::ingest::file(tx, &c, &[it])?;
            Ok(())
        })
        .unwrap();
    k.db()
        .read(|c| {
            Ok(c.query_row("SELECT id FROM inbox_threads ORDER BY created_at DESC LIMIT 1", [], |r| {
                r.get::<_, String>(0)
            })?)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_person_says_whose_an_account_is_and_the_record_must_be_real() {
    for level in LEVELS {
        let (k, _) = setup(level).await;
        let owner = testkit::owner(&k);
        let conn = ready_connection(&k, "gmail", "accounts@meera.example");
        let agent = testkit::agent(&k, "agent_n");
        let wf = workflow(&k);
        for who in [&agent, &wf] {
            let e = who
                .call("connections.belongs", json!({ "id": conn, "to": belongs("cli_meera", "customer") }))
                .await
                .unwrap_err();
            assert_eq!(e.code, Code::Denied, "{level:?}: {e:?}");
            let e = who
                .call(
                    "connections.start",
                    json!({ "connector": "gmail", "belongs_to": belongs("cli_meera", "customer") }),
                )
                .await
                .unwrap_err();
            assert_eq!(e.code, Code::Denied, "{level:?}: {e:?}");
        }
        let list = owner.call("connections.get", json!({ "id": conn })).await.unwrap();
        assert!(list["belongs_to"].is_null(), "{level:?}: nothing was set by them");

        let e = owner
            .call("connections.belongs", json!({ "id": conn, "to": belongs("cli_nobody", "customer") }))
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::NotFound, "{e:?}");
        let e = owner
            .call("connections.belongs", json!({ "id": conn, "to": belongs("cli_meera", "order") }))
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::InvalidInput, "{e:?}");
        let c = owner
            .call("connections.belongs", json!({ "id": conn, "to": belongs("cli_meera", "customer") }))
            .await
            .unwrap();
        assert_eq!(
            c["belongs_to"],
            json!({ "type": "customer", "id": "cli_meera", "title": "Meera Textiles" })
        );
        // Anyone can see whose it is.
        let seen = agent.call("connections.get", json!({ "id": conn })).await.unwrap();
        assert_eq!(seen["belongs_to"]["title"], "Meera Textiles");
        let card = owner.call("connectors.list", json!({})).await.unwrap().to_string();
        assert!(card.contains("Meera Textiles"), "the Connections page can show it");
        // Nobody's again.
        let c = owner.call("connections.belongs", json!({ "id": conn, "to": null })).await.unwrap();
        assert!(c["belongs_to"].is_null());
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_about_one_client_cannot_leave_from_the_others_mailbox() {
    for level in LEVELS {
        let (k, _) = setup(level).await;
        let owner = testkit::owner(&k);
        let a = ready_connection(&k, "gmail", "accounts@meera.example");
        let b = ready_connection(&k, "gmail", "desk@ananya.example");
        owner
            .call("connections.belongs", json!({ "id": a, "to": belongs("cli_meera", "customer") }))
            .await
            .unwrap();
        owner
            .call("connections.belongs", json!({ "id": b, "to": belongs("cli_ananya", "customer") }))
            .await
            .unwrap();
        let agent = testkit::agent(&k, "agent_n");
        let wf = workflow(&k);
        let msg = |from: &str, about: Option<Value>, key: &str| {
            let mut v = json!({ "to": "buyer@shop.example", "channel": "gmail", "subject": "Your order", "text": "It ships Friday.", "from": { "connection_id": from }, "key": key });
            if let Some(a) = about {
                v["about"] = a;
            }
            v
        };
        for who in [&agent, &wf] {
            // About Meera's order from Ananya's mailbox: refused, and nothing is even drafted.
            for op in ["inbox.draft", "inbox.send"] {
                let e =
                    who.call(op, msg(&b, Some(json!("ord_meera")), &format!("k-{op}-1"))).await.unwrap_err();
                assert_eq!(e.code, Code::Denied, "{level:?} {op}: {e:?}");
                assert!(e.message.contains("Ananya Looms"), "{}", e.message);
                // Without saying what it is about at all.
                let e = who.call(op, msg(&b, None, &format!("k-{op}-2"))).await.unwrap_err();
                assert_eq!(e.code, Code::InvalidInput, "{level:?} {op}: {e:?}");
            }
        }
        let drafts: i64 = k
            .db()
            .read(|c| Ok(c.query_row("SELECT count(*) FROM inbox_messages", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(drafts, 0, "{level:?}: nothing was written");
        // The right mailbox, about the client's own order or the client: drafted.
        for (n, about) in
            [json!("ord_ananya"), json!({ "type": "customer", "id": "cli_ananya" })].into_iter().enumerate()
        {
            passed(
                agent.call("inbox.draft", msg(&b, Some(about), &format!("ok-{n}"))).await,
                "right mailbox",
            );
        }
        // The request to approve names whose mailbox it leaves from.
        if level == Autonomy::Suggest {
            let e = agent.call("inbox.send", msg(&b, Some(json!("ord_ananya")), "named")).await.unwrap_err();
            assert_eq!(e.code, Code::ApprovalRequired);
            let ask: String = k
                .db()
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT group_concat(summary,'|') FROM approvals WHERE tool='inbox.send'",
                        [],
                        |r| r.get::<_, Option<String>>(0),
                    )?)
                })
                .unwrap()
                .unwrap_or_default();
            assert!(ask.contains("Ananya Looms' mailbox"), "{ask}");
        }
        // A reply inside a conversation of that account stays as it is.
        let t = thread_from(&k, &a, "buyer@shop.example");
        passed(
            agent
                .call("inbox.draft", json!({ "thread_id": t, "text": "Thanks, noted.", "key": "reply" }))
                .await,
            "reply",
        );
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_only_mailbox_being_a_clients_is_never_chosen_for_you() {
    for level in LEVELS {
        let (k, _) = setup(level).await;
        let owner = testkit::owner(&k);
        let a = ready_connection(&k, "gmail", "accounts@meera.example");
        owner
            .call("connections.belongs", json!({ "id": a, "to": belongs("cli_meera", "customer") }))
            .await
            .unwrap();
        let agent = testkit::agent(&k, "agent_n");
        let wf = workflow(&k);
        for who in [&agent, &wf, &owner] {
            for op in ["inbox.draft", "inbox.send"] {
                let e = who
                    .call(op, json!({ "to": "buyer@shop.example", "channel": "gmail", "text": "Hello", "about": "ord_meera", "key": format!("x-{op}") }))
                    .await
                    .unwrap_err();
                assert_eq!(e.code, Code::InvalidInput, "{level:?} {op}: {e:?}");
                assert!(e.message.contains("belong to clients"), "{}", e.message);
            }
        }
        // Saying where from and what about is fine.
        passed(
            agent
                .call("inbox.draft", json!({ "to": "buyer@shop.example", "channel": "gmail", "text": "Hello", "from": { "connection_id": a }, "about": "ord_meera", "key": "fine" }))
                .await,
            "saying from and about",
        );
        // And the guess used by other tools skips it too.
        assert!(chausar_connect::who::only_account(&agent, "gmail").is_none());
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn when_the_record_goes_the_account_sends_nothing_until_a_person_says_whose_it_is() {
    let (k, records) = setup(Autonomy::Autonomous).await;
    let owner = testkit::owner(&k);
    let ws = testkit::first_workspace(&k);
    let a = ready_connection(&k, "gmail", "accounts@meera.example");
    let b = ready_connection(&k, "gmail", "desk@ananya.example");
    owner
        .call("connections.belongs", json!({ "id": a, "to": belongs("cli_meera", "customer") }))
        .await
        .unwrap();
    owner
        .call("connections.belongs", json!({ "id": b, "to": belongs("cli_ananya", "customer") }))
        .await
        .unwrap();
    let t = thread_from(&k, &a, "buyer@shop.example");
    let agent = testkit::agent(&k, "agent_n");
    // The record is archived: its account is nobody's and even a reply cannot leave from it.
    records.gone.lock().unwrap().push("cli_meera".into());
    k.db()
        .write(|tx| {
            tx.emit(NewEvent::new(&ws, "objects", "archived", "cli_meera", json!({ "type": "customer" })))
        })
        .unwrap();
    testkit::eventually("the account to be left with nobody", || {
        k.db()
            .read(|c| {
                Ok(c.query_row("SELECT orphaned FROM connections WHERE id=?", [&a], |r| r.get::<_, i64>(0))?)
            })
            .unwrap()
            == 1
    })
    .await;
    let got = owner.call("connections.get", json!({ "id": a })).await.unwrap();
    assert!(got["belongs_to"].is_null());
    assert_eq!(got["orphaned"], true);
    for who in [&agent, &owner] {
        let e = who
            .call(
                "inbox.send",
                json!({ "thread_id": t, "text": "Thanks.", "key": format!("r-{}", who.actor) }),
            )
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::Denied, "{e:?}");
        assert!(e.message.contains("until a person says whose it is"), "{}", e.message);
    }
    // A person says whose it is, now to the other client: it works again, about that client.
    let c = owner
        .call("connections.belongs", json!({ "id": a, "to": belongs("cli_ananya", "customer") }))
        .await
        .unwrap();
    assert_eq!(c["orphaned"], false);
    passed(
        agent.call("inbox.draft", json!({ "thread_id": t, "text": "Thanks.", "key": "again" })).await,
        "after a person said whose",
    );

    // Forgetting the client does the same to the other one.
    let out = k
        .forget(
            "owner",
            &chausar_kernel::Forget {
                workspace_id: ws.clone(),
                record_id: "cli_ananya".into(),
                addresses: vec!["ananya@looms.example".into()],
                ..Default::default()
            },
        )
        .unwrap();
    assert!(!out.not_covered.iter().any(|m| m == "connect"));
    for id in [&a, &b] {
        let got = owner.call("connections.get", json!({ "id": id })).await.unwrap();
        assert_eq!(got["orphaned"], true, "{got}");
        assert!(got["belongs_to"].is_null());
    }
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn other_services_can_ask_whether_a_record_belongs_to_a_client() {
    let (k, _) = setup(Autonomy::Suggest).await;
    let agent = testkit::agent(&k, "agent_n");
    let q = |r: &str, c: &str| json!({ "record_id": r, "client_id": c });
    let a = agent.call("connections.record_belongs", q("ord_meera", "cli_meera")).await.unwrap();
    assert_eq!((a["belongs"].clone(), a["via"].clone()), (json!(true), json!("relation")));
    let a = agent.call("connections.record_belongs", q("cli_meera", "cli_meera")).await.unwrap();
    assert_eq!(a["via"], "self");
    let a = agent.call("connections.record_belongs", q("ord_ananya", "cli_meera")).await.unwrap();
    assert_eq!(a["belongs"], false);
    // A link an agent made with any name, a hidden field, a text field: not theirs (fourth review).
    let a = agent.call("connections.record_belongs", q("ord_stray", "cli_ananya")).await.unwrap();
    assert_eq!((a["belongs"].clone(), a["via"].clone()), (json!(false), Value::Null));
    let a = agent.call("connections.record_belongs", q("ord_missing", "cli_meera")).await.unwrap();
    assert_eq!(a["belongs"], false);
    k.shutdown().await;
}
