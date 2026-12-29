//! Chat scoping with synthetic records. No browser process or provider is used.
use chausar_browser::model::{HandoffMachine, TabEvent};
use chausar_kernel::{Actor, Code, Role, rusqlite::params, testkit};
use serde_json::json;

#[tokio::test]
async fn a_request_belongs_to_one_chat_and_one_tab_hold() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let owner = testkit::owner(&k);
    let ws = testkit::first_workspace(&k);
    let one = owner.call("conversations.create", json!({"title":"Sample chat one"})).await.unwrap();
    let two = owner.call("conversations.create", json!({"title":"Sample chat two"})).await.unwrap();
    let agent = one["agent_ids"][0].as_str().unwrap();
    assert_eq!(two["agent_ids"][0], agent);
    owner.call("agents.update", json!({"id":agent,"autonomy":"autonomous"})).await.unwrap();
    let profile = owner.call("browser.profile_create", json!({"name":"Sample profile"})).await.unwrap();
    let profile = profile["id"].as_str().unwrap();
    owner.call("browser.profile_agents", json!({"id":profile,"agents":[agent]})).await.unwrap();
    k.db().write(|tx| {
        for (run, chat) in [("run_one", &one), ("run_two", &two)] {
            tx.execute(
                "INSERT INTO runs(id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,budget,choice,autonomy,actor,created_at,updated_at)
                 VALUES(?1,?2,?3,?4,?1,0,'chat','Sample run','working','{}','{}','autonomous','owner',?5,?5)",
                params![run, ws, chat["id"].as_str().unwrap(), agent, tx.now],
            )?;
        }
        for tab in ["tab_sample", "tab_other"] {
            tx.execute(
                "INSERT INTO browser_tabs(id,workspace_id,profile_id,agent_id,url,title,state,created_at,updated_at)
                 VALUES(?,?,?,?,'https://sample.invalid/private','Sample private page','agent',0,0)",
                params![tab, ws, profile, agent],
            )?;
        }
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES('dev_team','Tester','member','fixture',0,?)",
            [json!([ws]).to_string()],
        )?;
        Ok(())
    }).unwrap();
    let a1 = k.ctx(Actor::Agent { agent_id: agent.into(), run_id: "run_one".into() }, Some(&ws));
    let a2 = k.ctx(Actor::Agent { agent_id: agent.into(), run_id: "run_two".into() }, Some(&ws));
    let ask = json!({"tab":"tab_sample","reason":"Sample private reason"});
    let list = |chat: &serde_json::Value| json!({"conversation_id":chat["id"]});
    a1.call("browser.ask_person", ask.clone()).await.unwrap();
    a2.call("browser.ask_person", ask.clone()).await.unwrap();
    let result = owner.call("browser.chat_handoffs", list(&one)).await.unwrap();
    let first = &result[0];
    assert_eq!(
        first,
        &json!({
            "tab":"tab_sample", "request":first["request"], "state":"asked", "live":false, "clear_checkout":false,
        })
    );
    let token = first["request"].as_str().unwrap();
    assert!(!token.is_empty());
    assert_eq!(owner.call("browser.chat_handoffs", list(&two)).await.unwrap(), json!([]));
    assert!(a1.call("browser.chat_handoffs", list(&one)).await.is_err());
    let other = owner
        .call("workspaces.create", json!({"name":"Sample other workspace","kind":"business"}))
        .await
        .unwrap();
    let wrong = k.ctx(Actor::Owner, other["id"].as_str());
    assert_eq!(wrong.call("browser.chat_handoffs", list(&one)).await.unwrap(), json!([]));
    let member = k.ctx(Actor::Person { device_id: "dev_team".into(), role: Role::Member }, Some(&ws));
    assert!(member.call("browser.chat_handoffs", list(&one)).await.is_err());
    let from_one = json!({"tab":"tab_sample","handoff":{"conversation_id":one["id"],"request":token}});
    assert_eq!(owner.call("browser.take", from_one.clone()).await.unwrap_err().code, Code::Conflict);
    let tab = owner.call("browser.tab", json!({"tab":"tab_sample"})).await.unwrap();
    assert_eq!(tab["state"], "asked");
    assert_eq!(tab["live"], false);

    k.db()
        .write(|tx| {
            tx.advance::<HandoffMachine>("tab_sample", TabEvent::Take, None)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(owner.call("browser.chat_handoffs", list(&one)).await.unwrap()[0]["state"], "person");
    assert_eq!(owner.call("browser.hand_back", from_one.clone()).await.unwrap_err().code, Code::Conflict);
    owner.call("browser.hand_back", json!({"tab":"tab_sample"})).await.unwrap();
    assert_eq!(owner.call("browser.chat_handoffs", list(&one)).await.unwrap(), json!([]));

    a2.call("browser.ask_person", ask).await.unwrap();
    let next = owner.call("browser.chat_handoffs", list(&two)).await.unwrap();
    assert_ne!(next[0]["request"], token);
    assert_eq!(owner.call("browser.chat_handoffs", list(&one)).await.unwrap(), json!([]));
    owner.call("browser.profile_agents", json!({"id":profile,"agents":[]})).await.unwrap();
    assert_eq!(owner.call("browser.chat_handoffs", list(&two)).await.unwrap(), json!([]));
    owner.call("browser.profile_agents", json!({"id":profile,"agents":[agent]})).await.unwrap();
    owner.call("browser.close", json!({"tab":"tab_sample"})).await.unwrap();
    assert_eq!(owner.call("browser.chat_handoffs", list(&two)).await.unwrap(), json!([]));
    assert!(owner.call("browser.take", from_one).await.is_err());
    k.shutdown().await;
}

#[tokio::test]
async fn an_offline_takeover_stays_separate_from_an_answerable_question_after_restart() {
    use chausar_agents::Agents;
    use chausar_browser::BrowserModule;
    use chausar_kernel::{Clock, Module};
    use chausar_providers::testkit::{Scripted, answer, call, module};

    let model = Scripted::new([
        call("browser.ask_person", json!({"tab":"tab_fixture","reason":"Check this page"})),
        call("messages.ask", json!({"question":"Which tray?"})),
        answer("I need the tray label."),
    ]);
    model.then([answer("Tray noted.")]);
    let modules = || -> Vec<Box<dyn Module>> {
        vec![Box::new(module(model.clone())), Box::new(Agents), Box::new(BrowserModule)]
    };
    let k = testkit::kernel(modules()).await;
    let owner = testkit::owner(&k);
    let chat = owner.call("conversations.create", json!({"title":"Tray reports"})).await.unwrap();
    let agent = chat["agent_ids"][0].as_str().unwrap();
    owner.call("agents.update", json!({"id":agent,"autonomy":"autonomous"})).await.unwrap();
    let profile = owner.call("browser.profile_create", json!({"name":"Sample browser"})).await.unwrap();
    owner.call("browser.profile_agents", json!({"id":profile["id"],"agents":[agent]})).await.unwrap();
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO browser_tabs(id,workspace_id,profile_id,agent_id,url,title,state,created_at,updated_at)
             VALUES('tab_fixture',?,?,?,'https://sample.invalid/','waiting_for_owner','agent',?,?)",
            params![owner.workspace()?,profile["id"].as_str().unwrap(),agent,tx.now,tx.now],
        )?;
        Ok(())
    }).unwrap();
    let sent = owner
        .call("messages.send", json!({"conversation_id":chat["id"],"text":"Check the tray"}))
        .await
        .unwrap();
    let run = sent["run_id"].as_str().unwrap();
    testkit::eventually("question after provider exit", || {
        owner
            .read(|db| Ok(db.query_row("SELECT state='waiting' FROM runs WHERE id=?", [run], |r| r.get(0))?))
            .unwrap()
    })
    .await;
    let list = json!({"conversation_id":chat["id"]});
    let handoffs = owner.call("browser.chat_handoffs", list.clone()).await.unwrap();
    assert_eq!(handoffs[0]["state"], "asked");
    assert_eq!(handoffs[0]["live"], false);
    let k = testkit::open(testkit::power_cut(&k).home(&k).await, Clock::manual(testkit::START), modules());
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    assert_eq!(owner.call("browser.chat_handoffs", list.clone()).await.unwrap(), handoffs);
    let parts = owner.call("messages.list", list.clone()).await.unwrap();
    let parts: Vec<_> =
        parts.as_array().unwrap().iter().flat_map(|m| m["parts"].as_array().unwrap()).collect();
    let step = parts.iter().find(|p| p["name"] == "browser.ask_person").unwrap();
    assert_eq!(step["state"], "done", "the request was made, the card owns handoff state");
    let question = parts.iter().find(|p| p["type"] == "question").unwrap();
    let take = json!({
        "tab":"tab_fixture",
        "handoff":{"conversation_id":chat["id"], "request":handoffs[0]["request"]}
    });
    assert_eq!(owner.call("browser.take", take).await.unwrap_err().code, Code::Conflict);
    owner.call("browser.close", json!({"tab":"tab_fixture"})).await.unwrap();
    assert_eq!(owner.call("browser.chat_handoffs", list).await.unwrap(), json!([]));
    assert_eq!(model.seen().len(), 1);
    owner.call("messages.answer", json!({"id":question["id"],"answer":"Blue"})).await.unwrap();
    testkit::eventually("one answer", || {
        owner
            .read(|db| Ok(db.query_row("SELECT state='done' FROM runs WHERE id=?", [run], |r| r.get(0))?))
            .unwrap()
    })
    .await;
    assert_eq!(model.seen().len(), 2);
    assert_eq!(model.last().unwrap().run_id, run);
    k.shutdown().await;
}
