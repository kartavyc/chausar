use chausar_business::{Business, types};
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::job::{self, JobEvent, JobMachine, JobState};
use chausar_kernel::shown::{Shown, input_in_words};
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, HOUR, Module, NewJob, Op, Reach, Setup, testkit};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const CREATE: &str = "objects.customer_create";
const APPROVED_CALL: &str = "kernel.approved_call";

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

async fn settled(c: &Ctx, request: &Approval) -> Approval {
    let saved = || c.read(|db| approval::get(db, &request.id)).unwrap();
    testkit::eventually("creation to finish", || {
        matches!(saved().state, ApprovalState::Done | ApprovalState::Failed)
    })
    .await;
    saved()
}

async fn approve_create(owner: &Ctx, agent: &Ctx, input: Value) -> Approval {
    let pending = ask(agent, input).await;
    call(owner, "approvals.answer", answer(&pending)).await;
    let done = settled(owner, &pending).await;
    assert_eq!(done.state, ApprovalState::Done, "{done:?}");
    done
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
        let done = settled(&owner, &pending).await;
        assert_eq!(done.state, ApprovalState::Done, "{done:?}");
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

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_result_write_rolls_back_creation_and_restart_runs_the_approval_once() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_intake");
    let input = json!({"type":"customer","fields":{"name":"Dune Fixtures"}});
    let request = ask(&agent, input.clone()).await;
    owner
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER reject_creation_result BEFORE UPDATE OF state ON approvals
                 WHEN OLD.tool='objects.customer_create' AND OLD.state='approved'
                 BEGIN SELECT RAISE(ABORT, 'fixture: result could not commit'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    call(&owner, "approvals.answer", answer(&request)).await;
    testkit::eventually("the result write to fail", || {
        owner
            .read(|db| {
                Ok(db.query_row(
                    "SELECT state FROM jobs WHERE dedupe=?",
                    [format!("approved:{}", request.id)],
                    |row| row.get::<_, String>(0),
                )? == "failed")
            })
            .unwrap()
    })
    .await;
    let saved = owner.read(|db| approval::get(db, &request.id)).unwrap();
    assert_eq!(saved.state, ApprovalState::Approved);
    assert!(saved.result.is_none());
    assert_eq!(call(&owner, "objects.query", json!({"type":"customer"})).await["total"], 0);

    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, Clock::manual(testkit::START), vec![Box::new(Business)]);
    let owner = testkit::owner(&k);
    owner
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER reject_creation_result")?;
            Ok(())
        })
        .unwrap();
    k.start().await.unwrap();
    let done = settled(&owner, &request).await;
    assert_eq!(done.state, ApprovalState::Done, "{done:?}");
    let rows = call(&owner, "objects.query", json!({"type":"customer"})).await;
    assert_eq!(rows["total"], 1);
    assert_eq!(rows["rows"][0]["id"], done.result.as_ref().unwrap()["id"]);

    let agent = testkit::agent(&k, "agt_intake");
    let second = ask(&agent, input.clone()).await;
    let mut spoofed = input.clone();
    spoofed["origin"] = json!(format!("approval:{}", second.id));
    spoofed["source"] = spoofed["origin"].clone();
    let unrelated = call(&owner, "objects.create", spoofed).await;
    call(&owner, "approvals.answer", answer(&second)).await;
    let another = settled(&owner, &second).await;
    assert_eq!(another.state, ApprovalState::Done, "{another:?}");
    assert_ne!(another.id, done.id);
    let another = another.result.unwrap();
    assert_ne!(another["id"], rows["rows"][0]["id"]);
    assert_ne!(another["id"], unrelated["id"]);
    let other_ws =
        call(&owner, "workspaces.create", json!({"name":"Other workshop","kind":"business"})).await;
    let other_ws = other_ws["id"].as_str().unwrap();
    let other_owner = k.ctx(Actor::Owner, Some(other_ws));
    let other_agent = k.ctx(agent.actor.clone(), Some(other_ws));
    let error = other_agent.call_under(Some(&done.id), CREATE, input.clone()).await.unwrap_err();
    assert_eq!(error.code, Code::ApprovalRequired);
    assert_eq!(call(&other_owner, "objects.query", json!({"type":"customer"})).await["total"], 0);
    let elsewhere = approve_create(&other_owner, &other_agent, input).await;
    assert_eq!(elsewhere.result.unwrap()["workspace_id"], other_ws);
    assert_eq!(call(&owner, "objects.query", json!({"type":"customer"})).await["total"], 3);
    k.shutdown().await;
}

struct LegacyCreationReview;

