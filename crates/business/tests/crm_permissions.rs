use chausar_business::Business;
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Module, Reach, Setup, testkit};
use serde_json::{Value, json};

struct SuggestOnly;

#[async_trait::async_trait]
impl Module for SuggestOnly {
    fn name(&self) -> &'static str {
        "crm_permissions_test"
    }

    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, _, _| Ok(Autonomy::Suggest));
    }
}

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn denied(c: &Ctx, op: &str, input: Value) {
    let e = c.call(op, input).await.expect_err(op);
    assert_eq!(e.code, Code::Denied, "{} {op}: {e:?}", c.actor);
}

async fn make(c: &Ctx, kind: &str, fields: Value) -> Value {
    ok(c, "objects.create", json!({"type":kind,"fields":fields})).await["id"].clone()
}

async fn record(c: &Ctx, id: &Value) -> Value {
    ok(c, "objects.get", json!({"id":id,"links":true})).await
}

fn edge(from: &Value, rel: &str, to: &Value) -> Value {
    json!({"from":from,"rel":rel,"to":to})
}

async fn standing_grants(owner: &Ctx) -> (Ctx, Ctx, Ctx) {
    for (title, mut scope) in [
        ("Desk agent", json!({"agent_ids":["agt_desk"]})),
        ("Intake workflow", json!({"workflow_ids":["wf_intake"],"agent_ids":["agt_intake"]})),
        ("Owner workflow", json!({"workflow_ids":["wf_owner_crm"]})),
    ] {
        scope["tools"] = json!(["objects.*", "objects.erase_fields"]);
        ok(owner, "permissions.save", json!({"policy":{"title":title,"rule":"allow","scope":scope}})).await;
    }
    let workflow = |id: &str, reach| {
        owner.clone().with_actor(Actor::Workflow {
            workflow_id: id.into(),
            run_id: format!("run_{id}"),
            step: Some("file_record".into()),
            reach,
        })
    };
    (
        testkit::agent(&owner.k, "agt_desk"),
        workflow(
            "wf_intake",
            Some(Reach {
                autonomy: Autonomy::Suggest,
                agents: vec!["agt_intake".into()],
                tools: Some(vec!["objects.*".into()]),
                author: Some("agent:agt_intake".into()),
            }),
        ),
        workflow("wf_owner_crm", None),
    )
}

#[tokio::test]
async fn standing_grants_do_not_authorize_crm_archives_or_custom_links() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(SuggestOnly)]).await;
    let owner = testkit::owner(&k);
    let (agent, workflow, manual_workflow) = standing_grants(&owner).await;
    let person = make(&owner, "person", json!({"name":"Rae at the showroom"})).await;
    let colleague = make(&owner, "person", json!({"name":"Deven at the showroom"})).await;
    let customer = make(&owner, "customer", json!({"name":"Cedar Display"})).await;
    let lead = make(&owner, "lead", json!({"name":"Mango referral","source":"referral"})).await;
    for actor in [&agent, &workflow] {
        // These writes need standing permission at Suggest, and the same permission covers the CRM calls.
        ok(actor, "objects.archive", json!({"id":person})).await;
        ok(actor, "objects.restore", json!({"id":person})).await;
        let ordinary = edge(&person, "met_at_showroom", &colleague);
        ok(actor, "objects.link", ordinary.clone()).await;
        ok(actor, "objects.unlink", ordinary).await;
    }
    for id in [&customer, &lead] {
        let before = record(&owner, id).await;
        for actor in [&agent, &workflow] {
            denied(actor, "objects.archive", json!({"id":id})).await;
        }
        assert_eq!(record(&owner, id).await, before);
        assert_eq!(ok(&owner, "objects.archive", json!({"id":id})).await["archived"], true);
        let archived = record(&owner, id).await;
        for actor in [&agent, &workflow] {
            denied(actor, "objects.restore", json!({"id":id})).await;
        }
        assert_eq!(record(&owner, id).await, archived);
        assert_eq!(ok(&manual_workflow, "objects.restore", json!({"id":id})).await["archived"], false);

        for (from, to) in [(id, &person), (&person, id)] {
            let input = edge(from, "met_at_showroom", to);
            let before = record(&owner, id).await;
            for actor in [&agent, &workflow] {
                denied(actor, "objects.link", input.clone()).await;
            }
            assert_eq!(record(&owner, id).await, before);
            ok(&manual_workflow, "objects.link", input.clone()).await;
            let linked = record(&owner, id).await;
            assert_eq!(linked["links"][0]["id"], person);
            for actor in [&agent, &workflow] {
                denied(actor, "objects.unlink", input.clone()).await;
            }
            assert_eq!(record(&owner, id).await, linked);
            ok(&owner, "objects.unlink", input).await;
            assert_eq!(record(&owner, id).await["links"], json!([]));
        }
    }
    k.shutdown().await;
}

