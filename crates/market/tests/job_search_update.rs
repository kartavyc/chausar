//! An active pre-bind installation can have both a pending approval and a queued reply.

use chausar_kernel::policy::Autonomy;
use chausar_kernel::{Actor, Code, Ctx, Reach, testkit};
use chausar_market::{Modules, load, scratch_engine};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

const FEE: &str = "Our help costs 3,000 rupees once.";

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
                    {"id":"start","title":"start","kind":"trigger","config":{"on":"manual"}},
                    {"id":"note","title":"note","kind":"tool","config":{"tool":"objects.update","input":{
                        "id":"{{ trigger.record }}","fields":{"asked":"fee"}
                    }}},
                    {"id":"customer","title":"customer","kind":"tool","config":{"tool":"objects.create","input":{
                        "type":"customer","fields":{"name":"Legacy candidate","email":"reply@desk.example"}
                    }}},
                    {"id":"fee_yes","title":"fee_yes","kind":"tool","config":{"tool":"objects.update","input":{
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
                "inputs":[{"id":"record","label":"Candidate file","kind":"text","required":true},
                          {"id":"email","label":"Email address","kind":"text","required":true}],
                "nodes":[{"id":"start","title":"start","kind":"trigger","config":{"on":"manual"}},
                    {"id":"say","title":"say","kind":"tool","config":{"tool":"careers.terms_say","input":{"term":"price"}}},
                    {"id":"fee_send","title":"fee_send","kind":"tool","config":{"tool":"outreach.start","input":{
                        "recipient":{"channel":"email","address":"{{ trigger.email }}"},
                        "from":{"connection_id":"{{ settings.params.desk_mailbox }}"},
                        "purpose":"service","approval":"each",
                        "about":{"type":"js_client","id":"{{ trigger.record }}"},
                        "basis":{"type":"js_client","id":"{{ trigger.record }}"},
                        "steps":[{"subject":"About our fee","text":"{{ nodes.say.output.text }}"}]
                    }}},
                    {"id":"asked","title":"asked","kind":"tool","config":{"tool":"objects.update","input":{
                        "id":"{{ trigger.record }}","fields":{"asked":"fee",
                            "asked_on":"{{ now | date('%Y-%m-%d') }}","asked_about":"",
                            "fee_words":"{{ nodes.say.output.text }}"}
                    }}}
                ],
                "edges":[{"from":"start","to":"say"},{"from":"say","to":"fee_send"},
                         {"from":"fee_send","to":"asked"}]
            }
        })
        .to_string(),
    );
    files
}

async fn client(c: &Ctx, name: &str) -> Value {
    let email = format!("{}@desk.example", name.to_ascii_lowercase().replace(' ', "."));
    let candidate =
        call(c, "careers.candidate_create", json!({"name":name,"email":email,"is_test":true})).await;
    let record = call(
        c,
        "objects.create",
        json!({"type":"js_client","fields":{
            "name":name,"candidate":candidate["id"],"ref":candidate["ref"],
            "email":email,"service_email_confirmed":true
        }}),
    )
    .await;
    // These desk cases have already finished profile and papers.
    c.write(|tx| {
        tx.execute("UPDATE objects SET state='active' WHERE id=?", [record["id"].as_str().unwrap()])?;
        Ok(())
    })
    .unwrap();
    record["id"].clone()
}

async fn finished(c: &Ctx, run: &Value) {
    testkit::eventually("the fee workflow has finished", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT state FROM workflow_runs WHERE id=?",
                [run["id"].as_str().unwrap()],
                |r| r.get::<_, String>(0),
            )?)
        })
        .unwrap()
            == "done"
    })
    .await;
}

