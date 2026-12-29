//! Mail drawn from the loopback server through the polling job, including reused UIDs.
use super::*;
use chausar_connect::{
    Connect,
    inbox::{bot_mail::BotMailProvider, direct_email::SenderAuthentication},
};
use chausar_kernel::{Code, Module, Setup, address::BotMail};

const SHOP: &str = "shop@example.test";
const ROOT: &str = "<order@example.test>";

async fn first(k: &Kernel, office: &Mailbox) -> Value {
    office.stage(raw(ROOT, "first", k.now(), "Please quote"), None);
    office.poll(k).await;
    let owner = testkit::owner(k);
    let threads = owner.call("inbox.threads", json!({"channel":"mail"})).await.unwrap();
    owner.call("inbox.thread", json!({"id":threads[0]["id"]})).await.unwrap()
}

#[tokio::test]
async fn backdated_arrival_invalidates_an_unpinned_draft_and_a_different_sender_cannot_redirect_a_reply() {
    let k = kernel(Some(Outreach::default())).await;
    let owner = testkit::owner(&k);
    let office = Mailbox::connect(&owner, SHOP).await;
    let v = first(&k, &office).await;
    let id = &v["thread"]["id"];
    let mut input = json!({"thread_id":id, "route":v["route"], "key":"quote", "text":"Please see attached.",
        "attachments":[{"name":"quote.txt","mime":"text/plain","base64":"YWJj"}]});
    let draft = owner.call("inbox.draft", input.clone()).await.unwrap();
    let reply = json!({"draft_id":draft["id"],"key":"dispatch"});
    office.stage(raw(ROOT, "later", testkit::START - 1000, "Please change the quantity"), None);
    office.poll(&k).await;
    assert_eq!(owner.call("inbox.send", reply).await.unwrap_err().code, Code::Conflict);

    let other = raw(ROOT, "other", testkit::START - 2000, "My details have changed")
        .replace("meera@example.test", "different@example.test");
    office.stage(other, None);
    office.poll(&k).await;
    let refreshed = owner.call("inbox.thread", json!({"id":id})).await.unwrap();
    assert_ne!(refreshed["reply_revision"], v["reply_revision"]);
    input["key"] = json!("fresh-key");
    assert_eq!(owner.call("inbox.send", input.clone()).await.unwrap_err().code, Code::Conflict);
    let incoming =
        refreshed["messages"].as_array().unwrap().iter().find(|m| m["external_id"] == "7:3").unwrap();
    input["reply_to_message_id"] = incoming["id"].clone();
    assert_eq!(owner.call("inbox.send", input.clone()).await.unwrap_err().code, Code::Conflict);
    input["reply_to_message_id"] = v["messages"][0]["id"].clone();
    input["to"] = json!("meera+another@example.test");
    assert_eq!(owner.call("inbox.send", input.clone()).await.unwrap_err().code, Code::Conflict);
    assert!(office.server.envelope.lock().unwrap().is_empty());

    // An explicit, newly reviewed reply to the original message still reaches only its author.
    input["to"] = json!("meera@example.test");
    let sent = send(&owner, input.clone()).await;
    assert_eq!(send(&owner, input).await["id"], sent["id"]);
    assert_eq!(*office.server.envelope.lock().unwrap(), ["<meera@example.test>"]);
    let mime = office.server.received.lock().unwrap()[0].clone();
    assert!(mime.contains("In-Reply-To: <first@example.test>"));
    assert!(!mime.contains("<other@example.test>"));
    let parsed = mail_parser::MessageParser::default().parse(mime.as_bytes()).unwrap();
    assert_eq!(parsed.attachments().next().unwrap().decoded().as_ref(), b"abc");
    let two = raw(ROOT, "multiple", k.now(), "Ambiguous author")
        .replace("To: shop@", "From: other@example.test\r\nTo: shop@");
    office.stage(two, None);
    office.poll(&k).await;
    let ambiguous = json!({"thread_id":id, "text":"A new reply", "key":"multiple"});
    assert_eq!(owner.call("inbox.draft", ambiguous).await.unwrap_err().code, Code::Conflict);
    k.shutdown().await;
}

