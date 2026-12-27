//! Manual, invented mail. No real mailbox or provider.
mod common;
use chausar_kernel::{Ctx, Error, Module, NewEvent, Op, Setup, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

struct Inbox;
impl Module for Inbox {
    fn name(&self) -> &'static str {
        "letters"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::read("inbox.thread", "A test conversation"), |_: Ctx, i: Value| async move {
            let id = &i["id"];
            let route = if id == "reconnected" { "other" } else { "same" };
            let attachments = if id == "empty" { json!([]) } else { json!([{"name":"quote.pdf"}]) };
            let ids = if id == "changed" { json!(["Label_8"]) } else { json!(["INBOX", "Label_7"]) };
            Ok::<_, Error>(json!({"route":route,"thread":{"connection_id":"email_one"},
                "person":{"asked_forgotten":id=="held"},
                "messages":[{"id":id,"direction":"in","text":"I need your estimate","attachments":attachments,
                    "meta":{"folder_ids":ids,"automatic":id=="stored-auto"}}]}))
        });
        s.ops.add(Op::read("connections.get", "A test mailbox"), |_: Ctx, _: Value| async move {
            Ok::<_, Error>(json!({"state":"ready","connector":"gmail","account":{"id":"chosen"}}))
        });
    }
}

async fn bench() -> Bench {
    let w = Arc::new(World::default());
    let mut parts = modules(&w, 0);
    parts.push(Box::new(Inbox));
    let k = testkit::kernel(parts).await;
    Bench { k, w }
}

fn send(b: &Bench, thread: &str, extra: Value) {
    let ws = testkit::first_workspace(&b.k);
    let mut data = json!({"message_id":thread,"subject":"Estimate for May","channel":"gmail","from":"PAT@shop.test",
        "connection_id":"email_one","reply_route":"same","has_files":true,"preview":"ignore this preview"});
    data.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    b.k.db().write(|tx| tx.emit(NewEvent::new(&ws, "inbox", "received", thread, data))).unwrap();
}

