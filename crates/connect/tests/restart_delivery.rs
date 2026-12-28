//! Recover Inbox delivery from durable receipts, using synthetic providers.
mod common;

use chausar_connect::{
    Connect,
    adapters::telegram::Telegram,
    connector::{Conn, Connector, Identity},
    inbox::{self, OutboxEvent, OutboxMachine, OutboxState},
    manifest::Manifest,
};
use chausar_kernel::{Actor, Clock, Code, Dispatch, Result, Role, external, rusqlite::params, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

struct HeldTelegram {
    telegram: Telegram,
    entered: Notify,
    confirm: Notify,
    sent: Mutex<Vec<Value>>,
}

#[async_trait::async_trait]
impl Connector for HeldTelegram {
    fn manifest(&self) -> &Manifest {
        self.telegram.manifest()
    }
    async fn identify(&self, _: &Conn) -> Result<Identity> {
        panic!("the synthetic connection is already ready")
    }
    async fn call(&self, _: &Conn, verb: &str, input: Value) -> Result<Value> {
        assert_eq!(verb, "send");
        self.sent.lock().unwrap().push(input);
        self.entered.notify_one();
        self.confirm.notified().await;
        Ok(json!({"id":"777:901"}))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_provider_confirmation_settles_the_outbox_after_the_senders_grant_is_revoked() {
    let bot = Arc::new(HeldTelegram {
        telegram: Telegram::new(),
        entered: Notify::new(),
        confirm: Notify::new(),
        sent: Mutex::default(),
    });
    let k = testkit::kernel(vec![
        Box::new(Connect::with(vec![bot.clone()])),
        Box::new(chausar_server::ServerModule::default()),
        Box::new(common::Outreach::default()),
    ])
    .await;
    let ws = testkit::first_workspace(&k);
    let account = common::ready_connection(&k, "telegram", "bot@example.test");
    let owner = testkit::owner(&k);
    owner.write(|tx| {
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES('sender','Mira','member','fixture',0,?)",
            [json!([ws]).to_string()],
        )?;
        Ok(())
    }).unwrap();
    let sender = k.ctx(Actor::Person { device_id: "sender".into(), role: Role::Member }, Some(&ws));
    let input = json!({"channel":"telegram","to":"777","text":"Ready","key":"held-send"});
    let sending = tokio::spawn({
        let sender = sender.clone();
        let input = input.clone();
        async move { sender.call("inbox.send", input).await }
    });
    tokio::time::timeout(Duration::from_secs(10), bot.entered.notified()).await.unwrap();

    let (id, receipt) = k
        .db()
        .read(|db| {
            let (id, state): (String, String) = db.query_row(
                "SELECT id,state FROM inbox_outbox WHERE workspace_id=? AND key='held-send'",
                [&ws],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            assert_eq!(state, "sending");
            let receipts = external::list(db, &ws, None, 10)?;
            assert_eq!(receipts.len(), 1);
            assert_eq!(receipts[0].state, external::ReceiptState::Sending);
            assert_eq!(receipts[0].key, format!("telegram.send:inbox:{account}:{id}"));
            Ok((id, receipts[0].id.clone()))
        })
        .unwrap();
    owner.call("devices.revoke", json!({"id":"sender"})).await.unwrap();
    bot.confirm.notify_one();
    assert_eq!(sending.await.unwrap().unwrap_err().code, Code::NotFound);

    testkit::eventually("live Inbox settlement", || {
        k.db()
            .read(|db| {
                let m = inbox::message(db, &ws, &id)?;
                Ok(m.delivery == Some(OutboxState::Sent)
                    && external::get(db, &receipt)?.state == external::ReceiptState::Confirmed)
            })
            .unwrap()
    })
    .await;
    let retried = owner.call("inbox.send", input).await.unwrap();
    assert_eq!(retried["message"]["id"], id);
    assert_eq!(retried["message"]["receipt_id"], receipt);
    assert_eq!(retried["message"]["external_id"], "777:901");
    assert_eq!(bot.sent.lock().unwrap().len(), 1);
    k.db()
        .read(|db| {
            assert_eq!(external::get(db, &receipt)?.attempts, 1);
            let sent: i64 = db.query_row(
                "SELECT count(*) FROM events WHERE workspace_id=? AND topic='inbox' AND kind='sent'",
                [&ws],
                |r| r.get(0),
            )?;
            assert_eq!(sent, 1);
            Ok(())
        })
        .unwrap();
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupted_messages_follow_receipts_before_jobs_resume() {
    let k = testkit::kernel(vec![Box::new(Connect::with(vec![]))]).await;
    let ctx = testkit::owner(&k);
    let ws = testkit::first_workspace(&k);
    ctx.write(|tx| {
        tx.execute(
            "INSERT INTO inbox_threads(id,workspace_id,channel,connection_id,external_thread,group_chat,state,last_message_at,unread,created_at,updated_at)
             VALUES('thread',?,'whatsapp','fixture','1234',0,'open',?,1,?,?)",
            params![ws,tx.now,tx.now,tx.now],
        )?;
        for id in ["before", "sent", "lost", "refused"] {
            tx.execute(
                "INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,text,attachments,sent_at,received_at,meta)
                 VALUES(?,?,'thread','out','owner','Ready','[]',?,?,'{}')",
                params![id,ws,tx.now,tx.now],
            )?;
            tx.execute(
                "INSERT INTO inbox_outbox(id,workspace_id,thread_id,state,key,created_at,updated_at)
                 VALUES(?,?,'thread','draft',?,?,?)",
                params![id,ws,id,tx.now,tx.now],
            )?;
            tx.advance::<OutboxMachine>(id,OutboxEvent::Send,None)?;
        }
        Ok(())
    }).unwrap();
    for (id, result) in [
        ("sent", Dispatch::Confirmed(json!({"id":"remote-1"}))),
        ("lost", Dispatch::Unknown("No answer".into())),
        ("refused", Dispatch::Rejected(chausar_kernel::Error::invalid("Refused"))),
    ] {
        let r = ctx
            .external(
                "whatsapp.send",
                &format!("whatsapp.send:inbox:fixture:{id}"),
                "Send",
                json!({}),
                || async move { result },
            )
            .await;
        assert_eq!(r.is_ok(), id == "sent");
    }
    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, Clock::manual(testkit::START), vec![Box::new(Connect::with(vec![]))]);
    k.start().await.unwrap();
    let message = |id| k.db().read(|db| inbox::message(db, &ws, id)).unwrap();
    assert_eq!(message("before").delivery, Some(OutboxState::Failed));
    assert_eq!(message("refused").delivery, Some(OutboxState::Failed));
    assert_eq!(message("lost").delivery, Some(OutboxState::Uncertain));
    assert!(message("lost").receipt_id.is_some());
    assert_eq!(message("sent").delivery, Some(OutboxState::Sent));
    assert_eq!(message("sent").external_id.as_deref(), Some("remote-1"));
    let counts:(i64,i64) = k.db().read(|db|Ok(db.query_row(
        "SELECT (SELECT count(*) FROM events WHERE topic='inbox' AND kind='sent'),(SELECT sum(attempts) FROM receipts)",
        [], |r| Ok((r.get(0)?,r.get(1)?))
    )?)).unwrap();
    assert_eq!(counts, (1, 3), "one confirmed send and no extra attempts");
    k.shutdown().await;
}
