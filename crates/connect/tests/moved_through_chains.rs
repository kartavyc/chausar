//! Second safety attack, finding 59: whose a record is, through what it hangs on.
//!
//! A job of Acme's project with its own client field empty is Acme's. Giving it Beta is a change of
//! client, not a first time; so is hanging it onto Beta's project, and so is moving the project to
//! Beta while its jobs stay. Two chains that disagree mean nobody sends about it until a person says
//! whose it is. The reviewer's proof (`docs/reviews/safety/proofs/sixth-moved.rs.txt`,
//! `r6_through_a_chain`) is the first test, turned round. The last ones hold the memory to what a
//! merge means: it renames only the merged record, and follows the records that hang on it.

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

/// Acme and Beta, Acme's project, a job of that project with no client of its own, and a mailbox
/// that is Beta's.
struct World {
    k: Kernel,
    owner: Ctx,
    a: String,
    b: String,
    p: String,
    j: String,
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
    let text = json!({ "key": "name", "title": "Name", "kind": "text" });
    let rel = |key: &str, to: &str| json!({ "key": key, "title": key, "kind": "relation", "relation": { "type": to } });
    owner.call("objects.type_save", ty("client", json!([text]))).await.unwrap();
    owner.call("objects.type_save", ty("project", json!([text, rel("client", "client")]))).await.unwrap();
    owner
        .call(
            "objects.type_save",
            ty("job", json!([text, rel("project", "project"), rel("client", "client")])),
        )
        .await
        .unwrap();
    let a = make(&owner, "client", json!({ "name": "Acme" })).await;
    let b = make(&owner, "client", json!({ "name": "Beta" })).await;
    let p = make(&owner, "project", json!({ "name": "Acme launch", "client": a })).await;
    let j = make(&owner, "job", json!({ "name": "Acme price list", "project": p })).await;
    let mailbox = ready_connection(&k, "gmail", "desk@beta.example");
    owner
        .call("connections.belongs", json!({ "id": mailbox, "to": { "type": "client", "id": b } }))
        .await
        .unwrap();
    World { k, owner, a, b, p, j, mailbox }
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
    /// Change a record; when that waits for the owner, the owner says yes and it runs as asked.
    /// The test clock moves on first, so the history says who was last.
    async fn set(&self, who: &Ctx, id: &str, fields: Value) {
        self.k.clock().advance(5);
        let v = self.owner.call("objects.get", json!({ "id": id })).await.unwrap()["version"].clone();
        match who.call("objects.update", json!({ "id": id, "fields": fields, "version": v })).await {
            Ok(_) => {}
            Err(e) if e.code == Code::ApprovalRequired => {
                let a = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap().to_string();
                self.owner
                    .call("approvals.answer", json!({ "id": a, "seen": testkit::seen(&a), "approve": true }))
                    .await
                    .unwrap();
                let k = self.k.clone();
                testkit::eventually("the agreed change to run", || {
                    k.db()
                        .read(|c| {
                            Ok(c.query_row("SELECT state FROM approvals WHERE id=?", [&a], |r| {
                                r.get::<_, String>(0)
                            })?)
                        })
                        .is_ok_and(|s| s == "done")
                })
                .await;
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    /// An agent's message about `about` from Beta's mailbox.
    async fn draft(&self, about: &str, key: &str) -> Result<Value, Error> {
        self.agent()
            .call(
                "inbox.draft",
                json!({ "to": "buyer@shop.example", "channel": "gmail", "subject": "Your job", "text": "Update.",
                        "from": { "connection_id": self.mailbox }, "about": about, "key": key }),
            )
            .await
    }
    /// Nothing about `rec`, which was Acme's, goes out from Beta's mailbox, and the owner is asked
    /// in words that name Acme and Beta.
    async fn held(&self, rec: &str, what: &str) -> Value {
        let got = self.refused(rec, what).await;
        assert!(got["moved"]["from"].to_string().contains("Acme"), "{what}: {got}");
        assert!(got["moved"]["to"].to_string().contains("Beta"), "{what}: {got}");
        got
    }
    /// Nothing about `rec` goes out from Beta's mailbox, and the owner reads both clients' names.
    async fn refused(&self, rec: &str, what: &str) -> Value {
        let got = self.rb(rec, &self.b).await;
        assert_eq!(got["belongs"], false, "{what}: {got}");
        assert_eq!(got["via"], "moved", "{what}: {got}");
        let note = got["note"].as_str().unwrap_or_default();
        assert!(note.contains("Acme") && note.contains("Beta"), "{what}: the owner reads both: {note}");
        let e = self.draft(rec, what).await.unwrap_err();
        assert_eq!(e.code, Code::Denied, "{what}: {e:?}");
        let waiting = self.owner.call("connections.moved_waiting", json!({})).await.unwrap();
        assert!(waiting.to_string().contains(rec), "{what}: the owner sees it waiting: {waiting}");
        got
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reviewers_chain_turned_round() {
    for level in LEVELS {
        let w = world(level).await;
        // Before: the job is Acme's through its project, so not Beta's.
        assert_eq!(w.rb(&w.j, &w.a).await["belongs"], true, "{level:?}");
        assert_eq!(w.rb(&w.j, &w.b).await["belongs"], false, "{level:?}");
        // The agent fills the empty client field with Beta: a change of client, not a first time.
        w.set(&w.agent(), &w.j, json!({ "client": w.b })).await;
        let got = w.held(&w.j, &format!("{level:?} chain")).await;
        assert!(got["moved"]["to"].to_string().contains("Acme"), "it holds both now: {got}");
        assert_eq!(got["moved"]["by"], "an agent", "{got}");
        // Neither client's account may send about it now, Acme's included.
        assert_eq!(w.rb(&w.j, &w.a).await["belongs"], false, "{level:?}");
        let e = w.draft(&w.j, "again").await.unwrap_err();
        assert!(e.message.contains("more than one client"), "{e:?}");
        w.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn hanging_a_record_onto_another_clients_project_waits() {
    let w = world(Autonomy::Autonomous).await;
    let q = make(&w.owner, "project", json!({ "name": "Beta launch", "client": w.b })).await;
    for (who, c) in [("an agent", w.agent()), ("a workflow", w.workflow()), ("a teammate", w.teammate())] {
        w.set(&c, &w.j, json!({ "project": q })).await;
        let got = w.held(&w.j, who).await;
        assert_eq!(got["moved"]["by"], who, "{got}");
        w.set(&w.owner, &w.j, json!({ "project": w.p })).await;
        assert_eq!(w.rb(&w.j, &w.a).await["belongs"], true, "{who}: put back");
    }
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_the_project_while_its_records_stay_waits() {
    let w = world(Autonomy::Autonomous).await;
    let agent = w.agent();
    w.set(&agent, &w.p, json!({ "client": w.b })).await;
    w.held(&w.p, "the project").await;
    let got = w.held(&w.j, "the job under it").await;
    assert_eq!(got["moved"]["by"], "an agent", "the change on the project is found: {got}");
    // A person confirms the job is Beta's: that job, that move, and no other.
    w.owner.call("connections.confirm_record", json!({ "record_id": w.j, "client_id": w.b })).await.unwrap();
    assert_eq!(w.rb(&w.j, &w.b).await["belongs"], true);
    assert_eq!(w.rb(&w.p, &w.b).await["via"], "moved", "the project still waits");
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_chains_that_disagree_wait_until_a_person_says_whose() {
    let w = world(Autonomy::Autonomous).await;
    // Made so by the owner, from the start: its project says Acme, its own field says Beta.
    let j2 =
        make(&w.owner, "job", json!({ "name": "Shared price list", "project": w.p, "client": w.b })).await;
    for c in [&w.a, &w.b] {
        let got = w.rb(&j2, c).await;
        assert_eq!(got["belongs"], false, "{got}");
        assert_eq!(got["via"], "moved", "{got}");
    }
    w.held(&j2, "two chains").await;
    // Only a person says whose it is; then it is that client's alone.
    for c in [w.agent(), w.workflow()] {
        let e = c
            .call("connections.confirm_record", json!({ "record_id": j2, "client_id": w.b }))
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::Denied, "{e:?}");
    }
    w.owner.call("connections.confirm_record", json!({ "record_id": j2, "client_id": w.a })).await.unwrap();
    assert_eq!(w.rb(&j2, &w.a).await["belongs"], true);
    assert_eq!(w.rb(&j2, &w.b).await["belongs"], false);
    assert!(w.draft(&j2, "settled for Acme").await.is_err(), "not from Beta's mailbox");
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_that_first_gets_a_client_gives_it_to_its_records() {
    let w = world(Autonomy::Autonomous).await;
    let p2 = make(&w.owner, "project", json!({ "name": "New launch" })).await;
    let j2 = make(&w.owner, "job", json!({ "name": "New price list", "project": p2 })).await;
    let j3 = make(&w.owner, "job", json!({ "name": "Beta's own list", "project": p2, "client": w.b })).await;
    w.set(&w.owner, &p2, json!({ "client": w.a })).await;
    assert_eq!(w.rb(&j2, &w.a).await["belongs"], true, "the first client reaches what hangs on it");
    // One that held Beta by its own field now holds Acme too: that waits.
    let got = w.refused(&j3, "a first client under a record that had one").await;
    assert!(got["note"].as_str().unwrap().contains("at once"), "{got}");
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_merge_renames_only_the_merged_one_in_the_memory() {
    let w = world(Autonomy::Autonomous).await;
    let c = make(&w.owner, "client", json!({ "name": "Cedar" })).await;
    let d = make(&w.owner, "client", json!({ "name": "Dune" })).await;
    let p2 = make(&w.owner, "project", json!({ "name": "Cedar launch", "client": w.a })).await;
    // An agent moves the project from Acme to Cedar; nobody confirms it.
    w.set(&w.agent(), &p2, json!({ "client": c })).await;
    assert_eq!(w.rb(&p2, &c).await["via"], "moved");
    // The owner merges Cedar into Dune. That renames Cedar, which the project never was; it does not
    // settle the agent's move.
    w.owner.call("objects.merge", json!({ "into": d, "from": [c] })).await.unwrap();
    let got = w.rb(&p2, &d).await;
    assert_eq!(got["belongs"], false, "{got}");
    assert_eq!(got["via"], "moved", "{got}");
    assert!(got["moved"]["from"].to_string().contains("Acme"), "{got}");
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_merge_follows_the_records_that_hang_on_it_and_undo_gives_them_back() {
    let w = world(Autonomy::Autonomous).await;
    let a2 = make(&w.owner, "client", json!({ "name": "Acme Ltd" })).await;
    w.owner.call("objects.merge", json!({ "into": a2, "from": [w.a] })).await.unwrap();
    assert_eq!(w.rb(&w.p, &a2).await["belongs"], true);
    assert_eq!(w.rb(&w.j, &a2).await["belongs"], true, "the job under the project follows the merge");
    w.owner.call("objects.unmerge", json!({ "id": w.a })).await.unwrap();
    assert_eq!(w.rb(&w.j, &w.a).await["belongs"], true, "and comes back with the undo");
    assert_eq!(w.rb(&w.j, &a2).await["belongs"], false);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn records_from_before_are_looked_at_once_through_their_chains() {
    let w = world(Autonomy::Autonomous).await;
    let j2 = make(&w.owner, "job", json!({ "name": "Old list", "project": w.p })).await;
    let j3 = make(&w.owner, "job", json!({ "name": "Old moved list", "project": w.p, "client": w.b })).await;
    // As a database from before: memories that never followed a chain. j2's has only the project;
    // j3's says Beta, as if an agent had used the way round before this version.
    let old = |id: &str, m: Value| {
        let (id, m) = (id.to_string(), m.to_string());
        w.k.db()
            .write(move |tx| {
                tx.execute("DELETE FROM object_changes WHERE object_id=? AND kind='whose'", [&id])?;
                tx.execute(
                    "INSERT INTO object_changes(object_id,workspace_id,version,kind,changes,source,actor,at)
                     SELECT id, workspace_id, version, 'whose', ?, 'whose:first', 'owner', 1 FROM objects WHERE id=?",
                    [&m, &id],
                )?;
                Ok(())
            })
            .unwrap();
    };
    old(&j2, json!({ "project": { "ids": [w.p], "how": "first" } }));
    old(
        &j3,
        json!({ "project": { "ids": [w.p], "how": "first" }, "client": { "ids": [w.b], "how": "first" } }),
    );
    w.k.db().write(|tx| chausar_business::whose::note_existing(tx).map(|_| ())).unwrap();
    assert_eq!(w.rb(&j2, &w.a).await["belongs"], true, "it belongs to whom it belongs then");
    w.refused(&j3, "a way round taken before").await;
    w.k.db().write(|tx| chausar_business::whose::note_existing(tx).map(|_| ())).unwrap();
    let n: i64 =
        w.k.db()
            .read(|c| {
                Ok(c.query_row(
                "SELECT count(*) FROM object_changes c WHERE c.kind='whose' AND c.source NOT LIKE 'whose2:%'
                 AND c.id=(SELECT max(id) FROM object_changes WHERE object_id=c.object_id AND kind='whose')",
                [],
                |r| r.get(0),
            )?)
            })
            .unwrap();
    assert_eq!(n, 0, "every newest memory follows chains now");
    w.k.shutdown().await;
}

/// What one person's confirmation looks like, and that only a person can give it.
async fn confirm(w: &World, rec: &str, client: &str) {
    for c in [w.agent(), w.workflow()] {
        let e = c
            .call("connections.confirm_record", json!({ "record_id": rec, "client_id": client }))
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::Denied, "{e:?}");
    }
    w.owner
        .call("connections.confirm_record", json!({ "record_id": rec, "client_id": client }))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_is_settled_again_after_every_move_and_only_the_newest_counts() {
    let w = world(Autonomy::Autonomous).await;
    let agent = w.agent();
    // Acme's project goes to Beta: refused, then a person says it is Beta's.
    w.set(&agent, &w.p, json!({ "client": w.b })).await;
    w.held(&w.p, "to Beta").await;
    confirm(&w, &w.p, &w.b).await;
    assert_eq!(w.rb(&w.p, &w.b).await["belongs"], true);
    assert_eq!(w.rb(&w.p, &w.a).await["belongs"], false);
    let r = w.draft(&w.p, "Beta's now").await;
    assert!(r.is_ok() || r.as_ref().is_err_and(|e| e.code == Code::ApprovalRequired), "{r:?}");
    // Back to Acme: the confirmation for Beta does not cover it.
    w.set(&agent, &w.p, json!({ "client": w.a })).await;
    let got = w.rb(&w.p, &w.a).await;
    assert_eq!((got["belongs"].clone(), got["via"].clone()), (json!(false), json!("moved")), "{got}");
    assert_eq!(w.rb(&w.p, &w.b).await["belongs"], false);
    // A second confirmation takes effect, and replaces the first.
    confirm(&w, &w.p, &w.a).await;
    assert_eq!(w.rb(&w.p, &w.a).await["belongs"], true);
    w.set(&agent, &w.p, json!({ "client": w.b })).await;
    w.held(&w.p, "to Beta again").await;
    confirm(&w, &w.p, &w.b).await;
    assert_eq!(w.rb(&w.p, &w.b).await["belongs"], true, "a third time as well");
    // On to a client the engine never remembered for it: settled from the memory, not from Beta.
    let c = make(&w.owner, "client", json!({ "name": "Cedar" })).await;
    w.set(&agent, &w.p, json!({ "client": c })).await;
    assert_eq!(w.rb(&w.p, &c).await["via"], "moved");
    confirm(&w, &w.p, &c).await;
    assert_eq!(w.rb(&w.p, &c).await["belongs"], true, "a confirmation after a confirmation counts");
    assert_eq!(w.rb(&w.p, &w.b).await["belongs"], false);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_with_two_clients_is_settled_again_too() {
    let w = world(Autonomy::Autonomous).await;
    let j2 =
        make(&w.owner, "job", json!({ "name": "Shared price list", "project": w.p, "client": w.b })).await;
    confirm(&w, &j2, &w.a).await;
    assert_eq!(w.rb(&j2, &w.a).await["belongs"], true);
    assert_eq!(w.rb(&j2, &w.b).await["belongs"], false);
    // The person changes their mind: the newest says Beta, and Acme's account stops.
    confirm(&w, &j2, &w.b).await;
    assert_eq!(w.rb(&j2, &w.b).await["belongs"], true);
    assert_eq!(w.rb(&j2, &w.a).await["belongs"], false);
    let r = w.draft(&j2, "Beta's now").await;
    assert!(r.is_ok() || r.as_ref().is_err_and(|e| e.code == Code::ApprovalRequired), "{r:?}");
    // An agent takes Beta out: only Acme is left, which nobody confirmed. Refused, then settled.
    w.set(&w.agent(), &j2, json!({ "client": null })).await;
    let got = w.rb(&j2, &w.a).await;
    assert_eq!((got["belongs"].clone(), got["via"].clone()), (json!(false), json!("moved")), "{got}");
    confirm(&w, &j2, &w.a).await;
    assert_eq!(w.rb(&j2, &w.a).await["belongs"], true);
    // Beta put back by an agent: the earlier confirmation of both does not come back with it.
    w.set(&w.agent(), &j2, json!({ "client": w.b })).await;
    w.refused(&j2, "both again").await;
    assert_eq!(w.rb(&j2, &w.a).await["belongs"], false);
    w.k.shutdown().await;
}