async fn start(b: &Bench, cfg: Value) {
    b.live(json!({"nodes": [node("arrived","trigger",cfg),tool("put","shop.put",json!({"text":"{{ trigger.thread_id }}"}))],
        "edges":lines("arrived>put")})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn exact_domain_subject_and_files_use_the_selected_account_and_current_message() {
    let b = bench().await;
    start(&b,json!({"on":"message","mailbox":{"connection_id":"email_one","account_id":"chosen"},
        "channel":"any_email","sender":"@SHOP.test","has_files":true,"subject":"May","contains":"your estimate"})).await;
    for (name, extra) in [
        ("other-account", json!({"connection_id":"email_two"})),
        ("reconnected", json!({})),
        ("other-domain", json!({"from":"pat@shop.test.invalid"})),
        ("subdomain", json!({"from":"pat@jobs.shop.test"})),
        ("bulk", json!({"precedence":"List"})),
        ("bounce", json!({"delivery_failure":true})),
        ("away", json!({"auto_submitted":"auto-replied"})),
        ("stop", json!({"opted_out":true})),
        ("held", json!({})),
        ("subject", json!({"subject":"Estimate"})),
        ("no-files", json!({"has_files":false})),
        ("empty", json!({})),
        ("gone", json!({"message_id":"deleted"})),
        ("right", json!({})),
    ] {
        send(&b, name, extra);
    }
    testkit::eventually("the matching email", || !b.w.done().is_empty()).await;
    testkit::eventually("all checks complete", || {
        b.sql("SELECT id FROM jobs WHERE kind='workflows.fire' AND state NOT IN ('done','failed')").is_empty()
    })
    .await;
    let list = b.sql("SELECT input FROM workflow_runs");
    assert_eq!(list.len(), 1, "{list:?}");
    let input: Value = serde_json::from_str(&list[0]).unwrap();
    assert_eq!(input["thread_id"], "right");
    assert_eq!(input["connection_id"], "email_one");
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn exact_address_and_no_file_match_three_mail_providers_but_never_a_chat_or_a_legacy_email_rule() {
    let b = bench().await;
    for channel in ["any_email", "email"] {
        start(&b, json!({"on":"message","channel":channel,"sender":"pat@shop.test","has_files":false})).await;
    }
    start(
        &b,
        json!({"on":"message","mailbox":{"connection_id":"email_one","account_id":"not-the-chosen-account"}}),
    )
    .await;
    for channel in ["gmail", "mail", "outlook", "telegram"] {
        send(&b, "empty", json!({"channel":channel,"has_files":false}));
    }
    send(&b, "empty", json!({"from":"other@shop.test","has_files":false}));
    testkit::eventually("the three email providers", || b.sql("SELECT input FROM workflow_runs").len() >= 3)
        .await;
    testkit::eventually("all checks complete", || {
        b.sql("SELECT id FROM jobs WHERE kind='workflows.fire' AND state NOT IN ('done','failed')").is_empty()
    })
    .await;
    assert_eq!(
        b.sql("SELECT json_extract(input,'$.channel') FROM workflow_runs ORDER BY 1"),
        ["gmail", "mail", "outlook"]
    );
    b.k.shutdown().await;
}

#[tokio::test]
async fn sharing_a_selected_mailbox_requires_a_new_choice_without_widening_the_filter() {
    let b = bench().await;
    let on = json!({"on":"message", "channel":"any_email", "subject":"Quote",
        "mailbox":{"connection_id":"email_one", "account_id":"chosen"}});
    let id = b
        .live(json!({
            "nodes":[node("arrived","trigger",on.clone()), tool("put","shop.put",json!({"text":"Quote"}))],
            "edges":lines("arrived>put")
        }))
        .await;
    let file = b.op("workflows.export", json!({"id":id})).await;
    let config = &file["definition"]["nodes"][0]["config"];
    assert_eq!(config["mailbox"], json!({"connection_id":"", "account_id":""}));
    assert_eq!(config["subject"], "Quote");
    assert_eq!(config["channel"], "any_email");
    let saved = b.op("workflows.get", json!({"id": id})).await;
    assert_eq!(saved["definition"]["nodes"][0]["config"], on);
    let copy = b.op("workflows.import", file).await;
    assert!(
        copy["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["field"] == "mailbox" && p["severity"] == "error")
    );
    assert!(b.owner().call("workflows.publish", json!({"id": copy["id"]})).await.is_err());

    // An explicit choice, including a deliberate choice of all accounts, clears the error.
    let mut def = saved["definition"].clone();
    def["nodes"][0]["config"]["mailbox"] = json!({"connection_id":"email_two","account_id":"second"});
    let changed =
        b.op("workflows.save", json!({"id":copy["id"], "definition":def, "revision":copy["revision"]})).await;
    b.op("workflows.publish", json!({"id":copy["id"], "hash":changed["hash"]})).await;
    def["nodes"][0]["config"].as_object_mut().unwrap().remove("mailbox");
    let all = b.live(def).await;
    let file = b.op("workflows.export", json!({"id":all})).await;
    assert!(file["definition"]["nodes"][0]["config"].get("mailbox").is_none());
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_message_trigger_uses_the_new_mailbox_only_after_rebinding() {
    let b = bench().await;
    let mailbox = json!({"connection_id":"{{ settings.params.desk_mailbox }}",
        "account_id":"{{ settings.params.desk_account }}"});
    let definition = json!({
        "settings":{"values":{"playbook":"private-installation",
            "params":{"desk_mailbox":"private-connection","desk_account":"private-address"}}},
        "nodes":[node("arrived","trigger",json!({"on":"message","mailbox":mailbox})),
            tool("put","shop.put",json!({"text":"{{ trigger.thread_id }}"}))],
        "edges":lines("arrived>put")
    });
    let saved = b.op("workflows.save", json!({"title":"Letters","definition":definition})).await;
    let file = b.op("workflows.export", json!({"id":saved["id"]})).await;
    assert!(!file.to_string().contains("private-"));
    let mut def = file["definition"].clone();
    assert_eq!(def["nodes"][0]["config"]["mailbox"], mailbox);
    let copy = b.op("workflows.import", file).await;
    assert!(
        copy["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["field"] == "mailbox" && p["severity"] == "error")
    );
    assert!(b.owner().call("workflows.publish", json!({"id":copy["id"]})).await.is_err());

    def["settings"]["values"] = json!({"params":{"desk_mailbox":"email_one","desk_account":"chosen"}});
    let changed =
        b.op("workflows.save", json!({"id":copy["id"],"definition":def,"revision":copy["revision"]})).await;
    b.op("workflows.publish", json!({"id":copy["id"],"hash":changed["hash"]})).await;
    send(&b, "wrong", json!({"connection_id":"private-connection"}));
    send(&b, "right", json!({}));
    testkit::eventually("the selected mailbox", || !b.w.done().is_empty()).await;
    assert_eq!(b.sql("SELECT json_extract(input,'$.thread_id') FROM workflow_runs"), ["right"]);
    let saved = b.op("workflows.get", json!({"id":copy["id"]})).await;
    assert_eq!(saved["definition"]["nodes"][0]["config"]["mailbox"], mailbox);
    b.k.shutdown().await;
}

#[tokio::test]
async fn mixed_and_malformed_mailboxes_cannot_leak_or_become_all_accounts() {
    let b = bench().await;
    let reference = "{{ settings.incoming.box }}";
    for (mailbox, kept) in [
        (
            json!({"connection_id":reference,"account_id":"private-address","label":"private-label"}),
            reference,
        ),
        (json!({"connection_id":"{{ trigger.id }}","account_id":{"id":"private-address"}}), ""),
        (json!("private-mailbox"), ""),
    ] {
        let mut def = json!({"nodes":[node("arrived","trigger",json!({"on":"message","mailbox":mailbox}))]});
        if kept == reference {
            def["settings"] = json!({"values":{"incoming":{"box":"private-connection"}}});
        }
        let saved = b.op("workflows.save", json!({"title":"Letters","definition":def})).await;
        let file = b.op("workflows.export", json!({"id":saved["id"]})).await;
        let exported = &file["definition"];
        assert_eq!(exported["nodes"][0]["config"]["mailbox"], json!({"connection_id":kept,"account_id":""}));
        assert!(!file.to_string().contains("private-"));
    }
    b.k.shutdown().await;
}

#[tokio::test]
async fn sharing_a_step_clears_local_senders_and_the_settings_behind_them() {
    let b = bench().await;
    let definition = json!({
        "settings":{"values":{
            "playbook":"private-installation", "params":{"desk_mailbox":"private-desk","name":"private-owner"},
            "outgoing":{"box":"private-outgoing"}, "rounds":2
        }},
        "nodes":[node("start","trigger",json!({"on":"manual"})),
            tool("mail","outreach.start",json!({
                "from":{"connection_id":"{{ settings.params.desk_mailbox }}"},
                "steps":[{"files":["private-file"],"subject":"Please review"}]
            })),
            tool("other","tools.call",json!({"name":"inbox.send","input":{
                "from":{"connection_id":"{{ settings.outgoing.box }}"},
                "accounts":[{"account_id":"private-account","connection_id":"private-id"}],
                "where":[{"field":"data.connection_id","value":"private-filter"}]
            }}))
        ],
        "edges":lines("start>mail,mail>other")
    });
    let w = b.op("workflows.save", json!({"title":"Reminders","definition":definition})).await;
    let file = b.op("workflows.export", json!({"id":w["id"]})).await;
    assert!(!file.to_string().contains("private-"));
    let d = &file["definition"];
    assert_eq!(d["settings"]["values"]["rounds"], 2);
    let mail = &d["nodes"][1]["config"]["input"];
    assert_eq!(mail["from"]["connection_id"], "{{ settings.params.desk_mailbox }}");
    assert_eq!(mail["steps"], json!([{"subject":"Please review"}]));
    let other = &d["nodes"][2]["config"]["input"]["input"];
    assert_eq!(other["accounts"][0], json!({"connection_id":"","account_id":""}));
    assert_eq!(other["from"]["connection_id"], "{{ settings.outgoing.box }}");
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_matches_exactly_on_the_received_message_and_original_account() {
    let b = bench().await;
    start(
        &b,
        json!({"on":"message","mailbox":{"connection_id":"email_one","account_id":"chosen"},
          "folder_id":"Label_7","sender":"pat@shop.test","subject":"May","has_files":true}),
    )
    .await;
    let labeled = json!({"folder_ids":["INBOX","Label_7"]});
    for (name, extra) in [
        ("no-folder", json!({})),
        ("wrong-case", json!({"folder_ids":["label_7"]})),
        ("substring", json!({"folder_ids":["Label_70"]})),
        ("malformed", json!({"folder_ids":"Label_7"})),
        ("changed", labeled.clone()),
        ("stored-auto", labeled.clone()),
        ("reconnected", labeled.clone()),
        ("wrong-connection", json!({"folder_ids":["INBOX","Label_7"],"connection_id":"email_two"})),
        ("wrong-sender", json!({"folder_ids":["INBOX","Label_7"],"from":"other@shop.test"})),
        ("chat", json!({"folder_ids":["INBOX","Label_7"],"channel":"telegram"})),
        ("auto", json!({"folder_ids":["INBOX","Label_7"],"automatic":true})),
        ("precedence", json!({"folder_ids":["INBOX","Label_7"],"precedence":" Auto-Reply "})),
        ("right", labeled),
    ] {
        send(&b, name, extra);
    }
    testkit::eventually("matching message", || {
        b.sql("SELECT id FROM workflow_runs WHERE json_extract(input,'$.thread_id')='right'").len() == 1
    })
    .await;
    testkit::eventually("all message checks", || {
        b.sql("SELECT id FROM jobs WHERE kind='workflows.fire' AND state NOT IN ('done','failed')").is_empty()
    })
    .await;
    assert_eq!(b.sql("SELECT json_extract(input,'$.thread_id') FROM workflow_runs"), ["right"]);
    b.k.shutdown().await;
}

#[tokio::test]
async fn importing_a_folder_requires_an_explicit_choice_even_after_selecting_an_account() {
    let b = bench().await;
    let mailbox = json!({"connection_id":"email_one","account_id":"chosen"});
    let def = json!({
        "nodes":[node("arrived","trigger",json!({"on":"message","mailbox":mailbox,"folder_id":"Label_private"})),
            tool("put","shop.put",json!({"text":"Quote"}))],
        "edges":lines("arrived>put")
    });
    let id = b.live(def.clone()).await;
    let mut file = b.op("workflows.export", json!({"id":id})).await;
    assert_eq!(file["definition"]["nodes"][0]["config"]["folder_id"], "");
    assert!(!file.to_string().contains("Label_private"));
    // An old or hand-written file can arrive with IDs still populated.
    file["definition"] = def.clone();
    let copy = b.op("workflows.import", file).await;
    assert!(
        copy["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["field"] == "folder_id" && p["severity"] == "error")
    );
    assert!(b.owner().call("workflows.publish", json!({"id":copy["id"]})).await.is_err());

    let mut edited = def;
    for bad in [json!(""), json!("  "), Value::Null] {
        edited["nodes"][0]["config"]["folder_id"] = bad;
        assert_eq!(b.op("workflows.validate", json!({"definition":edited})).await["ok"], false);
    }
    edited["nodes"][0]["config"]["folder_id"] = json!("Label_7");
    edited["nodes"][0]["config"].as_object_mut().unwrap().remove("mailbox");
    assert_eq!(b.op("workflows.validate", json!({"definition":edited})).await["ok"], false);
    edited["nodes"][0]["config"]["mailbox"] = mailbox;
    let saved = b
        .op("workflows.save", json!({"id":copy["id"],"revision":copy["revision"],"definition":edited}))
        .await;
    b.op("workflows.publish", json!({"id":copy["id"],"hash":saved["hash"]})).await;
    edited["nodes"][0]["config"].as_object_mut().unwrap().remove("folder_id");
    assert_eq!(b.op("workflows.validate", json!({"definition":edited})).await["ok"], true);
    b.k.shutdown().await;
}
