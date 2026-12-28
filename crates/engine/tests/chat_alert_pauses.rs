use chausar_kernel::{Actor, Code, Ctx, Role, new_id, rusqlite::params, testkit};
use serde_json::{Value, json};

const READ: &str = "conversations.alert_pause";
const SAVE: &str = "conversations.set_alert_pause";
const HOUR: i64 = 3_600_000;

async fn call(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap()
}

fn id(value: &Value) -> &str {
    value["id"].as_str().unwrap()
}

async fn preference(c: &Ctx, id: &str) -> Value {
    call(c, READ, json!({"id":id})).await
}

fn change(id: &str, previous: &Value, mode: &str) -> Value {
    json!({"id":id,"revision":previous["revision"],"mode":mode})
}

async fn notice_chats(c: &Ctx) -> Vec<String> {
    let mut chats: Vec<_> = call(c, "runs.notices", json!({}))
        .await
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["conversation_id"].as_str().map(str::to_owned))
        .collect();
    chats.sort();
    chats
}

#[tokio::test(flavor = "multi_thread")]
async fn exact_chat_pauses_are_private_and_reversible_with_unread_and_approval_delivery_intact() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let local = testkit::owner(&k);
    let team = call(&local, "workspaces.create", json!({"name":"Fixture","kind":"business"})).await;
    let ws = id(&team);
    let owner = k.ctx(Actor::Owner, Some(ws));
    let lead = call(&owner, "agents.lead", json!({})).await;
    let lead = id(&lead);
    call(&owner, "agents.update", json!({"id":lead,"notify":"everything"})).await;
    let direct = call(&owner, "conversations.create", json!({"agent_ids":[lead]})).await;
    let main = call(&owner, "conversations.create", json!({"agent_ids":[lead],"kind":"group"})).await;
    let child =
        call(&owner, "conversations.discuss", json!({"channel_id":id(&main),"title":"Fixture"})).await;
    let (direct, main, child) = (id(&direct), id(&main), id(&child));
    let member = new_id("dev");
    let viewer = new_id("dev");
    let mut direct_run = String::new();
    k.db()
        .write(|tx| {
            for (device, role) in [(&member, "member"), (&viewer, "viewer")] {
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?1,0,?3)",
                    params![device, role, json!([ws]).to_string()],
                )?;
            }
            for chat in [direct, main, child] {
                let run = new_id("run");
                tx.execute(
                    "INSERT INTO runs(id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,
                     budget,choice,autonomy,actor,created_at,updated_at)
                     VALUES(?1,?2,?3,?4,?1,0,'chat','Fixture','done','{}','{}','prepare','owner',?5,?5)",
                    params![run, ws, chat, lead, tx.now],
                )?;
                tx.execute(
                    "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,run_id,text,created_at,updated_at)
                     VALUES(?1,?2,?3,'agent',?4,'complete',?5,'Fixture reply',?6,?6)",
                    params![new_id("msg"), ws, chat, lead, run, tx.now],
                )?;
                if chat == direct {
                    direct_run = run;
                }
            }
            tx.execute(
                "INSERT INTO approvals(id,workspace_id,tool,title,summary,effect,input,facts,because,actor,digest,state,expires_at,created_at,updated_at)
                 VALUES('apr_fixture',?1,'tasks.update','Fixture approval','Fixture approval','write','{}','{}','Fixture',?2,'fixture','pending',?3+86400000,?3,?3)",
                params![ws, serde_json::to_string(&Actor::Agent { agent_id: lead.into(), run_id: direct_run.clone() })?, tx.now],
            )?;
            Ok(())
        })
        .unwrap();
    let member_context = k.ctx(Actor::Person { device_id: member.clone(), role: Role::Member }, Some(ws));
    let viewer = k.ctx(Actor::Person { device_id: viewer, role: Role::Viewer }, Some(ws));
    let mut all = [direct, main, child];
    all.sort();
    assert_eq!(notice_chats(&member_context).await, all);
    assert_eq!(notice_chats(&owner).await, all);
    assert_eq!(notice_chats(&viewer).await, all);

    let initial = preference(&member_context, child).await;
    let until = k.now() + HOUR;
    let snoozed = call(&member_context, SAVE, change(child, &initial, "hour")).await;
    assert_eq!(snoozed["paused_until"], until);
    let unread = call(&member_context, "conversations.get", json!({"id":child})).await;
    assert_eq!(unread["unread"], 1);
    assert_eq!(unread["alerts_paused_until"], until);
    let rows = call(&member_context, "conversations.list", json!({"channel_id":main})).await;
    assert_eq!(rows[0]["alerts_paused_until"], until);
    let rows = call(&viewer, "conversations.list", json!({"channel_id":main})).await;
    assert_eq!(rows[0]["alerts_paused_until"], Value::Null);
    assert_eq!(
        notice_chats(&member_context).await,
        all.into_iter().filter(|&c| c != child).collect::<Vec<_>>()
    );
    assert_eq!(notice_chats(&viewer).await, all);
    assert_eq!(
        member_context.call(SAVE, change(child, &initial, "resume")).await.unwrap_err().code,
        Code::Conflict
    );
    let channel_mode = call(&owner, "conversations.channel_alerts", json!({"id":main})).await;
    call(&owner, SAVE, change(main, &preference(&owner, main).await, "mute")).await;
    assert_eq!(call(&owner, "conversations.channel_alerts", json!({"id":main})).await, channel_mode);
    assert!(notice_chats(&owner).await.contains(&child.to_string()));

    call(&owner, SAVE, change(direct, &preference(&owner, direct).await, "mute")).await;
    let delivered = call(&owner, "notices.list", json!({"language":"hi"})).await;
    let rows = delivered["list"].as_array().unwrap();
    assert!(rows.iter().any(|n| n["kind"] == "needs_you" && n["path"] == "/approvals/apr_fixture"));
    assert!(rows.iter().any(|n| n["kind"] == "agent_done" && n["path"] == format!("/chat/{child}")));
    assert_eq!(notice_chats(&owner).await, [child]);

    k.clock().advance(HOUR - 1);
    assert!(!notice_chats(&member_context).await.contains(&child.to_string()));
    k.clock().advance(1);
    assert_eq!(notice_chats(&member_context).await, all);
    assert_eq!(notice_chats(&owner).await, [child]);
    call(&owner, SAVE, change(direct, &preference(&owner, direct).await, "resume")).await;
    let after = call(&owner, "conversations.get", json!({"id":direct})).await;
    assert_eq!(after["unread"], 1);
    assert_eq!(after["alerts_paused_until"], Value::Null);
    assert!(notice_chats(&owner).await.contains(&direct.to_string()));

    let mute = change(child, &preference(&member_context, child).await, "mute");
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET revoked_at=?1 WHERE id=?2", params![tx.now, member])?;
            Ok(())
        })
        .unwrap();
    assert!(member_context.call(SAVE, mute).await.is_err());
    assert!(local.call(READ, json!({"id":child})).await.is_err());
}
