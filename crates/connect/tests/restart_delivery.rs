//! Cut power on either side of a connector call. None of these sends has a real account.
use chausar_connect::{
    Connect,
    inbox::{self, OutboxEvent, OutboxMachine, OutboxState},
};
use chausar_kernel::{Clock, Dispatch, rusqlite::params, testkit};
use serde_json::json;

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