async fn legacy_draft(c: &Ctx, workflow: &Value, record: &Value) -> Value {
    let about = json!({"type":"js_client","id":record});
    let client = call(c, "objects.get", json!({"id":record})).await;
    let email = &client["fields"]["email"];
    let input = json!({
        "recipient":{"channel":"email","address":email},
        "from":{"connection_id":"con_desk"},
        "purpose":"service","approval":"each","about":about,"basis":about,
        "steps":[{"subject":"About our fee","text":FEE}]
    });
    // The current send guard refuses this obsolete format. Seed the historical draft and its
    // saved send step, then let the real workflow write the old question and its history.
    let draft = call(c, "outreach.start", input.clone()).await;
    let run = call(
        c,
        "workflows.run",
        json!({"id":workflow,"input":{"record":record,"email":email},
            "pins":{"say":{"is_set":true,"text":FEE},"fee_send":draft}
        }),
    )
    .await;
    finished(c, &run).await;
    c.write(|tx| {
        tx.execute(
            "UPDATE outreach_sequences SET created_by=? WHERE id=?",
            rusqlite::params![format!("workflow:{}", workflow.as_str().unwrap()), draft["id"].as_str()],
        )?;
        tx.execute(
            "UPDATE workflow_steps SET pinned=0, input=? WHERE run_id=? AND node_id='fee_send'",
            rusqlite::params![json!({"tool":"outreach.start","input":input}).to_string(), run["id"].as_str()],
        )?;
        Ok(())
    })
    .unwrap();
    draft["id"].clone()
}

