//! Exercise the assembled operations with invented reader and work records.
use chausar_kernel::{Actor, Code, Ctx, Role, new_id, rusqlite::params, testkit};
use serde_json::{Value, json};

const READ: &str = "conversations.channel_alerts";
const SAVE: &str = "conversations.set_channel_alerts";

fn id(value: &Value) -> &str {
    value["id"].as_str().unwrap()
}

async fn call(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap()
}

async fn preference(c: &Ctx, channel: &str) -> Value {
    call(c, READ, json!({ "id": channel })).await
}

fn change(channel: &str, previous: &Value, mode: &str) -> Value {
    json!({ "id": channel, "revision": previous["revision"], "mode": mode })
}

async fn notices(c: &Ctx) -> Vec<Value> {
    call(c, "runs.notices", json!({})).await.as_array().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn readers_save_independent_choices_and_a_specialist_group_alerts_once_at_settlement() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let owner = testkit::owner(&k);
    let private = testkit::first_workspace(&k);
    let shared = call(&owner, "workspaces.create", json!({"name":"Workshop","kind":"business"})).await;
    let ws = id(&shared);
    let host = k.ctx(Actor::Owner, Some(ws));
    let lead = call(&host, "agents.lead", json!({})).await;
    let worker = call(&host, "agents.create", json!({"name":"Specialist canary"})).await;
    let (lead, worker) = (id(&lead), id(&worker));
    for agent in [lead, worker] {
        call(&host, "agents.update", json!({"id":agent,"notify":"everything"})).await;
    }
    let root =
        call(&host, "conversations.create", json!({"agent_ids":[lead,worker],"title":"Hidden title canary"}))
            .await;
    let root = id(&root);
    let discussion =
        call(&host, "conversations.discuss", json!({"channel_id":root,"title":"Discussion canary"})).await;
    let discussion = id(&discussion);
    let model_chat =
        call(&host, "conversations.create", json!({"agent_ids":[lead],"title":"Model account canary"})).await;
    let model_chat = id(&model_chat);
    let alice = new_id("dev");
    let bob = new_id("dev");
    k.db()
        .write(|tx| {
            for (device, role) in [(&alice, "member"), (&bob, "viewer")] {
                tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?1,0,?3)",
                params![device,role,json!([ws]).to_string()],
            )?;
            }
            Ok(())
        })
        .unwrap();
    let member = Actor::Person { device_id: alice.clone(), role: Role::Member };
    let a = k.ctx(member.clone(), Some(ws));
    let b = k.ctx(Actor::Person { device_id: bob.clone(), role: Role::Viewer }, Some(ws));
    assert!(
        a.call("agents.update", json!({"id":lead,"notify":"nothing","expected_notify":"everything"}))
            .await
            .is_err()
    );
    let old_a = preference(&a, root).await;
    let old_b = preference(&b, root).await;
    let old_host = preference(&host, root).await;
    assert_eq!(old_a["mode"], "default");
    assert_eq!(old_b["default_quiet"], false);
    assert_ne!(old_a["revision"], old_b["revision"]);
    call(&a, SAVE, change(root, &old_a, "quiet")).await;
    assert_eq!(preference(&b, root).await, old_b);
    assert_eq!(preference(&host, root).await, old_host);
    assert_eq!(a.call(SAVE, change(root, &old_a, "finished")).await.unwrap_err().code, Code::Conflict);
    assert_eq!(b.call(SAVE, change(root, &old_host, "quiet")).await.unwrap_err().code, Code::Conflict);

    let mut extra = change(root, &old_b, "quiet");
    extra["reader"] = json!(alice);
    assert!(b.call(SAVE, extra).await.is_err());
    assert_eq!(a.call(READ, json!({"id":discussion})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(
        k.ctx(member, Some(&private)).call(READ, json!({"id":root})).await.unwrap_err().code,
        Code::NotFound
    );

    let mut shared_default = call(&host, "conversations.channel", json!({"id":root})).await;
    shared_default["quiet"] = json!(true);
    assert!(a.call("conversations.set_channel", shared_default.clone()).await.is_err());
    call(&host, "conversations.set_channel", shared_default).await;
    assert_eq!(b.call(SAVE, change(root, &old_b, "finished")).await.unwrap_err().code, Code::Conflict);
    let b_finished = call(&b, SAVE, change(root, &preference(&b, root).await, "finished")).await;
    assert_eq!(b_finished["default_quiet"], true);
    assert_eq!(preference(&host, root).await["mode"], "default");

    let request = new_id("msg");
    let done = new_id("run");
    let working = new_id("run");
    let pending_task = new_id("tsk");
    let question = new_id("wait");
    let lead_reply = new_id("msg");
    let specialist_reply = new_id("msg");
    let model_run = new_id("run");
    let watch = new_id("ins");
    k.db().write(|tx| {
        tx.execute("UPDATE conversations SET origin='model-client:private-fixture' WHERE id=?", [model_chat])?;
        tx.execute(
            "INSERT INTO runs(id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,
              budget,choice,autonomy,actor,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?1,0,'chat','Model account canary','failed','{}','{}','prepare','owner',?5,?5)",
            params![model_run,ws,model_chat,lead,tx.now],
        )?;
        tx.execute(
            "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at)
             VALUES(?1,?2,?3,'owner','complete','Prompt canary',?4,?4)",
            params![request,ws,discussion,tx.now],
        )?;
        for (run, agent, state) in [(&done,lead,"done"),(&working,worker,"waiting")] {
            tx.execute(
                "INSERT INTO runs(id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,
                  budget,choice,autonomy,actor,created_at,updated_at,channel_request_id)
                 VALUES(?1,?2,?3,?4,?1,0,'chat','Title canary',?5,'{}','{}','prepare','owner',?6,?6,?7)",
                params![run,ws,discussion,agent,state,tx.now,request],
            )?;
        }
        tx.execute(
            "INSERT INTO tasks (id,workspace_id,parent_run_id,title,brief,criteria,agent_id,budget,priority,position,state,origin,created_at,updated_at)
             VALUES(?1,?2,?3,'Task canary','','[]',?4,'{}',0,0,'todo','owner',?5,?5)",
            params![pending_task,ws,working,worker,tx.now],
        )?;
        tx.execute(
            "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,run_id,text,created_at,updated_at)
             VALUES(?1,?2,?3,'agent',?4,'complete',?5,'Reply canary',?6,?6)",
            params![lead_reply,ws,discussion,lead,done,tx.now],
        )?;
        tx.execute(
            "INSERT INTO run_waits(id,workspace_id,run_id,kind,key,title,state,created_at,updated_at)
             VALUES(?1,?2,?3,'owner',?1,'Question canary','open',?4,?4)",
            params![question,ws,working,tx.now],
        )?;
        Ok(())
    }).unwrap();
    for reader in [&host, &a, &b] {
        let rows = notices(reader).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["kind"], "question");
    }
    call(&host, "agents.update", json!({"id":worker,"notify":"nothing"})).await;
    assert!(notices(&b).await.is_empty(), "a finished-reply choice cannot re-enable questions");
    call(&host, "agents.update", json!({"id":worker,"notify":"everything"})).await;
    k.db().write(|tx| {
        tx.execute("UPDATE runs SET state='done',updated_at=? WHERE id=?", params![tx.now,working])?;
        tx.execute(
            "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,run_id,text,created_at,updated_at)
             VALUES(?1,?2,?3,'agent',?4,'complete',?5,'Specialist reply canary',?6,?6)",
            params![specialist_reply,ws,discussion,worker,working,tx.now],
        )?;
        Ok(())
    }).unwrap();
    assert!(notices(&b).await.is_empty(), "unstarted delegated work still counts");
    let at = k.now();
    k.db()
        .write(|tx| {
            tx.execute("UPDATE tasks SET state='done',updated_at=? WHERE id=?", params![at, pending_task])?;
            Ok(())
        })
        .unwrap();
    let rows = notices(&b).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["kind"], "finished");
    assert_eq!(rows[0]["conversation_id"], discussion);
    assert_eq!(rows[0]["at"].as_i64(), Some(at));
    assert_eq!(rows, notices(&b).await, "polls reuse the same notice revision");
    assert!(notices(&host).await.is_empty());
    assert!(notices(&a).await.is_empty());
    let words = call(&b, "notices.list", json!({"language":"hi"})).await;
    let done = words["list"].as_array().unwrap().iter().find(|n| n["kind"] == "agent_done").unwrap();
    assert_eq!(done["title"], "काम पूरा हुआ");
    assert_eq!(done["path"], format!("/chat/{discussion}"));
    assert_eq!(done["things"].as_array().unwrap().len(), 1);
    assert!(!format!("{rows:?}{words}").contains("canary"));

    for agent in [lead, worker] {
        call(&host, "agents.update", json!({"id":agent,"notify":"needs_you"})).await;
    }
    assert_eq!(notices(&b).await, rows, "the explicit channel choice can enable finished replies");
    assert!(notices(&host).await.is_empty(), "following the quiet channel default still mutes");
    for agent in [lead, worker] {
        call(&host, "agents.update", json!({"id":agent,"notify":"nothing"})).await;
    }
    assert!(notices(&b).await.is_empty(), "a channel choice cannot unmute a silent agent");
    for agent in [lead, worker] {
        call(&host, "agents.update", json!({"id":agent,"notify":"everything"})).await;
    }

    // Chosen-agent devices receive the scoped work alert through the desktop's list.
    // The rest of the workspace's notification sources are outside those grants.
    k.db()
        .write(|tx| {
            tx.execute(
            "INSERT INTO insights(id,workspace_id,kind,key,fingerprint,title,body,severity,evidence,state,
              seen_count,last_seen_at,created_at,updated_at)
             VALUES(?1,?2,'watch_change','watch','test','Watch title canary','Watch body canary',
              'info','[]','open',1,?3,?3,?3)",
            params![watch,ws,tx.now],
        )?;
            Ok(())
        })
        .unwrap();
    assert!(call(&host, "notices.list", json!({})).await.to_string().contains("Watch body canary"));
    call(
        &host,
        "devices.set_agents",
        json!({"id":bob,"workspace_id":ws,"agents":{(lead):"view",(worker):"view"}}),
    )
    .await;
    assert_eq!(notices(&b).await, rows);
    let allowed = call(&b, "notices.list", json!({"language":"en"})).await;
    assert_eq!(allowed["list"].as_array().unwrap().len(), 1);
    assert_eq!(allowed["list"][0]["title"], "Work finished");
    assert!(!allowed.to_string().contains("canary"));

    call(&a, SAVE, change(root, &preference(&a, root).await, "finished")).await;
    assert_eq!(notices(&a).await, rows);
    call(&a, "conversations.read", json!({"id":discussion})).await;
    assert!(notices(&a).await.is_empty());
    assert_eq!(notices(&b).await, rows);

    // Removing a participant's grant hides the alert and the preference surface.
    call(&host, "devices.set_agents", json!({"id":bob,"workspace_id":ws,"agents":{(lead):"view"}})).await;
    assert!(notices(&b).await.is_empty());
    assert_eq!(call(&b, "notices.list", json!({})).await["list"], json!([]));
    assert_eq!(b.call(READ, json!({"id":root})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(b.call(SAVE, change(root, &b_finished, "default")).await.unwrap_err().code, Code::NotFound);
    call(&owner, "devices.set_workspaces", json!({"id":alice,"workspaces":[private]})).await;
    assert!(a.call("runs.notices", json!({})).await.is_err());
    assert!(a.call(SAVE, change(root, &old_a, "quiet")).await.is_err());

    // The owner can make a private choice under the same channel-wide default.
    call(&host, SAVE, change(root, &preference(&host, root).await, "finished")).await;
    assert_eq!(notices(&host).await, rows);
    assert_eq!(call(&host, "conversations.channel", json!({"id":root})).await["quiet"], true);

    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        call(&host, "agents.update", json!({"id":lead,"autonomy":autonomy})).await;
        let agent = k.ctx(Actor::Agent { agent_id: lead.into(), run_id: new_id("run") }, Some(ws));
        assert!(agent.call(READ, json!({"id":root})).await.is_err());
        assert!(agent.call(SAVE, change(root, &old_host, "quiet")).await.is_err());
    }
}
