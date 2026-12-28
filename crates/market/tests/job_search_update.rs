//! An active pre-bind installation can have both a pending approval and a queued reply.

use chausar_kernel::policy::Autonomy;
use chausar_kernel::{Actor, Code, Ctx, Reach, testkit};
use chausar_market::{Modules, load, scratch_engine};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

async fn call(c: &Ctx, tool: &str, input: Value) -> Value {
    c.call(tool, input).await.unwrap_or_else(|err| panic!("{tool}: {err:?}"))
}

fn item(installed: &Value, key: &str) -> Value {
    installed["items"].as_array().unwrap().iter().find(|part| part["key"] == key).unwrap()["id"].clone()
}

fn prior(current: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut files = current.clone();
    let manifest = files.get_mut("playbook.yaml").unwrap();
    *manifest = manifest.replacen("version: 1.0.1", "version: 1.0.0", 1);
    let types = files.get_mut("objects.yaml").unwrap();
    *types = types.lines().filter(|line| !line.contains("name: fee_charge,")).collect::<Vec<_>>().join("\n");
    // Keep the previous split write, with one earlier approval so that a second reply queues.
    files.insert(
        "workflows/client-replies.json".into(),
        json!({
            "id": "client-replies", "title": "Read what a candidate writes",
            "definition": {
                "settings": {"max_running": 1},
                "inputs": [{"id":"record","label":"Candidate file","kind":"text","required":true}],
                "nodes": [
                    {"id":"start","kind":"trigger","config":{"on":"manual"}},
                    {"id":"note","kind":"tool","config":{"tool":"objects.update","input":{
                        "id":"{{ trigger.record }}","fields":{"asked":"fee"}
                    }}},
                    {"id":"customer","kind":"tool","config":{"tool":"objects.create","input":{
                        "type":"customer","fields":{"name":"Legacy candidate","email":"reply@desk.example"}
                    }}},
                    {"id":"fee_yes","kind":"tool","config":{"tool":"objects.update","input":{
                        "id":"{{ trigger.record }}","fields":{
                            "fee_agreed_on":"2026-12-23","customer":"{{ nodes.customer.output.id }}"
                        }
                    }}}
                ],
                "edges":[{"from":"start","to":"note"},{"from":"note","to":"customer"},
                         {"from":"customer","to":"fee_yes"}]
            }
        })
        .to_string(),
    );
    files.insert(
        "workflows/say-the-fee.json".into(),
        json!({
            "id":"say-the-fee","title":"Tell a candidate the fee",
            "definition":{
                "inputs":[{"id":"record","label":"Candidate file","kind":"text","required":true}],
                "nodes":[{"id":"start","kind":"trigger","config":{"on":"manual"}},
                    {"id":"say","kind":"tool","config":{"tool":"careers.terms_say","input":{"term":"price"}}},
                    {"id":"fee_send","kind":"tool","config":{"tool":"outreach.start","input":{
                        "recipient":{"channel":"email","address":"reply@desk.example"},
                        "from":{"connection_id":"{{ settings.params.desk_mailbox }}"},
                        "purpose":"service","approval":"each",
                        "about":{"type":"js_client","id":"{{ trigger.record }}"},
                        "basis":{"type":"js_client","id":"{{ trigger.record }}"},
                        "steps":[{"subject":"About our fee","text":"{{ nodes.say.output.text }}"}]
                    }}}],
                "edges":[{"from":"start","to":"say"},{"from":"say","to":"fee_send"}]
            }
        })
        .to_string(),
    );
    files
}

