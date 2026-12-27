//! Removing whole conversations for a client who leaves: theirs go with their messages, a group
//! chat and other people's conversations stay, and an agent is asked first.

mod common;

use chausar_kernel::{Code, testkit};
use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn conversations_are_removed_and_shared_ones_stay() {
    let k = kernel(None).await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let conn = ready_connection(&k, "gmail", "desk@kaveri.example");
    let file = |from: &str| {
        let it: chausar_connect::connector::Inbound = serde_json::from_value(
            json!({ "external_id": format!("m-{from}"), "thread": format!("t-{from}"), "from": from, "text": "Hello, about the saree order", "sent_at": k.now() }),
        )
        .unwrap();
        k.db()
            .write(|tx| {
                let c = chausar_connect::connection::get(tx, &ws, &conn)?;
                chausar_connect::inbox::ingest::file(tx, &c, &[it])?;
                Ok(())
            })
            .unwrap();
    };
    for who in ["meera@textiles.example", "group@textiles.example", "other@shop.example"] {
        file(who);
    }
    let ids: Vec<(String, String)> = k
        .db()
        .read(|c| {
            let mut q = c.prepare("SELECT t.id, p.name FROM inbox_threads t JOIN inbox_people p ON p.id=t.person_id ORDER BY t.created_at, t.id")?;
            Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
        })
        .unwrap();
    assert_eq!(ids.len(), 3);
    let (theirs, group, other) = (&ids[0].0, &ids[1].0, &ids[2].0);
    k.db().write(|tx| Ok(tx.execute("UPDATE inbox_threads SET group_chat=1 WHERE id=?", [group])?)).unwrap();
    let count = |sql: &str| -> i64 { k.db().read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).unwrap() };

    // Somebody who is not the owner is asked first and nothing is removed.
    let agent = testkit::agent(&k, "agent_n");
    let e = agent.call("inbox.forget_threads", json!({ "ids": [theirs] })).await.unwrap_err();
    assert!(matches!(e.code, Code::ApprovalRequired | Code::Denied), "{e:?}");
    assert_eq!(count("SELECT count(*) FROM inbox_threads"), 3);

    let out = owner
        .call("inbox.forget_threads", json!({ "ids": [theirs, group, "thr_nowhere", theirs] }))
        .await
        .unwrap();
    assert_eq!((out["threads"].clone(), out["messages"].clone()), (json!(1), json!(1)));
    let kept = out["kept"].to_string();
    assert!(
        kept.contains("group chat")
            && kept.contains("not in this workspace")
            && kept.contains("another service"),
        "{kept}"
    );
    assert_eq!(count("SELECT count(*) FROM inbox_threads"), 2);
    assert_eq!(count(&format!("SELECT count(*) FROM inbox_messages WHERE thread_id='{theirs}'")), 0);
    assert_eq!(count(&format!("SELECT count(*) FROM inbox_threads WHERE id IN ('{group}','{other}')")), 2);
    assert_eq!(count("SELECT count(*) FROM inbox_messages"), 2, "the others' messages stay");
    // The mailbox itself is not touched.
    assert_eq!(count(&format!("SELECT count(*) FROM connections WHERE id='{conn}'")), 1);
    k.shutdown().await;
}
