//! Fifth safety review, finding 35: a record moved from one client to another by any way of
//! writing waits for a person before anything about it leaves through a client's account.
//!
//! The rule is at the moment of sending, not in the ways of writing: the engine remembers whose a
//! record first was (`objects.whose`, written by the engine, changed by no operation), and the check
//! compares what the record holds now with that. Another client, a second one, or none where there
//! was one: nothing goes out until a person confirms exactly that move. The reviewer's three ways
//! (merge, a second relation, a new relation field), a fourth (a new required relation field whose
//! default fills every record), each by an agent, a workflow and a teammate; a confirmation used for
//! another move; a chain through another record; a copy; and undoing a merge.

mod common;

use chausar_kernel::{Actor, Autonomy, Code, Ctx, Error, Kernel, Module, Role, Setup, testkit};
use common::*;
use serde_json::{Value, json};

const LEVELS: [Autonomy; 4] =
    [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous];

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

/// Acme and Beta, a matter of Acme's, and a mailbox that is Beta's.
struct World {
    k: Kernel,
    owner: Ctx,
    a: String,
    b: String,
    m: String,
    mailbox: String,
}

async fn world(level: Autonomy) -> World {
    let k = testkit::kernel(vec![
        Box::new(chausar_connect::Connect::default()),
        Box::new(Outreach::default()),
        Box::new(chausar_business::Business),
        Box::new(Level(level)),
    ])
    .await;
    let owner = testkit::owner(&k);
    let ty = |name: &str, fields: Value| json!({ "name": name, "title": name, "plural": name, "title_field": "name", "fields": fields });
    owner
        .call("objects.type_save", ty("client", json!([{ "key": "name", "title": "Name", "kind": "text" }])))
        .await
        .unwrap();
    owner
        .call(
            "objects.type_save",
            ty("matter", json!([
                { "key": "name", "title": "Name", "kind": "text" },
                { "key": "client", "title": "Client", "kind": "relation", "relation": { "type": "client" } },
                { "key": "referred_by", "title": "Referred by", "kind": "relation", "relation": { "type": "client" } }
            ])),
        )
        .await
        .unwrap();
    let a = make(&owner, "client", json!({ "name": "Acme" })).await;
    let b = make(&owner, "client", json!({ "name": "Beta" })).await;
    let m = make(&owner, "matter", json!({ "name": "Acme lease", "client": a })).await;
    let mailbox = ready_connection(&k, "gmail", "desk@beta.example");
    owner
        .call("connections.belongs", json!({ "id": mailbox, "to": { "type": "client", "id": b } }))
        .await
        .unwrap();
    World { k, owner, a, b, m, mailbox }
}