#[tokio::test]
async fn standing_grants_cannot_write_crm_links_through_other_records() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(SuggestOnly)]).await;
    let owner = testkit::owner(&k);
    let (agent, workflow, _) = standing_grants(&owner).await;
    let customer = make(&owner, "customer", json!({"name":"Cedar Display"})).await;
    let person = make(&owner, "person", json!({"name":"Rae at the showroom"})).await;
    let project = make(&owner, "project", json!({"name":"Showroom signage","customer":customer})).await;
    let before = record(&owner, &project).await;
    ok(
        &owner,
        "objects.type_save",
        json!({"name":"intake_note","title":"Intake note","plural":"Intake notes","title_field":"name",
        "fields":[{"key":"name","title":"Name","kind":"text","required":true},
          {"key":"account","title":"Account","kind":"relation","to":["customer"],"default":customer}]}),
    )
    .await;

    for actor in [&agent, &workflow] {
        denied(actor, "objects.link", edge(&project, "customer", &person)).await;
        denied(actor, "objects.unlink", edge(&project, "customer", &customer)).await;
        for change in [person.clone(), Value::Null] {
            denied(actor, "objects.update",
                json!({"id":project,"version":before["version"],"fields":{"customer":change,"notes":"Changed at intake"}}))
                .await;
        }
        for input in [
            json!({"type":"project","fields":{"name":"New signage","customer":customer}}),
            json!({"type":"person","fields":{"name":"A showroom contact"},
                "links":[{"rel":"met_at_showroom","to":customer}]}),
            json!({"type":"customer","fields":{"name":"A showroom customer","person":person}}),
            json!({"type":"intake_note","fields":{"name":"A note inheriting the account","account":null}}),
        ] {
            denied(actor, "objects.create", input).await;
        }
        assert_eq!(record(&owner, &project).await, before);
    }
    assert_eq!(ok(&owner, "objects.query", json!({"type":"project"})).await["total"], 1);
    assert_eq!(ok(&owner, "objects.query", json!({"type":"person"})).await["total"], 1);
    assert_eq!(ok(&owner, "objects.query", json!({"type":"customer"})).await["total"], 1);
    assert_eq!(ok(&owner, "objects.query", json!({"type":"intake_note"})).await["total"], 0);

    // An ordinary update may repeat the current relation without writing a new CRM edge.
    ok(
        &agent,
        "objects.update",
        json!({"id":project,"version":before["version"],
        "fields":{"customer":customer,"notes":"Confirm the dimensions"}}),
    )
    .await;
    ok(&owner, "objects.link", edge(&project, "customer", &person)).await;
    assert_eq!(record(&owner, &project).await["fields"]["customer"], person);
    k.shutdown().await;
}

#[tokio::test]
async fn csv_import_rolls_back_a_batch_that_would_link_an_existing_customer() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(SuggestOnly)]).await;
    let owner = testkit::owner(&k);
    let (agent, workflow, _) = standing_grants(&owner).await;
    let customer = make(&owner, "customer", json!({"name":"Cedar Display"})).await;
    let csv = format!("Name,Customer\r\nCut vinyl,\r\nFit signage,{}\r\n", customer.as_str().unwrap());
    let input = json!({"type":"project","csv":csv});

    for actor in [&agent, &workflow] {
        let mut preview = input.clone();
        preview["preview"] = json!(true);
        assert_eq!(ok(actor, "objects.import", preview).await["rows"], 2);
        denied(actor, "objects.import", input.clone()).await;
    }
    assert_eq!(ok(&owner, "objects.query", json!({"type":"project"})).await["total"], 0);
    assert_eq!(record(&owner, &customer).await["links"], json!([]));

    let imported = ok(&owner, "objects.import", input).await;
    assert_eq!(imported["created"].as_array().unwrap().len(), 2);
    assert_eq!(record(&owner, &customer).await["links"][0]["id"], imported["created"][1]);
    k.shutdown().await;
}

