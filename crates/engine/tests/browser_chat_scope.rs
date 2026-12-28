//! Real chat operations, persisted tab fixtures. No workers, browser or provider calls.
use chausar_agents::Agents;
use chausar_browser::{BrowserModule, hub::Hub};
use chausar_kernel::{Actor, Clock, Code, Ctx, Home, Kernel, rusqlite::params, testkit};
use chausar_providers::manage::Providers;
use serde_json::{Value, json};

fn engine(home: Home) -> Kernel {
    testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![Box::new(Providers::known(&[])), Box::new(Agents), Box::new(BrowserModule)],
    )
}

async fn ok(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn turn(owner: &Ctx, chat: &Value) -> Ctx {
    let id = chat["agent_ids"][0].as_str().unwrap();
    let sent = ok(
        owner,
        "messages.send",
        json!({
            "conversation_id":chat["id"],"to":[id],
            "text":"Use only browser tab tab_channel for this request. If it is unavailable, ask me."
        }),
    )
    .await;
    owner.k.ctx(
        Actor::Agent { agent_id: id.into(), run_id: sent["run_id"].as_str().unwrap().into() },
        owner.workspace().ok(),
    )
}

#[tokio::test]
async fn channel_discussion_and_messaging_tabs_stay_private_even_with_the_same_agent_and_profile() {
    let k = engine(testkit::temp_home());
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let main = ok(&owner, "conversations.create", json!({})).await;
    let agent = main["agent_ids"][0].as_str().unwrap();
    ok(&owner, "agents.update", json!({"id":agent,"autonomy":"autonomous"})).await;
    let side = ok(&owner, "conversations.create", json!({"parent_id":main["id"]})).await;
    let channel = ok(&owner, "conversations.create", json!({"kind":"group"})).await;
    let discussion =
        ok(&owner, "conversations.discuss", json!({"channel_id":channel["id"],"title":"Delivery"})).await;
    let inbox =
        ok(&owner, "conversations.create", json!({"about":{"type":"inbox_person","id":"sample"}})).await;
    let private = turn(&owner, &main).await;
    let beside = turn(&owner, &side).await;
    let team = turn(&owner, &channel).await;
    let topic = turn(&owner, &discussion).await;
    let messaging = turn(&owner, &inbox).await;
    k.db().write(|tx| {
        tx.execute("INSERT INTO browser_profiles(id,workspace_id,name,kind,headless,created_at,updated_at)
                    VALUES('shared',?,'Sample','shared',1,0,0)",[ws])?;
        for (tab,chat,isolated) in [("tab_main",&main,false),("tab_side",&side,false),("tab_channel",&channel,true),("tab_topic",&discussion,true),("tab_inbox",&inbox,true)] {
            tx.execute("INSERT INTO browser_tabs(id,workspace_id,profile_id,agent_id,url,title,state,created_at,updated_at,conversation_id,chat_isolated)
                VALUES(?1,?2,'shared',?3,'https://sample.invalid/',?1,'agent',0,0,?4,?5)",params![tab,ws,agent,chat["id"].as_str().unwrap(),isolated])?;
            tx.execute("INSERT INTO browser_history(tab_id,workspace_id,url,title,at) VALUES(?1,?2,'https://sample.invalid/',?1,0)",[tab,ws])?;
            tx.execute("INSERT INTO browser_downloads(id,tab_id,workspace_id,url,name,state,created_at,updated_at) VALUES(?1,?1,?2,'https://sample.invalid/',?1,'failed',0,0)",[tab,ws])?;
            tx.execute("INSERT INTO browser_steps(tab_id,workspace_id,action,url,actor,at) VALUES(?1,?2,'{}','https://sample.invalid/','owner',0)",[tab,ws])?;
            tx.execute("INSERT INTO browser_held(id,workspace_id,profile_id,tab_id,site,what,shape,press,state,tries,created_at,updated_at)
                VALUES(?1,?2,'shared',?1,'sample.invalid','submit',?1,'','held',1,1,1)",[tab,ws])?;
        }
        Ok(())
    }).unwrap();
    for (c, visible) in [
        (&private, vec!["tab_main", "tab_side"]),
        (&beside, vec!["tab_main", "tab_side"]),
        (&team, vec!["tab_channel"]),
        (&topic, vec!["tab_topic"]),
        (&messaging, vec!["tab_inbox"]),
    ] {
        for op in
            ["browser.tabs", "browser.history", "browser.downloads", "browser.recordings", "browser.held"]
        {
            let rows = ok(c, op, json!({})).await;
            assert_eq!(rows.as_array().unwrap().len(), visible.len(), "{op} {rows}");
            for tab in &visible {
                assert!(rows.to_string().contains(*tab), "{op} {rows}");
            }
        }
    }
    for op in ["browser.tab", "browser.steps", "browser.annotations", "browser.close", "browser.ask_person"] {
        let mut input = json!({"tab":"tab_channel"});
        if op == "browser.ask_person" {
            input["reason"] = json!("Review");
        }
        assert_eq!(topic.call(op, input).await.unwrap_err().code, Code::Denied, "{op}");
    }
    assert_eq!(ok(&owner, "browser.tabs", json!({})).await.as_array().unwrap().len(), 5);
    let mention = json!({"conversation_id":main["id"],"text":"Check this tab","browser_tab":"tab_channel","to":[agent],"expected_agents":[agent]});
    assert!(private.call("messages.send", mention.clone()).await.is_err());
    // Sending a stale mention must neither commit a message nor wake a browser.
    let history = json!({"conversation_id":main["id"]});
    let before = ok(&owner, "messages.list", history.clone()).await;
    assert!(owner.call("messages.send", mention).await.is_err());
    assert_eq!(ok(&owner, "messages.list", history).await, before);
    assert!(Hub::of(&k).unwrap().running_profiles().is_empty());
    // Simulate a previously accepted selection. Only the chosen chat can read
    // this tab after restart, even though personal tabs normally travel together.
    k.db()
        .write(|tx| {
            assert_eq!(
                tx.query_row("SELECT count(*) FROM browser_tab_shares", [], |r| r.get::<_, i64>(0))?,
                0
            );
            tx.execute(
                "INSERT INTO browser_tab_shares(workspace_id,tab_id,conversation_id,agent_id,chat_isolated)
                    VALUES(?,'tab_channel',?,?,0)",
                params![ws, main["id"].as_str().unwrap(), agent],
            )?;
            Ok(())
        })
        .unwrap();
    let home = Home::new(k.home().root());
    k.shutdown().await;
    let reopened = engine(home);
    let allowed = reopened.ctx(private.actor.clone(), Some(ws));
    let denied = reopened.ctx(beside.actor.clone(), Some(ws));
    let input = json!({"tab":"tab_channel"});
    assert_eq!(ok(&allowed, "browser.tab", input.clone()).await["id"], "tab_channel");
    assert_eq!(denied.call("browser.tab", input.clone()).await.unwrap_err().code, Code::Denied);
    assert_eq!(ok(&allowed, "browser.close", input.clone()).await["state"], "closed");
    assert_eq!(allowed.call("browser.tab", input).await.unwrap_err().code, Code::Denied);
    assert!(Hub::of(&reopened).unwrap().running_profiles().is_empty());
    reopened.shutdown().await;
}
