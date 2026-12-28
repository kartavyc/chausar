use chausar_business::Business;
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Module, Reach, Setup, testkit};
use serde_json::{Value, json};

const CREATE: &str = "objects.customer_create";

struct Level(Autonomy);

#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "crm_creation_test"
    }

    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn ask(c: &Ctx, input: Value) -> Approval {
    let e = c.call(CREATE, input).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let data = e.data.unwrap();
    c.read(|db| approval::get(db, data["approval_id"].as_str().unwrap())).unwrap()
}

fn answer(a: &Approval) -> Value {
    json!({"id":a.id,"approve":true,"seen":a.facts.bound})
}

async fn grant(owner: &Ctx) {
    call(
        owner,
        "permissions.save",
        json!({"policy":{"title":"File intake records","rule":"allow","scope":{"tools":["objects.*"]}}}),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn generic_routes_cannot_create_crm_records_and_an_exact_approval_runs_once() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(Business), Box::new(Level(level))]).await;
        let owner = testkit::owner(&k);
        let agent = testkit::agent(&k, "agt_intake");
        let flow = |reach| {
            owner.clone().with_actor(Actor::Workflow {
                workflow_id: "wf_counter_intake".into(),
                run_id: "run_counter_intake".into(),
                step: Some("file_record".into()),
                reach,
            })
        };
        let authored_by_agent = flow(Some(Reach {
            autonomy: level,
            agents: vec!["agt_intake".into()],
            tools: Some(vec!["objects.*".into()]),
            author: Some("agent:agt_intake".into()),
        }));
        grant(&owner).await;

        let customer = json!({"type":"customer","fields":{
            "name":"  Alder Fixtures  ","email":"ORDERS@ALDER-FIXTURES.EXAMPLE","tags":["showroom"]
        }});
        let lead = json!({"type":"lead","fields":{"name":"Marsh & Reed inquiry","source":"referral"}});
        call(&owner, "objects.type_save", json!({
            "name":"counter_intake","title":"Counter intake","plural":"Counter intakes",
            "title_field":"name","fields":[{"key":"name","title":"Name","kind":"text"}],
            "actions":[{"name":"file_customer","title":"File customer","op":"objects.create","input":customer}]
        })).await;
        let desk = call(
            &owner,
            "objects.create",
            json!({"type":"counter_intake","fields":{"name":"Front counter"}}),
        )
        .await;
        for actor in [&agent, &authored_by_agent] {
            for input in [&customer, &lead] {
                let mut spoofed = input.clone();
                spoofed["origin"] = json!("playbook:job-search-service");
                for (op, body) in [
                    ("objects.create", spoofed),
                    ("tools.call", json!({"name":"objects.create","input":input})),
                    (
                        "objects.import",
                        json!({"type":input["type"],"csv":"Name,Email\nHarbour Lighting,orders@harbour-lighting.example\n"}),
                    ),
                ] {
                    let e = actor.call(op, body).await.unwrap_err();
                    assert_eq!(e.code, Code::Denied, "{level:?} {op}: {e:?}");
                }
            }
            let preview = call(
                actor,
                "objects.import",
                json!({"type":"customer","csv":"Name\nHarbour Lighting\n","preview":true}),
            )
            .await;
            assert_eq!(preview["rows"], 1);
            assert_eq!(preview["created"], json!([]));
            let mut press = json!({"id":desk["id"],"action":"file_customer"});
            let shown = actor.call("objects.act", press.clone()).await.unwrap_err();
            assert_eq!(shown.code, Code::NotAllowedNow, "{shown:?}");
            press["seen"] = shown.data.unwrap()["seen"].clone();
            let blocked = actor.call("objects.act", press).await.unwrap_err();
            assert_eq!(blocked.code, Code::Denied, "{blocked:?}");
        }
        let trusted = flow(None);
        let trusted_lead = call(&trusted, "objects.create", lead).await;
        assert_eq!(trusted_lead["fields"]["source"], "referral");
        let pending = ask(&agent, customer.clone()).await;
        assert_eq!(pending.id, ask(&agent, customer.clone()).await.id);
        let shown = json!(pending.facts.shown).to_string();
        for exact in ["Customer", "Alder Fixtures", "orders@alder-fixtures.example", "showroom", "active"] {
            assert!(shown.contains(exact), "{shown}");
        }
        assert_eq!(call(&owner, "objects.query", json!({"type":"customer"})).await["total"], 0);
        let mut standing = answer(&pending);
        standing["remember"] = json!("tool");
        assert_eq!(owner.call("approvals.answer", standing).await.unwrap_err().code, Code::InvalidInput);
        let mut edited = answer(&pending);
        edited["input"] = json!({"type":"customer","fields":{"name":"Different buyer"}});
        assert_eq!(owner.call("approvals.answer", edited).await.unwrap_err().code, Code::InvalidInput);
        call(&owner, "approvals.answer", answer(&pending)).await;
        let saved = || owner.read(|db| approval::get(db, &pending.id)).unwrap();
        testkit::eventually("creation to finish", || {
            matches!(saved().state, ApprovalState::Done | ApprovalState::Failed)
        })
        .await;
        assert_eq!(saved().state, ApprovalState::Done, "{:?}", saved());
        assert!(owner.call("approvals.answer", answer(&pending)).await.is_err());
        agent.call_under(Some(&pending.id), CREATE, customer).await.unwrap_err();
        let rows = call(&owner, "objects.query", json!({"type":"customer"})).await;
        assert_eq!(rows["total"], 1);
        assert_eq!(rows["rows"][0]["fields"]["name"], "Alder Fixtures");
        assert_eq!(rows["rows"][0]["origin"], "agent:agt_intake");
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_create_approval_is_invalid_after_the_contact_changes_and_respects_generic_denials() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_intake");
    grant(&owner).await;
    let person =
        call(&owner, "objects.create", json!({"type":"person","fields":{"name":"Rae at the showroom"}}))
            .await;
    let input = json!({"type":"customer","fields":{"name":"Oriel Counterworks","person":person["id"]}});
    let pending = ask(&agent, input.clone()).await;
    assert!(json!(pending.facts.shown).to_string().contains("Rae at the showroom"));
    call(&owner, "objects.update", json!({"id":person["id"],"fields":{"name":"Ari at the showroom"}})).await;
    let stale = owner.call("approvals.answer", answer(&pending)).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict, "{stale:?}");
    assert_eq!(call(&owner, "objects.query", json!({"type":"customer"})).await["total"], 0);
    call(
        &owner,
        "permissions.save",
        json!({"policy":{"title":"Hold new records","rule":"deny",
        "scope":{"tools":["objects.create"],"agent_ids":["agt_intake"]}}}),
    )
    .await;
    let refused = agent.call(CREATE, input).await.unwrap_err();
    assert_eq!(refused.code, Code::Denied, "{refused:?}");
    k.shutdown().await;
}