// A local provider attestation is deliberately independent of the raw email.
struct Evidence;
impl Module for Evidence {
    fn name(&self) -> &'static str {
        "mail_evidence"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(BotMailProvider { supports: |row| row.connector == "mail", envelope: None }));
        s.provide(Arc::new(SenderAuthentication(Box::new(|_, _, _, id| {
            (id == "7:1").then(|| "meera@example.test".into())
        }))));
    }
}

#[tokio::test]
async fn a_rebuilt_inbox_rejects_old_drafts_and_bot_evidence_then_accepts_a_new_arrival() {
    let k = testkit::kernel(vec![
        Box::new(Connect::default()),
        Box::new(Outreach::default()),
        Box::new(Evidence),
    ])
    .await;
    let owner = testkit::owner(&k);
    let office = Mailbox::connect(&owner, SHOP).await;
    let v = first(&k, &office).await;
    let id = &v["thread"]["id"];
    let mut input = json!({"thread_id":id,"route":v["route"],"text":"Original quote","key":"old"});
    let ordinary = owner.call("inbox.draft", input.clone()).await.unwrap();
    input["key"] = json!("explicit");
    input["reply_to_message_id"] = v["messages"][0]["id"].clone();
    let exact = owner.call("inbox.draft", input.clone()).await.unwrap();
    let bot = k.ext::<BotMail>().unwrap();
    let event = k
        .db()
        .events_after(0, 1000)
        .unwrap()
        .into_iter()
        .find(|e| e.topic == "inbox" && e.kind == "received")
        .unwrap();
    let binding =
        owner.read(|db| (bot.binding)(&k, db, owner.workspace()?, &office.id, SHOP)).unwrap().unwrap();
    let accepts = || owner.read(|db| (bot.accepts)(&k, db, &event, SHOP, &binding)).unwrap();
    assert!(accepts());
    let location = json!({"connection_id":office.id,"message_id":v["messages"][0]["id"]});
    assert_eq!(owner.call("mail.location", location.clone()).await.unwrap()["external_id"], "7:1");
    *office.server.validity.lock().unwrap() = Some(8);
    office.server.inbox.lock().unwrap().clear();
    office.poll(&k).await;
    assert!(!accepts());
    assert_eq!(owner.call("mail.location", location).await.unwrap_err().code, Code::Conflict);
    for draft in [ordinary, exact] {
        let send = json!({"draft_id":draft["id"], "key":"send-old"});
        assert_eq!(owner.call("inbox.send", send).await.unwrap_err().code, Code::Conflict);
    }
    assert!(office.server.envelope.lock().unwrap().is_empty());
    office.stage(raw(ROOT, "fresh", k.now(), "New order"), None);
    office.poll(&k).await;
    let fresh = owner.call("inbox.thread", json!({"id":id})).await.unwrap();
    let arrivals: Vec<_> =
        fresh["messages"].as_array().unwrap().iter().filter(|m| m["direction"] == "in").collect();
    assert_eq!(arrivals.len(), 2);
    let newest = arrivals.iter().find(|m| m["external_id"] == "8:1").unwrap();
    input["key"] = json!("fresh");
    input["text"] = json!("New quote");
    input["reply_to_message_id"] = newest["id"].clone();
    send(&owner, input).await;
    assert_eq!(*office.server.envelope.lock().unwrap(), ["<meera@example.test>"]);
    assert!(office.server.received.lock().unwrap()[0].contains("In-Reply-To: <fresh@example.test>"));
    k.shutdown().await;
}

