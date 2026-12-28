//! Invented records only. No provider, device registration or notification delivery.
use chausar_kernel::{Actor, Role, rusqlite::params, testkit};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn notification_edits_compare_the_reviewed_level_without_overwriting_another_field() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let owner = testkit::owner(&k);
    let agent = owner.call("agents.create", json!({"name":"Fixture","notify":"needs_you"})).await.unwrap();
    let id = agent["id"].as_str().unwrap();
    let edit = |expected, notify| json!({"id":id,"expected_notify":expected,"notify":notify});
    owner.call("agents.update", json!({"id":id,"role":"Stock taker"})).await.unwrap();
    let saved = owner.call("agents.update", edit("needs_you", "everything")).await.unwrap();
    assert_eq!(saved["notify"], "everything");
    assert_eq!(saved["role"], "Stock taker");
    let stale = owner.call("agents.update", edit("needs_you", "nothing")).await.unwrap_err();
    assert_eq!(stale.code, chausar_kernel::Code::Conflict);
    assert_eq!(owner.call("agents.get", json!({"id":id})).await.unwrap()["notify"], "everything");
    owner.call("agents.archive", json!({"id":id})).await.unwrap();
    let archived = owner.call("agents.update", edit("everything", "nothing")).await.unwrap_err();
    assert_eq!(archived.code, chausar_kernel::Code::Conflict);
}

#[tokio::test(flavor = "multi_thread")]
async fn work_notices_respect_agent_choice_reader_grants_and_real_waits() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let owner = testkit::owner(&k);
    let private = testkit::first_workspace(&k);
    let shared = owner.call("workspaces.create", json!({"name":"Laundry","kind":"business"})).await.unwrap();
    let ws = shared["id"].as_str().unwrap();
    let host = k.ctx(Actor::Owner, Some(ws));
    let chat = host.call("conversations.create", json!({"title":"private test text"})).await.unwrap();
    let id = chat["id"].as_str().unwrap();
    let agent = chat["agent_ids"][0].as_str().unwrap();
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        host.call("agents.update", json!({"id":agent,"autonomy":level})).await.unwrap();
        let a = k.ctx(Actor::Agent { agent_id: agent.into(), run_id: "run_test".into() }, Some(ws));
        for name in ["runs.notices", "notices.list"] {
            assert!(a.call(name, json!({})).await.is_err(), "{name} at {level}");
        }
    }
    k.db().write(|tx|{
        tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                    VALUES('dev_team','Tester','member','temporary',0,?)",[json!([ws]).to_string()])?;
        tx.execute("INSERT INTO runs(id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,budget,choice,autonomy,actor,created_at,updated_at)
                    VALUES('run_test',?1,?2,?3,'run_test',0,'chat','private test text','waiting','{}','{}','prepare','owner',?4,?4)",
            params![ws,id,agent,tx.now])?;
        for (key,kind,until) in [
            ("time","time", Some(tx.now+120000)), ("retry","provider",Some(tx.now+180000)),
            ("approval","approval",None),("team","task",None),("link","connection",None),
            ("broken","provider",None),("answer","owner",None)] {
            tx.execute("INSERT INTO run_waits(id,workspace_id,run_id,kind,key,title,until,state,created_at,updated_at)
                    VALUES(?1,?2,'run_test',?3,?1,'private test text',?4,'open',?5,?5)",
                       params![key,ws,kind,until,tx.now])?;
        }
        tx.execute("INSERT INTO tasks(id,workspace_id,title,brief,criteria,agent_id,budget,priority,position,state,origin,created_at,updated_at)
                    VALUES('tsk_test',?1,'private test text','','[]',?2,'{}',0,0,'stuck','owner',?3,?3)",
            params![ws,agent,tx.now])?;
        Ok(())
    }).unwrap();
    let person = Actor::Person { device_id: "dev_team".into(), role: Role::Member };
    let reader = k.ctx(person.clone(), Some(ws));
    let rows = reader.call("runs.notices", json!({})).await.unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for key in ["link", "answer", "broken", "tsk_test:0"] {
        assert!(rows.iter().any(|r| r["revision"] == key));
    }
    let delivered = reader.call("notices.list", json!({"language":"hi"})).await.unwrap();
    let help = delivered["list"].as_array().unwrap().iter().find(|n| n["kind"] == "agent_help").unwrap();
    assert_eq!(help["things"].as_array().unwrap().len(), 4);
    assert_eq!(help["path"], "/");
    assert!(!delivered.to_string().contains("private test text"));
    assert!(help["title"].as_str().unwrap().contains('क'));
    assert_eq!(owner.call("runs.notices", json!({})).await.unwrap(), json!([]));
    assert!(k.ctx(person, Some(&private)).call("runs.notices", json!({})).await.is_err());
    host.call("agents.update", json!({"id":agent,"notify":"nothing"})).await.unwrap();
    assert_eq!(reader.call("runs.notices", json!({})).await.unwrap(), json!([]));
    host.call("agents.update", json!({"id":agent,"notify":"everything"})).await.unwrap();
    owner.call("devices.set_workspaces", json!({"id":"dev_team","workspaces":[private]})).await.unwrap();
    for name in ["notices.list", "runs.notices"] {
        assert!(reader.call(name, json!({})).await.is_err());
    }
}
