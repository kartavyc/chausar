//! Passive views keep an action's status, but never return a hidden tab through action metadata.
use chausar_kernel::{
    Actor, NewEvent, Role,
    approval::{ApprovalEvent, ApprovalMachine},
    people::Theirs,
    testkit,
};
use serde_json::json;

#[tokio::test]
async fn people_share_browser_status_but_not_the_page_or_the_owners_note() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let device = "dev_team";
    let member = k.ctx(Actor::Person { device_id: device.into(), role: Role::Member }, Some(&ws));
    let private = "Private page";
    let title = "Send something on a web page";
    let plain = "Plain task";
    k.db().write(|tx| {
        tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                    VALUES(?,'Shop','member','h',0,?)",[device, &json!([ws]).to_string()])?;
        for (id,tool,name,summary) in [("apr_web","browser.send",title,private),("apr_task","tasks.create","Add a task",plain)] {
            let details=json!({"summary":summary,"place":summary}).to_string();
            tx.execute("INSERT INTO approvals(id,workspace_id,tool,title,summary,effect,input,facts,because,actor,digest,state,expires_at,created_at,updated_at)
                VALUES(?1,?2,?3,?4,?5,'send',?6,?6,?5,'{\"kind\":\"agent\",\"agent_id\":\"agt_1\",\"run_id\":\"run_1\"}',?1,'pending',?7+3600000,?7-86400000,?7)",
                chausar_kernel::rusqlite::params![id,ws,tool,name,summary,details,tx.now])?;
            tx.execute("INSERT INTO decisions(workspace_id,actor,tool,effect,rule,because,summary,at)
                        VALUES(?1,'agent:agt_1',?2,'send','ask',?3,?3,0)", [&ws,tool,summary])?;
            tx.emit(NewEvent::new(&ws,"approvals","created",id,json!({"tool":tool,"summary":summary})))?;
        }
        tx.execute("INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,response,attempts,created_at,updated_at)
                    VALUES('rcp_web',?1,'browser.send',?2,?2,?3,'confirmed',?3,1,0,0)",[&ws,private,&json!({"url":private}).to_string()])?;
        tx.emit(NewEvent::new(&ws,"receipts","created","rcp_web",json!({"tool":"browser.send","summary":private})))?;
        Ok(())
    }).unwrap();
    for (op, input) in [
        ("approvals.list", json!({})),
        ("approvals.get", json!({"id":"apr_web"})),
        ("notices.list", json!({})),
        ("permissions.decisions", json!({})),
        ("receipts.list", json!({})),
        ("receipts.get", json!({"id":"rcp_web"})),
        ("activity.list", json!({"topics":["approvals","receipts"]})),
    ] {
        let full = owner.call(op, input.clone()).await.unwrap();
        assert!(full.to_string().contains(private), "{op} {full}");
        let other = member.call(op, input).await.unwrap().to_string();
        assert!(!other.contains(private), "{op} {other}");
        assert!(other.contains("browser.send") || other.contains(title), "{op} {other}");
        if full.to_string().contains(plain) {
            assert!(other.contains(plain), "{op} omitted ordinary work");
        }
    }
    assert!(member.call("approvals.preview", json!({"id":"apr_web","input":{}})).await.is_err());
    owner.call("insights.scan", json!({})).await.unwrap();
    let reminders = member.call("insights.list", json!({})).await.unwrap().to_string();
    assert!(
        reminders.contains(title) && reminders.contains(plain) && !reminders.contains(private),
        "{reminders}"
    );
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE approvals SET answer_note=?, result=? WHERE id='apr_web'",
                [private, &json!({"page":private}).to_string()],
            )?;
            tx.advance::<ApprovalMachine>("apr_web", ApprovalEvent::Decline, Some(private))?;
            Ok(())
        })
        .unwrap();
    for (op, input) in [
        ("activity.states", json!({"id":"apr_web"})),
        ("approvals.get", json!({"id":"apr_web"})),
        ("activity.list", json!({"entity_id":"apr_web"})),
    ] {
        let row = member.call(op, input.clone()).await.unwrap().to_string();
        assert!(!row.contains(private) && row.contains("declined"), "{op} {row}");
        assert!(owner.call(op, input).await.unwrap().to_string().contains(private));
    }
    let mut seen = 0;
    for event in k
        .db()
        .events_after(0, 500)
        .unwrap()
        .into_iter()
        .filter(|e| matches!(e.entity_id.as_str(), "apr_web" | "rcp_web"))
    {
        let allowed = k.event_for(&member.actor, &Theirs::Every, event.clone()).unwrap();
        assert!(!allowed.data.to_string().contains(private));
        assert!(k.event_for(&owner.actor, &Theirs::Every, event).unwrap().data.to_string().contains(private));
        seen += 1;
    }
    assert_eq!(seen, 3);
}