#[tokio::test]
async fn member_confirmation_on_loopback_rechecks_the_draft_and_original_sender_grant() {
    use chausar_kernel::{Actor, Role, rusqlite::params};

    let k = testkit::kernel(vec![
        Box::new(Connect::default()),
        Box::new(chausar_server::ServerModule::default()),
        Box::new(Outreach::default()),
    ])
    .await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let office = Mailbox::connect(&owner, SHOP).await;
    let v = first(&k, &office).await;
    owner
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
            VALUES('dev_orders','Orders','member','fixture',0,?)",
                params![json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    let agent = testkit::agent(&k, "agt_orders");
    let member = k.ctx(Actor::Person { device_id: "dev_orders".into(), role: Role::Member }, Some(ws));
    let grant = |address: &str| {
        owner.call(
            "permissions.save",
            json!({"policy":{
                "title":"Confirm order emails","rule":"allow","scope":{
                    "tools":["approvals.confirm_mail"],"effects":["send"],"connectors":["mail"],
                    "object_ids":["dev_orders",office.id,address]
                }
            }}),
        )
    };
    let ask = async |key: &str| {
        let draft = agent
            .call(
                "inbox.draft",
                json!({"thread_id":v["thread"]["id"],
            "route":v["route"],"text":"Please review the order.","key":key}),
            )
            .await
            .unwrap();
        let asked = agent.call("inbox.send", json!({"draft_id":draft["id"],"key":key})).await.unwrap_err();
        assert_eq!(asked.code, Code::ApprovalRequired, "{asked:?}");
        let id = asked.data.unwrap()["approval_id"].clone();
        json!({"id":id,"seen":testkit::seen(&id)})
    };
    let old = ask("first-review").await;
    grant("another@example.test").await.unwrap();
    assert_eq!(member.call("approvals.confirm_mail", old.clone()).await.unwrap_err().code, Code::Denied);
    let rule = grant(SHOP).await.unwrap();
    let by_id = json!({"id":old["id"]});
    assert_eq!(member.call("approvals.mail_confirmation", by_id.clone()).await.unwrap()["state"], "pending");
    office.stage(raw(ROOT, "update", k.now(), "A changed order"), None);
    office.poll(&k).await;
    assert_eq!(member.call("approvals.mail_confirmation", by_id).await.unwrap(), Value::Null);
    assert!(member.call("approvals.confirm_mail", old).await.is_err());

    let new = ask("second-review").await;
    owner.call("permissions.remove", json!({"id":rule["id"]})).await.unwrap();
    assert_eq!(member.call("approvals.confirm_mail", new.clone()).await.unwrap_err().code, Code::Denied);
    assert!(office.server.envelope.lock().unwrap().is_empty());
    grant(SHOP).await.unwrap();
    member.call("approvals.confirm_mail", new.clone()).await.unwrap();
    testkit::eventually("one reviewed SMTP envelope", || !office.server.received.lock().unwrap().is_empty())
        .await;
    assert!(member.call("approvals.confirm_mail", new).await.is_err());
    assert_eq!(*office.server.envelope.lock().unwrap(), ["<meera@example.test>"]);
    assert!(office.server.received.lock().unwrap()[0].contains("In-Reply-To: <update@example.test>"));
    k.shutdown().await;
}

#[tokio::test]
async fn a_reply_with_only_in_reply_to_refreshes_its_confirmed_thread_without_a_reminder() {
    let k = kernel(Some(Outreach::default())).await;
    let ctx = testkit::owner(&k);
    let office = Mailbox::connect(&ctx, SHOP).await;
    let sent = send(
        &ctx,
        json!({"channel":"mail","to":"meera@example.test",
        "subject":"Quote","text":"Please check","key":"initial"}),
    )
    .await;
    let parent = sent["external_id"].as_str().unwrap();
    let at = k.now() + 1000;
    let direct = raw(parent, "direct", at, "Please revise").replace(&format!("References: {parent}\r\n"), "");
    office.stage(
        direct.replace("meera@example.test", "other@example.test").replace("<direct@", "<wrong@"),
        Some(date(at)),
    );
    office.poll(&k).await;
    assert_eq!(view(&ctx, &sent).await["messages"].as_array().unwrap().len(), 1);
    office.stage(direct, Some(date(at)));
    office.poll(&k).await;
    let refreshed = view(&ctx, &sent).await;
    assert_eq!(refreshed["thread"]["state"], "open");
    assert_eq!(refreshed["messages"].as_array().unwrap().len(), 2);
    assert_eq!(refreshed["messages"][1]["external_id"], "7:2");
    assert_eq!(refreshed["reply_to"], "meera@example.test");
    assert_eq!(
        ctx.call("inbox.bot_mail_status", json!({"connection_id":office.id,"account_id":SHOP}))
            .await
            .unwrap()["available"],
        false
    );
    k.shutdown().await;
}