#[async_trait::async_trait]
impl Module for LegacyCreationReview {
    fn name(&self) -> &'static str {
        "business"
    }

    // Reproduce the old registry against the real schema. Only the reopened
    // kernel should register the current version of objects.customer_create.
    fn migrations(&self) -> Vec<chausar_kernel::Migration> {
        Business.migrations()
    }

    fn register(&self, s: &mut Setup) {
        s.ops.add(
            Op::write(CREATE, "Create a customer or lead")
                .owners_yes("The owner reviews each new customer or lead.")
                .fixed_approval()
                .owner_only()
                .shows_or(|c, input| async move {
                    let t = c.read(|db| types::get(db, c.workspace()?, "customer"))?;
                    let fields = &input["fields"];
                    let digest = Sha256::digest(
                        json!([t.name, t.version, fields, "active", []]).to_string().as_bytes(),
                    );
                    let mut shown = vec![Shown {
                        digest: Some(hex::encode(digest)),
                        ..Shown::new("Record type", &t.title)
                    }];
                    shown.extend(input_in_words(fields));
                    shown.push(Shown::new("Stage", "active"));
                    Ok(shown)
                }),
            |_: Ctx, _: Value| async {
                Err::<(), _>(chausar_kernel::Error::internal("the legacy fixture never starts a worker"))
            },
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_legacy_approval_with_an_unknown_outcome_requires_a_fresh_review() {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(LegacyCreationReview)],
    );
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_intake");
    let input = json!({"type":"customer","fields":{"name":"Hawthorn Fixtures"}});
    let request = ask(&agent, input.clone()).await;
    call(&owner, "approvals.answer", answer(&request)).await;
    // Simulate the old insert committing while its approval is still recorded as approved.
    use chausar_business::objects::{self, Managed, NewObject, Source};
    let original = owner
        .write(|tx| {
            objects::create(
                tx,
                owner.workspace()?,
                NewObject {
                    type_: "customer".into(),
                    fields: input["fields"].as_object().unwrap().clone(),
                    links: vec![],
                    origin: Some(agent.actor.to_string()),
                    state: None,
                },
                &Source::default(),
                Managed::No,
            )
        })
        .unwrap();

    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, Clock::manual(testkit::START), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    let stopped = settled(&owner, &request).await;
    assert_eq!(stopped.state, ApprovalState::Failed, "{stopped:?}");
    assert_eq!(stopped.result.unwrap()["code"], "conflict");
    let rows = call(&owner, "objects.query", json!({"type":"customer"})).await;
    assert_eq!(rows["total"], 1);
    assert_eq!(rows["rows"][0]["id"], original.id);
    let agent = testkit::agent(&k, "agt_intake");
    let fresh = approve_create(&owner, &agent, input).await;
    assert_ne!(fresh.result.unwrap()["id"], original.id);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reclaimed_job_cannot_recreate_a_merged_or_forgotten_customer() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_intake");
    let mut approvals = Vec::new();
    for name in ["Tern Counterworks", "Larch Toolworks", "Fern Joinery"] {
        approvals
            .push(approve_create(&owner, &agent, json!({"type":"customer","fields":{"name":name}})).await);
    }
    let id = |index: usize| approvals[index].result.as_ref().unwrap()["id"].clone();
    let merged = id(0);
    let billed = id(1);
    let erased = id(2);
    call(&owner, "objects.update", json!({"id":merged,"fields":{"name":"Tern Fixtures"}})).await;
    call(&owner, "objects.merge", json!({"into":billed,"from":[merged]})).await;
    let draft = call(
        &owner,
        "money.invoice_create",
        json!({
            "customer":billed, "lines":[{"description":"Workshop hire","unit_minor":2500}]
        }),
    )
    .await;
    let invoice = call(&owner, "money.invoice_issue", json!({"id":draft["id"]})).await;
    for id in [&billed, &erased] {
        call(&owner, "privacy.forget", json!({"subject":id})).await;
    }
    let approvals: Vec<_> =
        approvals.iter().map(|a| owner.read(|db| approval::get(db, &a.id)).unwrap()).collect();

    // Put each finished approval back behind the job boundary a crashed worker can leave behind.
    let jobs = owner
        .write(|tx| {
            approvals
                .iter()
                .map(|approval| {
                    let id = tx.enqueue(NewJob::new(
                        &approval.workspace_id,
                        APPROVED_CALL,
                        json!({"id":approval.id}),
                    ))?;
                    tx.advance::<JobMachine>(&id, JobEvent::Claim, None)?;
                    tx.execute(
                        "UPDATE jobs SET lease_until=? WHERE id=?",
                        rusqlite::params![tx.now + HOUR, id],
                    )?;
                    Ok(id)
                })
                .collect::<chausar_kernel::Result<Vec<_>>>()
        })
        .unwrap();
    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, Clock::manual(testkit::START), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    testkit::eventually("the reclaimed approval jobs to finish", || {
        jobs.iter().all(|id| owner.read(|db| job::get(db, id)).unwrap().state == JobState::Done)
    })
    .await;

    for previous in approvals {
        let saved = owner.read(|db| approval::get(db, &previous.id)).unwrap();
        assert_eq!(saved.state, ApprovalState::Done);
        assert_eq!(saved.result, previous.result);
    }
    let visible = call(&owner, "objects.query", json!({"type":"customer","include_archived":true})).await;
    assert_eq!(visible["total"], 0, "{visible}");
    for id in [billed.clone(), erased] {
        let error = owner.call("objects.get", json!({"id":id})).await.unwrap_err();
        assert_eq!(error.code, Code::NotFound);
    }
    let kept = call(&owner, "objects.get", json!({"id":invoice["id"]})).await;
    assert_eq!(kept["fields"]["customer"], billed);
    assert_eq!(kept["fields"]["number"], invoice["fields"]["number"]);
    k.shutdown().await;
}