async fn make(c: &Ctx, ty: &str, f: Value) -> String {
    c.call("objects.create", json!({ "type": ty, "fields": f })).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

impl World {
    fn agent(&self) -> Ctx {
        testkit::agent(&self.k, "agent_n")
    }
    fn workflow(&self) -> Ctx {
        let ws = testkit::first_workspace(&self.k);
        self.k.ctx(
            Actor::Workflow {
                workflow_id: "wf_tidy".into(),
                run_id: "run_1".into(),
                step: None,
                reach: None,
            },
            Some(&ws),
        )
    }
    fn teammate(&self) -> Ctx {
        let ws = testkit::first_workspace(&self.k);
        self.k.ctx(Actor::Person { device_id: "dev_member".into(), role: Role::Member }, Some(&ws))
    }
    async fn rb(&self, rec: &str, client: &str) -> Value {
        self.owner
            .call("connections.record_belongs", json!({ "record_id": rec, "client_id": client }))
            .await
            .unwrap()
    }
    async fn version(&self, id: &str) -> Value {
        self.owner.call("objects.get", json!({ "id": id })).await.unwrap()["version"].clone()
    }
    /// An agent's message about `about` from Beta's mailbox.
    async fn draft(&self, about: &str, key: &str) -> Result<Value, Error> {
        self.agent()
            .call(
                "inbox.draft",
                json!({ "to": "buyer@shop.example", "channel": "gmail", "subject": "Your matter", "text": "Update.",
                        "from": { "connection_id": self.mailbox }, "about": about, "key": key }),
            )
            .await
    }
    /// Nothing about the matter goes out from Beta's mailbox, and the owner is shown the move.
    async fn held(&self, what: &str) {
        let got = self.rb(&self.m, &self.b).await;
        assert_eq!(got["belongs"], false, "{what}: {got}");
        assert_eq!(got["via"], "moved", "{what}: {got}");
        assert!(got["moved"]["from"].to_string().contains("Acme"), "{what}: {got}");
        assert!(got["moved"]["to"].to_string().contains("Beta"), "{what}: {got}");
        let e = self.draft(&self.m, what).await.unwrap_err();
        assert_eq!(e.code, Code::Denied, "{what}: {e:?}");
        let waiting = self.owner.call("connections.moved_waiting", json!({})).await.unwrap();
        assert!(waiting.to_string().contains(&self.m), "{what}: the owner sees it waiting: {waiting}");
    }
    /// It goes through every check of ours: done, or waiting for the yes the level asks for.
    async fn goes(&self, what: &str) {
        let r = self.draft(&self.m, what).await;
        assert!(r.is_ok() || r.as_ref().is_err_and(|e| e.code == Code::ApprovalRequired), "{what}: {r:?}");
    }
    /// Run a call; when it waits for the owner, the owner says yes and it runs.
    async fn with_yes(&self, who: &Ctx, op: &str, input: Value) -> Value {
        match who.call(op, input.clone()).await {
            Ok(v) => v,
            Err(e) if e.code == Code::ApprovalRequired => {
                let id = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap().to_string();
                self.owner
                    .call(
                        "approvals.answer",
                        json!({ "id": id, "seen": testkit::seen(&id), "approve": true }),
                    )
                    .await
                    .unwrap();
                let k = self.k.clone();
                testkit::eventually("the agreed call to run", || {
                    k.db()
                        .read(|c| {
                            Ok(c.query_row("SELECT state FROM approvals WHERE id=?", [&id], |r| {
                                r.get::<_, String>(0)
                            })?)
                        })
                        .is_ok_and(|s| s == "done" || s == "failed")
                })
                .await;
                json!({ "approved": id })
            }
            Err(e) => panic!("{op}: {e:?}"),
        }
    }
}

fn actors(w: &World) -> Vec<(&'static str, Ctx)> {
    vec![("an agent", w.agent()), ("a workflow", w.workflow()), ("a teammate", w.teammate())]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_relation_waits_for_a_person() {
    for level in LEVELS {
        let w = world(level).await;
        for (who, c) in actors(&w) {
            let r = c
                .call(
                    "objects.update",
                    json!({ "id": w.m, "fields": { "referred_by": w.b }, "version": w.version(&w.m).await }),
                )
                .await;
            assert!(r.is_ok() || r.as_ref().is_err_and(|e| e.code == Code::ApprovalRequired), "{who}: {r:?}");
            if r.is_err() {
                continue; // The level asked first: nothing changed, nothing to judge.
            }
            w.held(&format!("{level:?} {who}: second relation")).await;
            // It is not Acme's either while it holds two.
            assert_eq!(w.rb(&w.m, &w.a).await["belongs"], false);
            // Taken out again by the owner: Acme's as before.
            w.owner
                .call(
                    "objects.update",
                    json!({ "id": w.m, "fields": { "referred_by": null }, "version": w.version(&w.m).await }),
                )
                .await
                .unwrap();
            assert_eq!(w.rb(&w.m, &w.a).await["belongs"], true);
        }
        w.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_relation_field_waits_for_a_person() {
    let w = world(Autonomy::Autonomous).await;
    let field = |key: &str| {
        json!({ "name": "matter", "title": "matter", "plural": "matter", "title_field": "name", "fields": [
            { "key": "name", "title": "Name", "kind": "text" },
            { "key": "client", "title": "Client", "kind": "relation", "relation": { "type": "client" } },
            { "key": "referred_by", "title": "Referred by", "kind": "relation", "relation": { "type": "client" } },
            { "key": key, "title": key, "kind": "relation", "relation": { "type": "client" } }
        ]})
    };
    for (who, c) in actors(&w) {
        let key = format!("seen_with_{}", who.split(' ').next_back().unwrap());
        w.with_yes(&c, "objects.type_save", field(&key)).await;
        let v = w.version(&w.m).await;
        w.with_yes(&c, "objects.update", json!({ "id": w.m, "fields": { key.clone(): w.b }, "version": v }))
            .await;
        w.held(&format!("{who}: new field")).await;
        w.owner
            .call(
                "objects.update",
                json!({ "id": w.m, "fields": { key: null }, "version": w.version(&w.m).await }),
            )
            .await
            .unwrap();
        assert_eq!(w.rb(&w.m, &w.a).await["belongs"], true, "{who}");
    }
    w.k.shutdown().await;
}

/// A fourth way: a new required relation field with a default fills every existing record at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_default_that_fills_every_record_waits_for_a_person() {
    let w = world(Autonomy::Autonomous).await;
    let t = json!({ "name": "matter", "title": "matter", "plural": "matter", "title_field": "name", "fields": [
        { "key": "name", "title": "Name", "kind": "text" },
        { "key": "client", "title": "Client", "kind": "relation", "relation": { "type": "client" } },
        { "key": "referred_by", "title": "Referred by", "kind": "relation", "relation": { "type": "client" } },
        { "key": "billed_to", "title": "Billed to", "kind": "relation", "relation": { "type": "client" }, "required": true, "default": w.b }
    ]});
    w.with_yes(&w.workflow(), "objects.type_save", t).await;
    let m = w.owner.call("objects.get", json!({ "id": w.m })).await.unwrap();
    if m["fields"]["billed_to"] == w.b.as_str() {
        w.held("default for every record").await;
    } else {
        // Refused or not filled: nothing moved, which is as good.
        assert_eq!(w.rb(&w.m, &w.a).await["belongs"], true, "{m}");
    }
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_merge_waits_for_the_owners_yes_says_what_moves_and_can_be_undone() {
    for level in LEVELS {
        let w = world(level).await;
        for (who, c) in [("an agent", w.agent()), ("a workflow", w.workflow())] {
            // Asked, never done by itself; the question names both and what moves.
            let e = c.call("objects.merge", json!({ "into": w.b, "from": [w.a] })).await.unwrap_err();
            assert_eq!(e.code, Code::ApprovalRequired, "{level:?} {who}: {e:?}");
            let id = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap().to_string();
            let asked = w.owner.call("approvals.get", json!({ "id": id })).await.unwrap().to_string();
            for words in ["Acme", "Beta", "1 record(s) move from Acme to Beta", "Acme lease", "undone"] {
                assert!(asked.contains(words), "{who}: the question says {words:?}: {asked}");
            }
            assert_eq!(w.rb(&w.m, &w.a).await["belongs"], true, "nothing moved before the yes");
            w.owner
                .call("approvals.answer", json!({ "id": id, "seen": testkit::seen(&id), "approve": false }))
                .await
                .unwrap();
        }
        w.k.shutdown().await;
    }
    // With the owner's yes: the matter is Beta's, its history says from where, and Undo gives it back.
    let w = world(Autonomy::Autonomous).await;
    let agent = w.agent();
    w.with_yes(&agent, "objects.merge", json!({ "into": w.b, "from": [w.a] })).await;
    assert_eq!(w.rb(&w.m, &w.b).await["belongs"], true, "a merge the owner agreed to moves the matter");
    w.goes("after the owner's merge").await;
    let h = w.owner.call("objects.history", json!({ "id": w.m })).await.unwrap().to_string();
    assert!(
        h.contains(&format!("merge:{}:{}", w.a, w.b)) && h.contains(&w.a),
        "history says what moved from where: {h}"
    );
    // Bringing Acme back as an archived record would leave its matter with Beta: refused.
    let e = w.owner.call("objects.restore", json!({ "id": w.a })).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
    // Undo: asked as well, and everything goes back.
    w.with_yes(&agent, "objects.unmerge", json!({ "id": w.a })).await;
    let a = w.owner.call("objects.get", json!({ "id": w.a })).await.unwrap();
    assert!(a["merged_into"].is_null() && a["archived"] != true, "{a}");
    let m = w.owner.call("objects.get", json!({ "id": w.m })).await.unwrap();
    assert_eq!(m["fields"]["client"], w.a.as_str(), "{m}");
    assert_eq!(w.rb(&w.m, &w.a).await["belongs"], true);
    assert_eq!(w.rb(&w.m, &w.b).await["belongs"], false);
    assert!(w.draft(&w.m, "after undo").await.is_err(), "Acme's again, so not from Beta's mailbox");
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_teammates_merge_is_a_persons_and_its_undo_gives_everything_back() {
    let w = world(Autonomy::Autonomous).await;
    let t = w.teammate();
    let other = make(&w.owner, "matter", json!({ "name": "Acme audit", "client": w.a })).await;
    t.call("objects.merge", json!({ "into": w.b, "from": [w.a] })).await.unwrap();
    assert_eq!(w.rb(&w.m, &w.b).await["belongs"], true);
    // Somebody changes one matter after the merge: undo leaves that one, and says so.
    w.owner
        .call(
            "objects.update",
            json!({ "id": other, "fields": { "client": null }, "version": w.version(&other).await }),
        )
        .await
        .unwrap();
    let u = t.call("objects.unmerge", json!({ "id": w.a })).await.unwrap();
    assert_eq!(u["back"], json!([w.m]), "{u}");
    assert_eq!(u["left"], json!(["Acme audit"]), "{u}");
    assert_eq!(w.rb(&w.m, &w.a).await["belongs"], true);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_confirmation_covers_that_move_and_no_other() {
    let w = world(Autonomy::Autonomous).await;
    let agent = w.agent();
    agent
        .call(
            "objects.update",
            json!({ "id": w.m, "fields": { "referred_by": w.b }, "version": w.version(&w.m).await }),
        )
        .await
        .unwrap();
    w.held("second relation").await;
    // Agents and workflows cannot confirm; a person can, seeing both names.
    for c in [w.agent(), w.workflow()] {
        assert!(
            c.call("connections.confirm_record", json!({ "record_id": w.m, "client_id": w.b }))
                .await
                .is_err()
        );
    }
    w.teammate()
        .call("connections.confirm_record", json!({ "record_id": w.m, "client_id": w.b }))
        .await
        .unwrap();
    assert_eq!(w.rb(&w.m, &w.b).await["belongs"], true);
    w.goes("confirmed").await;
    // Moved on to a third client: asks again.
    let c3 = make(&w.owner, "client", json!({ "name": "Cedar" })).await;
    agent
        .call(
            "objects.update",
            json!({ "id": w.m, "fields": { "referred_by": c3 }, "version": w.version(&w.m).await }),
        )
        .await
        .unwrap();
    assert_eq!(w.rb(&w.m, &w.b).await["belongs"], false);
    assert_eq!(w.rb(&w.m, &c3).await["via"], "moved");
    // The confirmation was for Acme to Acme and Beta; a merge since then moves the memory, so the old
    // yes covers nothing now.
    agent
        .call(
            "objects.update",
            json!({ "id": w.m, "fields": { "referred_by": w.b }, "version": w.version(&w.m).await }),
        )
        .await
        .unwrap();
    assert_eq!(w.rb(&w.m, &w.b).await["belongs"], true, "back to exactly what the person confirmed");
    let a2 = make(&w.owner, "client", json!({ "name": "Acme Ltd" })).await;
    w.owner.call("objects.merge", json!({ "into": a2, "from": [w.a] })).await.unwrap();
    let got = w.rb(&w.m, &w.b).await;
    assert_eq!(got["via"], "moved", "a yes for another move does not carry over: {got}");
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chain_or_a_copy_is_not_a_way_through() {
    let w = world(Autonomy::Autonomous).await;
    let ty = json!({ "name": "memo", "title": "memo", "plural": "memo", "title_field": "text", "fields": [
        { "key": "text", "title": "Text", "kind": "text" },
        { "key": "matter", "title": "Matter", "kind": "relation", "relation": { "type": "matter" } }
    ]});
    w.owner.call("objects.type_save", ty).await.unwrap();
    let agent = w.agent();
    // A note hangs on Acme's matter: through the matter it is Acme's (finding 59), never Beta's.
    let n = make(&agent, "memo", json!({ "text": "Acme's rent is late", "matter": w.m })).await;
    assert_eq!(w.rb(&n, &w.a).await["belongs"], true);
    assert_eq!(w.rb(&n, &w.b).await["belongs"], false);
    assert!(w.draft(&n, "chain").await.is_err());
    // A copy of the matter made for Beta from the start is Beta's: the rule cannot see what the words
    // came from. What stops it is the yes before a message leaves (design: what-a-yes-covers.md).
    let copy = make(&agent, "matter", json!({ "name": "Acme lease (copy)", "client": w.b })).await;
    assert_eq!(w.rb(&copy, &w.b).await["belongs"], true);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_memory_is_written_by_the_engine_and_no_operation_changes_it() {
    let w = world(Autonomy::Autonomous).await;
    let whose = w.owner.call("objects.whose", json!({ "id": w.m })).await.unwrap();
    assert_eq!(whose[0]["remembered"], json!([w.a]), "{whose}");
    assert_eq!(whose[0]["how"], "first");
    // No operation takes it as input; writing what is remembered is not something anyone can ask for.
    for op in w.k.ops().iter() {
        let input = op.spec.input_schema.to_string();
        assert!(!input.contains("\"remembered\""), "{} takes the memory as input", op.spec.name);
    }
    // The agent's own move leaves it as it was.
    w.agent()
        .call(
            "objects.update",
            json!({ "id": w.m, "fields": { "client": w.b }, "version": w.version(&w.m).await }),
        )
        .await
        .unwrap();
    let whose = w.owner.call("objects.whose", json!({ "id": w.m })).await.unwrap();
    assert_eq!(whose[0]["remembered"], json!([w.a]), "{whose}");
    assert_eq!(whose[0]["now"], json!([w.b]), "{whose}");
    w.held("plain move").await;
    w.k.shutdown().await;
}