#[tokio::test(flavor = "multi_thread")]
async fn reviewed_update_retires_legacy_replies_and_keeps_owner_edits() {
    let modules: Modules = Arc::new(chausar_engine::modules);
    let (k, home) = scratch_engine(&modules).await;
    let c = testkit::owner(&k);
    call(&c, "sandbox.connect", json!({"ids": ["con_desk"]})).await;
    let current =
        load::read_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../playbooks/job-search-service"))
            .unwrap();
    let old = prior(&current);
    let answers = json!({
        "business_name":"Practice Desk","owner_name":"Mira Example","city":"Pune","desk_mailbox":"con_desk",
        "form_link":"https://desk.example/join","payment_details":"Practice Desk account","accounts_kept_years":"8"
    });
    let plan = call(&c, "playbooks.preview", json!({"files": old, "answers": answers})).await;
    let installed = call(
        &c,
        "playbooks.install",
        json!({"files":old,"answers":answers,"fingerprint":plan["fingerprint"]}),
    )
    .await;
    assert_eq!(installed["version"], "1.0.0");
    let installation = &installed["installation"];
    let replies = item(&installed, "workflow:client-replies");
    let fee_letter = item(&installed, "workflow:say-the-fee");
    let active = call(&c, "playbooks.activate", json!({"installation":installation})).await;
    assert_eq!(active["state"], "active");
    let catalogue =
        call(&c, "market.get", json!({"kind":"playbook","id":"job-search-service","source":"chausar"})).await;
    assert_eq!(&catalogue["installed"]["installation"], installation);
    assert_eq!(catalogue["update"], "1.0.1");
    let path = &catalogue["about"]["path"];

    let buyer =
        call(&c, "objects.create", json!({"type":"customer","fields":{"name":"Existing buyer"}})).await;
    let agreed = call(
        &c,
        "objects.create",
        json!({"type":"js_client","fields":{
            "name":"Existing agreement","fee_agreed_on":"2026-12-20","customer":buyer["id"]
        }}),
    )
    .await;
    let candidate = call(
        &c,
        "careers.candidate_create",
        json!({
            "name":"Waiting client","email":"reply@desk.example","is_test":true
        }),
    )
    .await;
    let waiting = call(
        &c,
        "objects.create",
        json!({"type":"js_client","fields":{
            "name":"Waiting client","candidate":candidate["id"],"ref":candidate["ref"],
            "email":"reply@desk.example","service_email_confirmed":true
        }}),
    )
    .await;
    let record = &waiting["id"];
    // Make an unsent draft using the sandbox and give it the saved provenance of a completed old
    // run. This represents a draft from before the new sending guard without sending any email.
    let draft = call(&c, "outreach.start", json!({
        "recipient":{"channel":"email","address":"reply@desk.example"},
        "from":{"connection_id":"con_desk"},
        "purpose":"service","approval":"each",
        "about":{"type":"js_client","id":record},"basis":{"type":"js_client","id":record},
        "steps":[{"subject":"About our fee","text":"The service fee is three thousand rupees. Do you agree?"}]
    })).await;
    let quote_run = call(
        &c,
        "workflows.run",
        json!({"id":fee_letter,"input":{"record":record},
            "pins":{"say":{"is_set":true,"text":"The service fee is three thousand rupees."},"fee_send":draft}
        }),
    )
    .await;
    testkit::eventually("the legacy draft has a saved workflow result", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT state='done' FROM workflow_runs WHERE id=?",
                [quote_run["id"].as_str().unwrap()],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap()
    })
    .await;
    c.write(|tx| {
        tx.execute(
            "UPDATE outreach_sequences SET created_by=? WHERE id=?",
            rusqlite::params![format!("workflow:{}", fee_letter.as_str().unwrap()), draft["id"].as_str()],
        )?;
        Ok(())
    })
    .unwrap();
    call(
        &c,
        "permissions.save",
        json!({"policy":{"title":"Review the first reply",
        "rule":"ask","scope":{"tools":["objects.update"],"workflow_ids":[replies]}}}),
    )
    .await;
    let first = call(&c, "workflows.run", json!({"id":replies,"input":{"record":record}})).await;
    testkit::eventually("the old reply waits for a decision", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM workflow_steps WHERE run_id=? AND state='waiting'
                   AND wait_kind='approval')",
                [first["id"].as_str().unwrap()],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap()
    })
    .await;
    let approval = call(&c, "approvals.list", json!({}))
        .await
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["actor"]["run_id"] == first["id"] && a["state"] == "pending")
        .unwrap()["id"]
        .clone();
    let second = call(&c, "workflows.run", json!({"id":replies,"input":{"record":record}})).await;
    assert_eq!(second["state"], "queued", "{second}");

    let legacy_buyer = k.ctx(
        Actor::Workflow {
            workflow_id: replies.as_str().unwrap().into(),
            run_id: first["id"].as_str().unwrap().into(),
            step: Some("customer".into()),
            reach: None,
        },
        c.workspace().ok(),
    );
    let error = legacy_buyer
        .call("objects.create", json!({"type":"customer","fields":{"name":"Old buyer"}}))
        .await
        .unwrap_err();
    assert_eq!(error.code, Code::Denied);

    call(&c, "workflows.save", json!({"id":fee_letter,"title":"Our desk's fee letter"})).await;
    let review =
        call(&c, "playbooks.update", json!({"installation":installation,"path":path,"dry_run":true})).await;
    assert_eq!(review["outcome"], "would_update", "{review}");
    assert_eq!(review["to_version"], "1.0.1");
    assert!(review["grant_changes"].to_string().contains("pending questions"));
    assert_eq!(call(&c, "approvals.get", json!({"id":approval})).await["state"], "pending");
    assert_eq!(call(&c, "outreach.get", json!({"id":draft["id"]})).await["steps"][0]["state"], "draft");
    let wrong = c
        .call(
            "playbooks.update",
            json!({"installation":installation,"path":path,
        "fingerprint":"different-review"}),
        )
        .await
        .unwrap_err();
    assert_eq!(wrong.code, Code::Conflict);
    let updated = call(
        &c,
        "playbooks.update",
        json!({"installation":installation,"path":path,
        "fingerprint":review["fingerprint"]}),
    )
    .await;
    assert_eq!(updated["outcome"], "updated", "{updated}");
    assert_eq!(updated["installation"]["state"], "active");
    for run in [first, second] {
        assert_eq!(call(&c, "workflows.run_get", json!({"id":run["id"]})).await["state"], "cancelled");
    }
    assert_eq!(call(&c, "approvals.get", json!({"id":approval})).await["state"], "withdrawn");
    assert_eq!(call(&c, "outreach.get", json!({"id":draft["id"]})).await["steps"][0]["state"], "cancelled");
    let rewritten = call(&c, "workflows.get", json!({"id":replies})).await;
    assert_eq!(rewritten["state"], "paused");
    assert!(rewritten["definition"].to_string().contains("playbooks.job_search_fee_bind"));
    assert_eq!(call(&c, "workflows.get", json!({"id":fee_letter})).await["title"], "Our desk's fee letter");
    let unchanged = call(&c, "objects.get", json!({"id":agreed["id"]})).await;
    assert_eq!(unchanged["fields"]["customer"], buyer["id"]);
    assert_eq!(unchanged["fields"]["fee_agreed_on"], "2026-12-20");
    assert!(call(&c, "objects.get", json!({"id":record})).await["fields"]["customer"].is_null());
    k.shutdown().await;
    std::fs::remove_dir_all(home).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_owner_authored_workflow_cannot_set_the_fee_directly() {
    let modules: Modules = Arc::new(chausar_engine::modules);
    let (k, home) = scratch_engine(&modules).await;
    let c = testkit::owner(&k);
    call(&c, "objects.type_save", json!({"name":"js_client","title":"Candidate file",
        "plural":"Candidate files","title_field":"name","fields":[
        {"key":"name","title":"Name","kind":"text"},{"key":"fee_agreed_on","title":"Agreed on","kind":"date"},
        {"key":"customer","title":"Billing customer","kind":"relation","to":["customer"]},
        {"key":"fee_charge","title":"Reviewed fee","kind":"text"}
    ]})).await;
    let buyer =
        call(&c, "objects.create", json!({"type":"customer","fields":{"name":"Billing customer"}})).await;
    let client = call(&c, "objects.create", json!({"type":"js_client","fields":{"name":"Candidate"}})).await;
    for autonomy in [
        None,
        Some(Autonomy::Suggest),
        Some(Autonomy::Prepare),
        Some(Autonomy::WithinLimits),
        Some(Autonomy::Autonomous),
    ] {
        let flow = k.ctx(
            Actor::Workflow {
                workflow_id: "wfl_edited".into(),
                run_id: "run_old".into(),
                step: Some("renamed".into()),
                reach: autonomy.map(|autonomy| Reach { autonomy, agents: vec![], tools: None, author: None }),
            },
            c.workspace().ok(),
        );
        for (tool, input) in [
            ("objects.update", json!({"id":client["id"],"fields":{"fee_agreed_on":"2026-12-23"}})),
            ("objects.update", json!({"id":client["id"],"fields":{"fee_charge":"unreviewed"}})),
            ("objects.link", json!({"from":client["id"],"rel":"customer","to":buyer["id"]})),
            (
                "objects.create",
                json!({"type":"js_client","fields":{"name":"Other","fee_agreed_on":"2026-12-23"}}),
            ),
        ] {
            let denied = flow.call(tool, input).await.unwrap_err();
            assert_eq!(denied.code, Code::Denied, "{tool}: {denied:?}");
            assert!(denied.message.contains("fee reply"), "{tool}: {denied:?}");
        }
    }
    let changed = call(
        &c,
        "objects.update",
        json!({"id":client["id"],
        "fields":{"fee_agreed_on":"2026-12-24","customer":buyer["id"]}}),
    )
    .await;
    assert_eq!(changed["fields"]["fee_agreed_on"], "2026-12-24");
    assert_eq!(changed["fields"]["customer"], buyer["id"]);
    k.shutdown().await;
    std::fs::remove_dir_all(home).unwrap();
}
