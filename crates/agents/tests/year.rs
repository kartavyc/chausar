mod common;
use chausar_kernel::{DAY, testkit};
use chausar_providers::testkit::Scripted;
use common::*;
use rusqlite::params;
use serde_json::json;

#[tokio::test]
async fn dates_use_local_midnight_even_across_leap_day_and_a_branch_does_not_double_count() {
    let d = Desk::new(Scripted::new([])).await;
    let chat = d.chat().await;
    let ws = testkit::first_workspace(&d.k);
    let another = d.ok("workspaces.create", json!({"name":"Other","kind":"personal"})).await;
    let other = d.k.ctx(chausar_kernel::Actor::Owner, another["id"].as_str());
    let hidden = other.call("conversations.create", json!({})).await.unwrap();
    let time = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis();
    let jan = time("2024-01-01T00:00:00+05:30");
    let leap = time("2024-02-29T00:00:00+05:30");
    d.k.db().write(|tx|{
        tx.execute("UPDATE workspaces SET timezone='Asia/Kolkata' WHERE id=?",[&ws])?;
        for (n,(at,sender)) in [(jan-1,"owner"),(jan,"owner"),(leap-DAY,"owner"),(leap,"person"),(leap,"owner"),(leap+DAY,"owner"),(leap,"chausar"),(leap,"agent"),(leap,"agent"),(tx.now+DAY,"owner")].iter().enumerate(){
            tx.execute("INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,model,text,created_at,updated_at) VALUES(?,?,?,?,'never export this','complete',?,'private',?,?)",
             params![format!("msg_sample{n}"),ws,chat,sender,if n==8{None}else{Some("private model")},at,at])?;
        }
        tx.execute("INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at) VALUES('outside',?,?,'owner','complete','x',?,?)",params![another["id"].as_str(),hidden["id"].as_str(),leap,leap])?;
        Ok(())
    }).unwrap();
    d.ok("conversations.branch", json!({"id":chat})).await;
    let review = d.ok("conversations.year", json!({"year":2024})).await;
    assert_eq!(review["messages"], 5);
    assert_eq!(review["monthly"], json!([1, 3, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    assert_eq!(review["through"], "2024-12-31");
    assert_eq!(review["longest_streak"], 3);
    assert_eq!(review["active_days"], 4);
    assert_eq!(review["peak_day"], "2024-02-29");
    assert_eq!(review["peak_messages"], 2);
    assert_eq!(review["conversations"], 1);
    assert_eq!(review["replies"], 2);
    assert_eq!(review["models"], 1);
    assert_eq!(review["unlabelled_replies"], 1);
    assert_eq!(review["agents"], 1);
    assert!(!review.to_string().contains("private"));
    assert!(!review.to_string().contains("never export"));
    assert_eq!(d.ok("conversations.year", json!({"year":2023})).await["messages"], 1);
    assert_eq!(d.ok("conversations.year", json!({})).await["messages"], 0);
    assert!(d.call("conversations.year", json!({"year":9999})).await.is_err());
    assert!(testkit::agent(&d.k, "agt_test").call("conversations.year", json!({})).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test]
async fn reads_every_retained_row_and_counts_tasks_only_while_complete() {
    let d = Desk::new(Scripted::new([])).await;
    let t = d.ok("tasks.create", json!({"title":"Finished work"})).await;
    d.ok("tasks.update", json!({"id":t["id"],"event":"finish"})).await;
    let chat = d.chat().await;
    let ws = testkit::first_workspace(&d.k);
    d.k.db()
        .write(|tx| {
            tx.execute(
                "WITH RECURSIVE x(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM x WHERE n<1040)
        INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at)
        SELECT 'm_'||n,?,?,'owner','complete','private',?,? FROM x",
                params![ws, chat, tx.now, tx.now],
            )?;
            for (id,parent,state) in [("root",None,"done"),("child",Some("root"),"done"),("failed",Some("root"),"failed")] {
                tx.execute("INSERT INTO runs(id,workspace_id,conversation_id,agent_id,parent_run_id,root_run_id,depth,kind,title,state,budget,choice,autonomy,actor,created_at,ended_at,updated_at)
                  VALUES (?1,?2,?3,'agent',?4,'root',0,'chat','private',?5,'{}','{}','{}','owner',?6,?6,?6)",
                  params![id,ws,chat,parent,state,tx.now])?;
            }
            Ok(())
        })
        .unwrap();
    let y = d.ok("conversations.year", json!({})).await;
    assert_eq!(y["messages"], 1040);
    assert_eq!(y["tasks_done"], 1);
    assert_eq!(y["runs_done"], 2);
    assert_eq!(y["helpers_done"], 1);
    d.ok("tasks.update", json!({"id":t["id"],"event":"reopen"})).await;
    assert_eq!(d.ok("conversations.year", json!({})).await["tasks_done"], 0);
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE workspaces SET timezone='bad-zone' WHERE id=?", [ws])?;
            Ok(())
        })
        .unwrap();
    assert!(d.call("conversations.year", json!({})).await.is_err());
    d.k.shutdown().await;
}