async fn prepared_fee(c: &Ctx, workflow: &Value, record: &Value) -> Value {
    let run = call(c, "workflows.run", json!({"id":workflow,"input":{"client_id":record}})).await;
    finished(c, &run).await;
    let client = call(c, "objects.get", json!({"id":record})).await;
    let fields = &client["fields"];
    assert_eq!(fields["asked"], "fee");
    assert!(fields["asked_sequence"].is_string());
    let draft = call(c, "outreach.get", json!({"id":fields["asked_sequence"]})).await;
    assert_eq!(draft["steps"][0]["state"], "draft");
    assert_eq!(fields["asked_message_version"], draft["steps"][0]["fingerprint"]);
    draft["id"].clone()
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
        "form_link":"https://desk.example/join","payment_details":"Practice Desk account","accounts_kept_years":"8",
        "service_fee":"3000"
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
    let record = &client(&c, "Waiting client").await;
    let draft = legacy_draft(&c, &fee_letter, record).await;
    let waiting = call(&c, "objects.get", json!({"id":record})).await;
    assert_eq!(waiting["fields"]["asked"], "fee");
    assert!(waiting["fields"]["asked_on"].is_string());
    let replaced = &client(&c, "Fee question replaced by hand").await;
    let replaced_draft = legacy_draft(&c, &fee_letter, replaced).await;
    call(&c, "objects.update", json!({"id":replaced,"fields":{"asked":"nothing"}})).await;
    let replacement = call(&c, "objects.update", json!({"id":replaced,"fields":{"asked":"fee"}})).await;
    let unrelated = &client(&c, "Waiting for a profile").await;
    let unrelated_draft = legacy_draft(&c, &fee_letter, unrelated).await;
    let unrelated_client = call(&c, "objects.get", json!({"id":unrelated})).await;
    let profile = call(
        &c,
        "outreach.start",
        json!({
            "recipient":{"channel":"email","address":unrelated_client["fields"]["email"]},
            "from":{"connection_id":"con_desk"},"purpose":"reply","approval":"each",
            "about":{"type":"js_client","id":unrelated},"basis":{"type":"js_client","id":unrelated},
            "steps":[{"subject":"Your profile","text":"Is this how you would describe your work?"}]
        }),
    )
    .await;
    let other_question = json!({"asked":"profile","asked_on":"2026-12-16","asked_about":"another-question",
        "asked_version":"profile-v2","asked_sequence":profile["id"],
        "asked_message_version":profile["steps"][0]["fingerprint"]});
    call(&c, "objects.update", json!({"id":unrelated,"fields":other_question})).await;
    let sent = &client(&c, "Already sent").await;
    let sent_letter = legacy_draft(&c, &fee_letter, sent).await;
    c.write(|tx| {
        tx.execute(
            "UPDATE outreach_steps SET state='approved' WHERE sequence_id=?",
            [unrelated_draft.as_str()],
        )?;
        tx.execute(
            "UPDATE outreach_steps SET state='sent', sending_at=?2, sent_at=?2 WHERE sequence_id=?1",
            rusqlite::params![sent_letter.as_str(), tx.now],
        )?;
        tx.execute("UPDATE outreach_sequences SET state='finished' WHERE id=?", [sent_letter.as_str()])?;
        Ok(())
    })
    .unwrap();
    let before_sent = call(&c, "objects.get", json!({"id":sent})).await;
    let new_record = &client(&c, "Current fee draft").await;
    call(
        &c,
        "careers.terms_set",
        json!({"term":"price","value":{"minor":300000,"currency":"INR"},
        "sentence":FEE}),
    )
    .await;
    let mut supported: Value = serde_json::from_str(&current["workflows/say-the-fee.json"]).unwrap();
    let definition = &mut supported["definition"];
    let old_flow = call(&c, "workflows.get", json!({"id":fee_letter})).await;
    definition["settings"] = old_flow["definition"]["settings"].clone();
    let saved = call(
        &c,
        "workflows.save",
        json!({"id":fee_letter,"title":"Our desk's fee letter",
        "definition":definition}),
    )
    .await;
    call(&c, "workflows.publish", json!({"id":fee_letter,"version":saved["version"],"hash":saved["hash"]}))
        .await;
    let new_draft = prepared_fee(&c, &fee_letter, new_record).await;
    let before_new = call(&c, "objects.get", json!({"id":new_record})).await;
    let may_ask = json!({"installation":installation,"check":"may_ask","record":record});
    assert_eq!(call(&c, "playbooks.run_check", may_ask.clone()).await["pass"], false);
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

    let review =
        call(&c, "playbooks.update", json!({"installation":installation,"path":path,"dry_run":true})).await;
    assert_eq!(review["outcome"], "would_update", "{review}");
    assert_eq!(review["to_version"], "1.0.1");
    assert!(review["grant_changes"].to_string().contains("pending questions"));
    assert_eq!(call(&c, "approvals.get", json!({"id":approval})).await["state"], "pending");
    assert_eq!(call(&c, "outreach.get", json!({"id":draft})).await["steps"][0]["state"], "draft");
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
    for id in [&draft, &unrelated_draft, &replaced_draft] {
        assert_eq!(call(&c, "outreach.get", json!({"id":id})).await["steps"][0]["state"], "cancelled");
    }
    let cleared = call(&c, "objects.get", json!({"id":record})).await;
    assert_eq!(cleared["fields"]["asked"], "nothing");
    assert!(cleared["fields"]["asked_on"].is_null());
    assert_eq!(call(&c, "objects.get", json!({"id":replaced})).await["fields"], replacement["fields"]);
    let other = call(&c, "objects.get", json!({"id":unrelated})).await;
    for (key, value) in other_question.as_object().unwrap() {
        assert_eq!(&other["fields"][key], value, "{key}");
    }
    assert_eq!(call(&c, "outreach.get", json!({"id":profile["id"]})).await["steps"][0]["state"], "draft");
    assert_eq!(call(&c, "outreach.get", json!({"id":sent_letter})).await["steps"][0]["state"], "sent");
    assert_eq!(call(&c, "objects.get", json!({"id":sent})).await["fields"], before_sent["fields"]);
    assert_eq!(call(&c, "outreach.get", json!({"id":new_draft})).await["steps"][0]["state"], "draft");
    assert_eq!(call(&c, "objects.get", json!({"id":new_record})).await["fields"], before_new["fields"]);
    let rewritten = call(&c, "workflows.get", json!({"id":replies})).await;
    assert_eq!(rewritten["state"], "paused");
    assert!(rewritten["definition"].to_string().contains("playbooks.job_search_fee_bind"));
    assert_eq!(call(&c, "workflows.get", json!({"id":fee_letter})).await["title"], "Our desk's fee letter");
    let unchanged = call(&c, "objects.get", json!({"id":agreed["id"]})).await;
    assert_eq!(unchanged["fields"]["customer"], buyer["id"]);
    assert_eq!(unchanged["fields"]["fee_agreed_on"], "2026-12-20");
    assert!(cleared["fields"]["customer"].is_null());
    assert_eq!(call(&c, "playbooks.run_check", may_ask).await["pass"], true);
    assert_ne!(prepared_fee(&c, &fee_letter, record).await, draft);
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
