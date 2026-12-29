//! Real workflow, Inbox and approval operations with a mailbox that stays inside the test process.

use chausar_connect::{
    Conn, Connect, Connector, Identity, Inbound,
    adapters::{email, google::Gmail},
    connector::Batch,
    manifest::Manifest,
};
use chausar_kernel::{Actor, Clock, Code, Ctx, HOUR, Result, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

struct Mailbox {
    gmail: Gmail,
    arrivals: Mutex<Vec<Inbound>>,
    sent: Mutex<Vec<(String, Value)>>,
}

#[async_trait::async_trait]
impl Connector for Mailbox {
    fn manifest(&self) -> &Manifest {
        self.gmail.manifest()
    }

    async fn identify(&self, _: &Conn) -> Result<Identity> {
        unreachable!("the test installs both fictional accounts")
    }

    async fn poll(&self, c: &Conn, _: Option<Value>) -> Result<Option<Batch>> {
        if c.row.id != "con_desk" {
            return Ok(None);
        }
        Ok(Some(Batch {
            items: std::mem::take(&mut *self.arrivals.lock().unwrap()),
            cursor: Some(json!({"page": 1})),
            more: false,
        }))
    }

    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        assert_eq!(verb, "send");
        let send: email::Send = serde_json::from_value(input)?;
        let address = c.row.account.as_ref().unwrap().email.as_deref().unwrap();
        let raw = email::build(address, None, &send)?;
        let parsed = email::read(&raw, "sent".into(), None, "reader@shop.test").unwrap();
        assert_eq!(parsed.from, address);
        assert!(parsed.meta["automatic"] == true);
        let mut sent = self.sent.lock().unwrap();
        sent.push((
            c.row.id.clone(),
            json!({
                "to": send.to, "subject": parsed.subject, "text": send.text,
                "thread": send.thread, "reply": parsed.meta["in_reply_to"],
                "references": parsed.meta["references"], "auto": parsed.meta["auto_submitted"],
            }),
        ));
        Ok(
            json!({"id": format!("fixture-{}", sent.len()), "thread": send.thread.unwrap_or_else(|| "new-conversation".into())}),
        )
    }
}

fn letter(id: &str, subject: &str, headers: &str, at: i64) -> Inbound {
    let raw = format!(
        "From: Pat <pat@shop.test>\r\nSubject: {subject}\r\nMessage-ID: <{id}@shop.test>\r\n{headers}\r\nPlease check the quote.",
    );
    let mut letter = email::read(raw.as_bytes(), id.into(), Some("quotes".into()), "desk@shop.test").unwrap();
    letter.sent_at = at;
    letter.meta["folder_ids"] = json!(["INBOX"]);
    letter
}

fn count(c: &Ctx, sql: &str) -> i64 {
    c.read(|db| Ok(db.query_row(sql, [], |r| r.get(0))?)).unwrap()
}