#[tokio::test]
async fn a_schema_edit_cannot_backfill_or_reinterpret_an_existing_crm_relationship() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(SuggestOnly)]).await;
    let owner = testkit::owner(&k);
    let (agent, workflow, _) = standing_grants(&owner).await;
    let customer = make(&owner, "customer", json!({"name":"Cedar Display"})).await;
    let definition = json!({
        "name":"intake_note","title":"Intake note","plural":"Intake notes","title_field":"name",
        "fields":[{"key":"name","title":"Name","kind":"text","required":true},
            {"key":"reference","title":"Reference","kind":"text"}]
    });
    let initial = ok(&owner, "objects.type_save", definition.clone()).await;
    let note = make(&owner, "intake_note", json!({"name":"Showroom notes","reference":customer})).await;
    let before = record(&owner, &note).await;
    let mut backfill = definition.clone();
    backfill["version"] = initial["version"].clone();
    backfill["fields"].as_array_mut().unwrap().push(json!({
        "key":"account","title":"Account","kind":"relation","to":["customer"],"required":true,"default":customer
    }));
    let mut retype = definition;
    retype["version"] = initial["version"].clone();
    retype["fields"][1]["kind"] = json!("relation");
    retype["fields"][1]["to"] = json!(["customer"]);

    for actor in [&agent, &workflow] {
        denied(actor, "objects.type_save", backfill.clone()).await;
        denied(actor, "objects.type_save", retype.clone()).await;
    }
    assert_eq!(ok(&owner, "objects.type_get", json!({"name":"intake_note"})).await, initial);
    assert_eq!(record(&owner, &note).await, before);
    ok(&owner, "objects.type_save", backfill).await;
    assert_eq!(record(&owner, &note).await["fields"]["account"], customer);
    k.shutdown().await;
}

#[tokio::test]
async fn a_named_erase_grant_does_not_cover_crm_fields_or_inbound_relationships() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(SuggestOnly)]).await;
    let owner = testkit::owner(&k);
    let (agent, workflow, _) = standing_grants(&owner).await;
    let customer = make(&owner, "customer", json!({"name":"Cedar Display","notes":"Opening hours"})).await;
    let project = make(&owner, "project", json!({"name":"Showroom signage","customer":customer})).await;
    let customer_before = record(&owner, &customer).await;
    let project_before = record(&owner, &project).await;
    let padded_customer = format!(" {} ", customer.as_str().unwrap());
    let erase_notes = json!({"ids":[padded_customer],"fields":["notes"]});
    let erase_link = json!({"ids":[project],"fields":[" customer "]});

    for actor in [&agent, &workflow] {
        let person =
            make(actor, "person", json!({"name":"Rae at the showroom","notes":"Morning shift"})).await;
        ok(actor, "objects.erase_fields", json!({"ids":[person],"fields":["notes"]})).await;
        assert!(record(&owner, &person).await["fields"]["notes"].is_null());
        denied(actor, "objects.erase_fields", erase_notes.clone()).await;
        denied(actor, "objects.erase_fields", erase_link.clone()).await;
    }
    assert_eq!(record(&owner, &customer).await, customer_before);
    assert_eq!(record(&owner, &project).await, project_before);
    ok(&owner, "objects.erase_fields", erase_link).await;
    assert!(record(&owner, &project).await["fields"]["customer"].is_null());
    ok(&owner, "objects.erase_fields", erase_notes).await;
    assert!(record(&owner, &customer).await["fields"]["notes"].is_null());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_approval_cannot_displace_a_customer_added_after_the_request() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(SuggestOnly)]).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_desk");
    let project = make(&owner, "project", json!({"name":"Showroom signage"})).await;
    let person = make(&owner, "person", json!({"name":"Rae at the showroom"})).await;
    let customer = make(&owner, "customer", json!({"name":"Cedar Display"})).await;
    let input = edge(&project, "customer", &person);
    let pending = agent.call("objects.link", input.clone()).await.unwrap_err();
    assert_eq!(pending.code, Code::ApprovalRequired);
    let data = pending.data.unwrap();
    let id = data["approval_id"].as_str().unwrap();
    let saved = || k.db().read(|db| approval::get(db, id)).unwrap();
    ok(&owner, "objects.link", edge(&project, "customer", &customer)).await;
    let before = record(&owner, &project).await;

    // Refresh the preview so the job receives a current stamp and reaches the write guard.
    let preview = ok(&owner, "approvals.preview", json!({"id":id,"input":input})).await;
    ok(&owner, "approvals.answer", json!({"id":id,"approve":true,"seen":preview["bound"]})).await;
    testkit::eventually("the earlier link approval to finish", || {
        matches!(saved().state, ApprovalState::Done | ApprovalState::Failed)
    })
    .await;
    let failed = saved();
    assert_eq!(failed.state, ApprovalState::Failed);
    assert_eq!(failed.result.unwrap()["code"], "denied");
    assert_eq!(record(&owner, &project).await, before);
    k.shutdown().await;
}
