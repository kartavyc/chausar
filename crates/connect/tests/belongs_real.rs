//! Whose a record is, with the real business module: only a relation field its type declares
//! counts, and an agent or workflow cannot move a record from one client to another by changing
//! it (fourth safety review, proof `whose_a_record_is_can_be_set_by_a_link`). A record a workflow
//! makes for a client simply works.

mod common;

use chausar_kernel::{Actor, Autonomy, Ctx, Kernel, Module, Setup, testkit};
use common::*;
use serde_json::{Value, json};

struct Level;
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "test_level"
    }
    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, _, _| Ok(Autonomy::Autonomous));
    }
}

async fn engine() -> (Kernel, Ctx, Ctx, Ctx, [String; 3]) {
    let k = testkit::kernel(vec![
        Box::new(chausar_connect::Connect::default()),
        Box::new(Outreach::default()),
        Box::new(chausar_business::Business),
        Box::new(Level),
    ])
    .await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agent_n");
    let wf = k.ctx(
        Actor::Workflow { workflow_id: "wf_import".into(), run_id: "run_1".into(), step: None, reach: None },
        Some(&ws),
    );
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
                { "key": "client", "title": "Client", "kind": "relation", "relation": { "type": "client" } }
            ])),
        )
        .await
        .unwrap();
    let mk = |c: &Ctx, ty: &str, f: Value| {
        let (c, ty) = (c.clone(), ty.to_string());
        async move {
            c.call("objects.create", json!({ "type": ty, "fields": f })).await.unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let a = mk(&owner, "client", json!({ "name": "Acme" })).await;
    let b = mk(&owner, "client", json!({ "name": "Beta" })).await;
    let m = mk(&owner, "matter", json!({ "name": "Matter 1", "client": a })).await;
    (k, owner, agent, wf, [a, b, m])
}

async fn rb(c: &Ctx, rec: &str, client: &str) -> Value {
    c.call("connections.record_belongs", json!({ "record_id": rec, "client_id": client })).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_cannot_move_a_record_to_another_client() {
    let (k, owner, agent, _wf, [a, b, m]) = engine().await;
    assert_eq!(rb(&agent, &m, &a).await["belongs"], true);
    assert_eq!(rb(&agent, &m, &b).await["belongs"], false);
    // A link under a name the type does not declare, and one that is a text: nothing.
    let _ = agent.call("objects.link", json!({ "from": m, "rel": "mentions", "to": b })).await;
    assert_eq!(rb(&agent, &m, &b).await["belongs"], false);
    // The field itself, by link or by update: moved, so neither client's until a person confirms.
    for how in ["link", "update"] {
        let (client, other) = (&b, &a);
        let r = if how == "link" {
            agent.call("objects.link", json!({ "from": m, "rel": "client", "to": client })).await
        } else {
            let v = owner.call("objects.get", json!({ "id": m })).await.unwrap()["version"].clone();
            agent
                .call("objects.update", json!({ "id": m, "fields": { "client": client }, "version": v }))
                .await
        };
        r.unwrap();
        for c in [&a, &b] {
            let got = rb(&agent, &m, c).await;
            assert_eq!(got["belongs"], false, "{how}: {got}");
            assert_eq!(got["via"], "moved");
        }
        let note = rb(&agent, &m, client).await["note"].as_str().unwrap().to_string();
        assert!(note.contains("Acme's") && note.contains("an agent") && note.contains("confirm"), "{note}");
        // The owner puts it back by hand: it holds what the engine remembers, so it counts again.
        // (Changing it by hand to another client is a move like any other: see the confirmation.)
        let v = owner.call("objects.get", json!({ "id": m })).await.unwrap()["version"].clone();
        owner
            .call("objects.update", json!({ "id": m, "fields": { "client": other }, "version": v }))
            .await
            .unwrap();
        assert_eq!(rb(&agent, &m, other).await["belongs"], true, "{how}: put back");
        assert_eq!(rb(&agent, &m, client).await["belongs"], false);
    }
    // Clearing it and then putting another client in is still a move.
    let v = owner.call("objects.get", json!({ "id": m })).await.unwrap()["version"].clone();
    agent
        .call("objects.update", json!({ "id": m, "fields": { "client": null }, "version": v }))
        .await
        .unwrap();
    let v = owner.call("objects.get", json!({ "id": m })).await.unwrap()["version"].clone();
    agent.call("objects.update", json!({ "id": m, "fields": { "client": b }, "version": v })).await.unwrap();
    assert_eq!(rb(&agent, &m, &b).await["belongs"], false);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_a_workflow_makes_for_a_client_simply_works() {
    let (k, owner, agent, wf, [a, b, _m]) = engine().await;
    let made = wf
        .call(
            "objects.create",
            json!({ "type": "matter", "fields": { "name": "Imported invoice", "client": a } }),
        )
        .await
        .unwrap();
    let id = made["id"].as_str().unwrap().to_string();
    assert_eq!(rb(&agent, &id, &a).await["belongs"], true);
    assert_eq!(rb(&agent, &id, &b).await["belongs"], false);
    // A record made without a client: the first one put in counts, whoever put it there.
    let bare =
        wf.call("objects.create", json!({ "type": "matter", "fields": { "name": "Loose" } })).await.unwrap();
    let bare = bare["id"].as_str().unwrap().to_string();
    let v = owner.call("objects.get", json!({ "id": bare })).await.unwrap()["version"].clone();
    wf.call("objects.update", json!({ "id": bare, "fields": { "client": b }, "version": v })).await.unwrap();
    assert_eq!(rb(&agent, &bare, &b).await["belongs"], true);
    // And a later move of the workflow's record by an agent is not.
    let v = owner.call("objects.get", json!({ "id": id })).await.unwrap()["version"].clone();
    agent.call("objects.update", json!({ "id": id, "fields": { "client": b }, "version": v })).await.unwrap();
    assert_eq!(rb(&agent, &id, &b).await["belongs"], false);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_confirms_a_moved_record_and_it_stops_covering_the_next_move() {
    let (k, owner, agent, wf, [a, b, m]) = engine().await;
    let v = owner.call("objects.get", json!({ "id": m })).await.unwrap()["version"].clone();
    agent.call("objects.update", json!({ "id": m, "fields": { "client": b }, "version": v })).await.unwrap();
    let got = rb(&agent, &m, &b).await;
    assert_eq!(got["via"], "moved");
    assert_eq!(got["moved"]["to"][0]["title"], "Beta");
    assert_eq!(got["moved"]["from"][0]["id"], a.as_str());
    assert_eq!(got["moved"]["field"], "client");
    // Agents and workflows are refused, and nothing changes.
    let ask = json!({ "record_id": m, "client_id": b });
    for who in [&agent, &wf] {
        let e = who.call("connections.confirm_record", ask.clone()).await.unwrap_err();
        assert!(
            matches!(e.code, chausar_kernel::Code::Denied | chausar_kernel::Code::ApprovalRequired),
            "{e:?}"
        );
        assert_eq!(rb(&agent, &m, &b).await["belongs"], false);
    }
    // Not the client it holds now: nothing to confirm.
    assert!(
        owner.call("connections.confirm_record", json!({ "record_id": m, "client_id": a })).await.is_err()
    );
    // The owner says yes: kept with who, and it counts.
    let done = owner.call("connections.confirm_record", ask.clone()).await.unwrap();
    assert_eq!(done["by"], "owner");
    assert_eq!(rb(&agent, &m, &b).await["belongs"], true);
    assert_eq!(rb(&agent, &m, &a).await["belongs"], false);
    // An unrelated change after the yes does not undo it.
    let v = owner.call("objects.get", json!({ "id": m })).await.unwrap()["version"].clone();
    agent
        .call("objects.update", json!({ "id": m, "fields": { "name": "Renamed" }, "version": v }))
        .await
        .unwrap();
    assert_eq!(rb(&agent, &m, &b).await["belongs"], true);
    // Back to where it was: not what the person confirmed, so neither client's.
    let v = owner.call("objects.get", json!({ "id": m })).await.unwrap()["version"].clone();
    agent.call("objects.update", json!({ "id": m, "fields": { "client": a }, "version": v })).await.unwrap();
    assert_eq!(rb(&agent, &m, &a).await["via"], "moved");
    assert_eq!(rb(&agent, &m, &b).await["via"], "moved");
    // On to a third client: the yes for Beta does not cover it.
    let c = owner
        .call("objects.create", json!({ "type": "client", "fields": { "name": "Cedar" } }))
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let v = owner.call("objects.get", json!({ "id": m })).await.unwrap()["version"].clone();
    agent.call("objects.update", json!({ "id": m, "fields": { "client": c }, "version": v })).await.unwrap();
    for x in [&a, &b, &c] {
        assert_eq!(rb(&agent, &m, x).await["belongs"], false);
    }
    assert_eq!(rb(&agent, &m, &c).await["moved"]["from"][0]["title"], "Beta");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_send_carries_what_the_screen_needs_and_goes_once_a_person_confirms() {
    let (k, owner, agent, wf, [a, b, m]) = engine().await;
    let mailbox = ready_connection(&k, "gmail", "desk@beta.example");
    owner
        .call("connections.belongs", json!({ "id": mailbox, "to": { "type": "client", "id": b } }))
        .await
        .unwrap();
    let v = owner.call("objects.get", json!({ "id": m })).await.unwrap()["version"].clone();
    wf.call("objects.update", json!({ "id": m, "fields": { "client": b }, "version": v })).await.unwrap();
    let msg = |key: &str| {
        json!({ "to": "buyer@shop.example", "channel": "gmail", "subject": "Your matter", "text": "Update.",
                "from": { "connection_id": mailbox }, "about": m, "key": key })
    };
    let e = agent.call("inbox.draft", msg("first")).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Denied, "{e:?}");
    let d = e.data.clone().expect("the refusal carries data");
    assert_eq!(d["moved"]["record_id"], m.as_str());
    assert_eq!(d["moved"]["field"], "client");
    assert_eq!(d["moved"]["from"][0]["id"], a.as_str());
    assert_eq!(d["moved"]["to"][0]["id"], b.as_str());
    assert_eq!(d["moved"]["by"], "a workflow");
    // It stays on the owner's list until somebody settles it.
    let list = owner.call("connections.moved_waiting", json!({})).await.unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list[0]["record_id"], m.as_str());
    assert_eq!(list[0]["tried_by"], "an agent");
    assert_eq!(list[0]["connection_id"], mailbox.as_str());
    // "Put it back" is the person's own change of the field: the matter is A's again.
    let v = owner.call("objects.get", json!({ "id": m })).await.unwrap()["version"].clone();
    owner.call("objects.update", json!({ "id": m, "fields": { "client": a }, "version": v })).await.unwrap();
    assert_eq!(rb(&agent, &m, &a).await["belongs"], true);
    let list = owner.call("connections.moved_waiting", json!({})).await.unwrap();
    assert!(list.as_array().unwrap().is_empty(), "put back, so nothing waits: {list}");
    assert!(agent.call("inbox.draft", msg("second")).await.is_err(), "still not Beta's mailbox");
    // Moved again, then the person says yes to Beta, and the same message goes through.
    let v = owner.call("objects.get", json!({ "id": m })).await.unwrap()["version"].clone();
    wf.call("objects.update", json!({ "id": m, "fields": { "client": b }, "version": v })).await.unwrap();
    assert!(agent.call("inbox.draft", msg("third")).await.is_err());
    assert_eq!(
        owner.call("connections.moved_waiting", json!({})).await.unwrap().as_array().unwrap().len(),
        1
    );
    owner.call("connections.confirm_record", json!({ "record_id": m, "client_id": b })).await.unwrap();
    assert!(owner.call("connections.moved_waiting", json!({})).await.unwrap().as_array().unwrap().is_empty());
    let ok = agent.call("inbox.draft", msg("fourth")).await;
    assert!(
        ok.is_ok() || ok.as_ref().is_err_and(|e| e.code == chausar_kernel::Code::ApprovalRequired),
        "{ok:?}"
    );
    k.shutdown().await;
}