async fn approve_next(c: &Ctx) -> Value {
    testkit::eventually("one email asks for approval", || {
        count(c, "SELECT count(*) FROM approvals WHERE tool='inbox.send' AND state='pending'") == 1
    })
    .await;
    let approvals = c.call("approvals.list", json!({})).await.unwrap();
    let pending = approvals.as_array().unwrap().iter().find(|a| a["state"] == "pending").unwrap();
    c.call(
        "approvals.answer",
        json!({"id": pending["id"], "seen": testkit::seen(&pending["id"]), "approve": true}),
    )
    .await
    .unwrap();
    pending.clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn email_outputs_keep_the_trigger_reply_and_explicit_new_account_through_approval() {
    let mailbox =
        Arc::new(Mailbox { gmail: Gmail::new(), arrivals: Mutex::default(), sent: Mutex::default() });
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START + 6 * HOUR),
        vec![
            Box::new(Connect::with(vec![mailbox.clone()])),
            Box::new(chausar_business::Business),
            Box::new(chausar_outreach::Outreach),
            Box::new(chausar_workflows::Workflows),
        ],
    );
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    c.write(|tx| {
        for (id, name, addr) in [
            ("con_desk", "desk", "desk@shop.test"),
            ("con_office", "office", "office@shop.test"),
        ] {
            tx.execute(
                "INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,account,created_at,updated_at)
                 VALUES(?,?,'gmail',?,'none','ready','[]','{}',?,0,0)",
                [id, c.workspace()?, name, &json!({"id":name,"name":name,"email":addr}).to_string()],
            )?;
        }
        Ok(())
    })
    .unwrap();
    let exact_reply = json!({
        "thread_id":"{{ trigger.thread_id }}", "reply_to_message_id":"{{ trigger.message_id }}",
        "route":"{{ trigger.event.reply_route }}", "to":"{{ trigger.from }}",
        "text":"Update for {{ trigger.from }} about {{ trigger.subject }}."
    });
    let workflow = c.call("workflows.save", json!({"title":"Handle the quote","definition":{
        "nodes":[
            {"id":"start","kind":"trigger","config":{"on":"message","channel":"any_email","subject":"Desk request",
                "mailbox":{"connection_id":"con_desk","account_id":"desk"},"folder_id":"INBOX"}},
            {"id":"draft","kind":"tool","config":{"tool":"inbox.draft","input":exact_reply}},
            {"id":"reply","kind":"tool","config":{"tool":"inbox.send","input":exact_reply}},
            {"id":"new_email","kind":"tool","config":{"tool":"inbox.send","input":{
                "channel":"gmail","from":{"connection_id":"con_office","account_id":"office"},
                "to":"{{ trigger.from }}","subject":"Copy of {{ trigger.subject }}","text":"Filed for {{ trigger.from }}."
            }}}
        ],
        "edges":[{"from":"start","to":"draft"},{"from":"draft","to":"reply"},{"from":"reply","to":"new_email"}]
    }})).await.unwrap();
    c.call("workflows.publish", json!({"id":workflow["id"],"hash":workflow["hash"]})).await.unwrap();

    let original = letter("original", "Desk request", "References: <earlier@shop.test>\r\n", k.now());
    mailbox.arrivals.lock().unwrap().extend([
        original.clone(),
        original.clone(),
        letter("robot", "Desk request", "Auto-Submitted: auto-generated\r\n", k.now()),
    ]);
    c.call("connections.gmail_check", json!({"id":"con_desk"})).await.unwrap();
    testkit::eventually("reply draft exists and the send is pending review", || {
        count(&c, "SELECT count(*) FROM inbox_outbox WHERE state='draft'") == 1
            && count(&c, "SELECT count(*) FROM approvals WHERE tool='inbox.send' AND state='pending'") == 1
    })
    .await;
    assert!(mailbox.sent.lock().unwrap().is_empty());

    // A newer message in the same conversation must not change the reviewed reply's parent.
    mailbox
        .arrivals
        .lock()
        .unwrap()
        .extend([original, letter("later", "An unrelated update", "", k.now() + 1)]);
    c.call("connections.gmail_check", json!({"id":"con_desk"})).await.unwrap();
    let reply = approve_next(&c).await;
    assert_eq!(reply["input"]["to"], "pat@shop.test");
    assert_eq!(reply["input"]["text"], "Update for pat@shop.test about Desk request.");
    let fresh = approve_next(&c).await;
    assert_eq!(fresh["input"]["from"]["account_id"], "office");
    testkit::eventually("the workflow finishes and its two sends are recorded", || {
        count(&c, "SELECT count(*) FROM workflow_runs WHERE state='done'") == 1
            && count(&c, "SELECT count(*) FROM inbox_outbox WHERE state='sent'") == 2
    })
    .await;
    assert_eq!(count(&c, "SELECT count(*) FROM workflow_runs"), 1);
    assert_eq!(count(&c, "SELECT count(*) FROM inbox_outbox WHERE state='draft'"), 1);
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM inbox_threads WHERE external_thread='quotes' AND state='open' AND unread>0"
        ),
        1
    );
    assert_eq!(c.call("inbox.send", reply["input"].clone()).await.unwrap()["state"], "sent");
    {
        let sent = mailbox.sent.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].0, "con_desk");
        assert_eq!(sent[0].1["thread"], "quotes");
        assert_eq!(sent[0].1["subject"], "Re: Desk request");
        assert_eq!(sent[0].1["reply"], "<original@shop.test>");
        assert_eq!(sent[0].1["references"], json!(["<earlier@shop.test>", "<original@shop.test>"]));
        assert_eq!(sent[0].1["auto"], "auto-replied");
        assert_eq!(sent[1].0, "con_office");
        assert_eq!(sent[1].1["to"], "pat@shop.test");
        assert_eq!(sent[1].1["subject"], "Copy of Desk request");
        assert_eq!(sent[1].1["thread"], Value::Null);
        assert_eq!(sent[1].1["reply"], Value::Null);
        assert_eq!(sent[1].1["auto"], "auto-generated");
    }

    let robot: String = c
        .read(|db| {
            Ok(db
                .query_row("SELECT id FROM inbox_messages WHERE external_id='robot'", [], |row| row.get(0))?)
        })
        .unwrap();
    let mut unsafe_reply = reply["input"].clone();
    unsafe_reply["key"] = json!("robot-reply");
    unsafe_reply["reply_to_message_id"] = json!(robot);
    assert_eq!(c.call("inbox.draft", unsafe_reply).await.unwrap_err().code, Code::Conflict);
    let mut redirected = reply["input"].clone();
    redirected["key"] = json!("redirected-reply");
    redirected["to"] = json!("another@shop.test");
    assert_eq!(c.call("inbox.draft", redirected).await.unwrap_err().code, Code::Conflict);

    let ws = c.call("workspaces.create", json!({"name":"Another desk","kind":"business"})).await.unwrap();
    let other = k.ctx(Actor::Owner, ws["id"].as_str());
    let input = json!({
        "thread_id":reply["input"]["thread_id"], "reply_to_message_id":reply["input"]["reply_to_message_id"],
        "route":reply["input"]["route"], "text":"Outside this workspace", "key":"other-workspace"
    });
    assert_eq!(other.call("inbox.draft", input).await.unwrap_err().code, Code::NotFound);
    let wrong_account = json!({
        "from":{"connection_id":"con_office","account_id":"replaced"},"channel":"gmail",
        "to":"pat@shop.test","subject":"Unreviewed","text":"Do not send","key":"replaced-account"
    });
    assert_eq!(c.call("inbox.draft", wrong_account).await.unwrap_err().code, Code::Conflict);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_agent_mail_rechecks_the_exact_rule_before_the_mailbox_receives_it() {
    check_agent_mail(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn allowed_mail_can_be_stopped_and_replaying_the_key_never_sends_early() {
    check_agent_mail(false).await;
}

async fn check_agent_mail(quiet: bool) {
    use chausar_providers::testkit::{PROVIDER, Scripted, Step, module};

    let mailbox =
        Arc::new(Mailbox { gmail: Gmail::new(), arrivals: Mutex::default(), sent: Mutex::default() });
    let brain = Scripted::echo();
    brain.then([Step::Hang]);
    let mut modules = chausar_engine::modules();
    modules.retain(|m| !matches!(m.name(), "connect" | "providers"));
    modules.push(Box::new(Connect::with(vec![mailbox.clone()])));
    modules.push(Box::new(module(brain.clone())));
    let k = testkit::kernel(modules).await;
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    c.write(|tx| {
        tx.execute(
            "INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,account,created_at,updated_at)
             VALUES('con_desk',?,'gmail','Desk','none','ready','[]','{}',?,0,0)",
            [ws, &json!({"id":"desk","name":"Desk","email":"desk@shop.test"}).to_string()],
        )?;
        Ok(())
    }).unwrap();
    if quiet {
        c.call("inbox.settings_save", json!({"quiet_from":0,"quiet_to":22,"active_minutes":1}))
            .await
            .unwrap();
    }
    let agent = c
        .call(
            "agents.create",
            json!({"name":"Proofreader","provider_id":PROVIDER,"autonomy":"prepare","tools":["inbox.send"]}),
        )
        .await
        .unwrap()["id"]
        .clone();
    let chat = c.call("conversations.create", json!({"agent_ids":[agent]})).await.unwrap();
    let sent = c
        .call("messages.send", json!({"conversation_id":chat["id"],"text":"Prepare two feedback emails."}))
        .await
        .unwrap();
    let run = sent["run_id"].as_str().unwrap();
    testkit::eventually("agent running", || brain.seen().iter().any(|turn| turn.run_id == run)).await;
    let sender =
        k.ctx(Actor::Agent { agent_id: agent.as_str().unwrap().into(), run_id: run.into() }, Some(ws));
    let mut first = Value::Null;
    for address in ["cancel@shop.test", "keep@shop.test"] {
        let rule = c.call("permissions.save",json!({"agent_email":true, "policy":{
            "title":"Feedback email","rule":"allow","scope":{"agent_ids":[agent],"tools":["inbox.send"],
            "effects":["send"],"recipients":[address],"connectors":["gmail"]}
        }})).await.unwrap();
        if first.is_null() {
            first = rule["id"].clone();
        }
        let input = json!({"channel":"gmail","from":{"connection_id":"con_desk","account_id":"desk"},
            "to":address,"subject":"Feedback","text":"The proof is ready.","key":format!("proof-{address}")});
        let result = sender.call("inbox.send", input).await.unwrap();
        assert_eq!(result["state"], "queued", "{result}");
        let wait = if quiet { 12 * HOUR } else { 10_000 };
        assert_eq!(result["scheduled_for"], testkit::START + wait);
    }
    let cards = c.call("inbox.agent_mail", json!({"id":run})).await.unwrap();
    assert_eq!(cards.as_array().unwrap().len(), 2);
    assert_eq!(cards[0]["subject"], "Feedback");
    assert_eq!(cards[0]["sender"], "desk@shop.test");
    assert_eq!(cards[0]["attachments"], json!([]));
    assert_eq!(cards[0]["state"], "queued");
    assert_eq!(c.call("inbox.agent_mail", json!({"id":"another-run"})).await.unwrap(), json!([]));
    assert!(sender.call("inbox.agent_mail", json!({"id":run})).await.is_err());
    assert!(mailbox.sent.lock().unwrap().is_empty());
    if quiet {
        c.call("permissions.remove", json!({"id":first,"agent_email_for":agent})).await.unwrap();
        k.clock().advance(13 * HOUR);
    } else {
        k.clock().advance(9_999);
        for card in cards.as_array().unwrap() {
            let key = format!("proof-{}", card["recipient"].as_str().unwrap());
            let result = c.call("inbox.send", json!({"draft_id":card["id"],"key":key})).await.unwrap();
            assert_eq!(result["state"], "queued");
            assert_eq!(result["scheduled_for"], testkit::START + 10_000);
            if card["recipient"] == "cancel@shop.test" {
                c.call("inbox.discard", json!({"id":card["id"]})).await.unwrap();
            }
        }
        assert!(mailbox.sent.lock().unwrap().is_empty());
        k.clock().advance(1);
    }
    testkit::eventually("both scheduled messages settled", || {
        count(&c, "SELECT count(*) FROM inbox_outbox WHERE state IN ('sent','discarded')") == 2
    })
    .await;
    assert_eq!(
        count(&c, "SELECT count(*) FROM inbox_outbox WHERE state='discarded' AND scheduled_for IS NULL"),
        1
    );
    let cards = c.call("inbox.agent_mail", json!({"id":run})).await.unwrap();
    let stopped = cards.as_array().unwrap().iter().find(|m| m["state"] == "discarded").unwrap();
    assert_eq!(stopped["recipient"], "cancel@shop.test");
    assert_eq!(stopped["error"].is_string(), quiet);
    {
        let sent = mailbox.sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1["to"], "keep@shop.test");
    }
    k.shutdown().await;
}
