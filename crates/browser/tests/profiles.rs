//! What the owner keeps in the browser screens: profiles with the agents allowed to use them,
//! forgetting one with its sign-ins, and recordings. No Chrome is started: only records and folders.

use chausar_browser::BrowserModule;
use chausar_browser::model::ProfileKind;
use chausar_files::FilesModule;
use chausar_kernel::{Actor, Autonomy, Code, Kernel, Module, Setup, testkit};
use rusqlite::params;
use serde_json::{Value, json};

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let l = self.0;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

async fn kernel(level: Autonomy) -> Kernel {
    testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(BrowserModule), Box::new(Level(level))])
        .await
}
async fn owner(k: &Kernel, op: &str, input: Value) -> chausar_kernel::Result<Value> {
    testkit::owner(k).call(op, input).await
}
const LEVELS: [Autonomy; 4] =
    [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous];

fn tab_in(k: &Kernel, id: &str, profile: &str) {
    let ws = testkit::first_workspace(k);
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,created_at,updated_at) VALUES(?,?,?,'https://shop.example/inbox','Inbox','agent',0,0)",
                params![id, ws, profile],
            )?;
            Ok(())
        })
        .unwrap();
}
fn steps_in(k: &Kernel, tab: &str, ops: &[(&str, Value)]) {
    let ws = testkit::first_workspace(k);
    k.db()
        .write(|tx| {
            for (n, (op, input)) in ops.iter().enumerate() {
                tx.execute(
                    "INSERT INTO browser_steps(tab_id,workspace_id,action,url,actor,at) VALUES(?,?,?,?,'agent:agt_1',?)",
                    params![tab, ws, json!({"op": op, "input": input}).to_string(), "https://shop.example/", 1000 + n as i64],
                )?;
            }
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn a_profile_is_made_renamed_and_given_to_chosen_agents() {
    let k = kernel(Autonomy::Prepare).await;
    let made = owner(&k, "browser.profile_create", json!({"name": "Bank"})).await.unwrap();
    let id = made["id"].as_str().unwrap();
    let rename =
        owner(&k, "browser.profile_update", json!({"id": id, "name": "  Accounts  "})).await.unwrap();
    assert_eq!(rename["restarted"], false);
    let show = owner(&k, "browser.profile_update", json!({"id": id, "headless":false})).await.unwrap();
    assert_eq!(show["restarted"], true);
    let again = owner(&k, "browser.profile_update", json!({"id": id, "headless":false})).await.unwrap();
    assert_eq!(again["restarted"], false);
    let missing =
        owner(&k, "browser.profile_update", json!({"id":"missing", "headless":false})).await.unwrap_err();
    assert_eq!(missing.code, Code::NotFound);
    assert_eq!(
        owner(&k, "browser.profile_update", json!({"id": id, "name": " "})).await.unwrap_err().code,
        Code::InvalidInput
    );
    owner(&k, "browser.profile_agents", json!({"id": id, "agents": ["agt_2", "agt_1", "agt_1"]}))
        .await
        .unwrap();
    let list = owner(&k, "browser.profiles", json!({})).await.unwrap();
    assert_eq!(list[0]["name"], "Accounts");
    assert_eq!(list[0]["agents"], json!(["agt_1", "agt_2"]));
    owner(&k, "browser.profile_agents", json!({"id": id, "agents": []})).await.unwrap();
    assert_eq!(owner(&k, "browser.profiles", json!({})).await.unwrap()[0]["agents"], json!([]));
    // Only a profile the owner made can be limited to chosen agents.
    owner(&k, "browser.tabs", json!({})).await.unwrap();
    let e = owner(&k, "browser.profile_agents", json!({"id": "bprof_nope", "agents": []})).await.unwrap_err();
    assert_eq!(e.code, Code::NotFound);
}

#[tokio::test]
async fn a_browser_approval_names_the_chosen_login_without_opening_anything() {
    let k = kernel(Autonomy::Suggest).await;
    let agent = testkit::agent(&k, "agt_1");
    let input = json!({"url": "https://shop.example/customer?id=one"});
    let (_, before) = agent.facts("browser.open", &input).await.unwrap();
    assert_eq!(before.account.as_deref(), Some("Shared"));
    owner(&k, "browser.profile_default_set", json!({"agent":"agt_1","choice":"own","expected":"shared"}))
        .await
        .unwrap();
    let (_, after) = agent.facts("browser.open", &input).await.unwrap();
    assert_ne!(after.account, before.account);
    assert_ne!(after.content, before.content);
    assert_eq!(owner(&k, "browser.profiles", json!({})).await.unwrap(), json!([]));
    assert_eq!(owner(&k, "browser.tabs", json!({})).await.unwrap(), json!([]));
    let profile = owner(&k, "browser.profile_create", json!({"name":"Store"})).await.unwrap();
    let id = &profile["id"];
    owner(&k, "browser.profile_agents", json!({"id":id,"agents":["agt_1"]})).await.unwrap();
    owner(&k, "browser.profile_default_set", json!({"agent":"agt_1","choice":id,"expected":"own"}))
        .await
        .unwrap();
    let (_, named) = agent.facts("browser.open", &input).await.unwrap();
    assert!(named.account.as_deref().unwrap().starts_with("Store ("));
    assert_ne!(after.content, named.content);
    owner(&k, "browser.profile_agents", json!({"id":id,"agents":[]})).await.unwrap();
    let (_, denied) = agent.facts("browser.open", &input).await.unwrap();
    assert!(denied.unread.is_some());
    assert!(denied.account.is_none());
}

#[tokio::test]
async fn an_agent_uses_only_the_profiles_it_was_given_at_every_level() {
    for level in LEVELS {
        let k = kernel(level).await;
        let id = owner(&k, "browser.profile_create", json!({"name": "Bank"})).await.unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        tab_in(&k, "tab_bank", &id);
        let agent = testkit::agent(&k, "agt_1");

        // Not given: neither a new tab in it nor a look at a tab that is already open in it.
        let opened = agent.call("browser.open", json!({"url": "https://shop.example/", "profile": id})).await;
        assert!(opened.is_err(), "{level:?}: an agent opened a page in a profile it was not given");
        if let Err(e) = opened
            && e.code == Code::ApprovalRequired
        {
            let ask = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap().to_string();
            owner(
                &k,
                "approvals.answer",
                json!({"id": ask, "seen": chausar_kernel::testkit::seen(&ask), "approve": true}),
            )
            .await
            .unwrap();
        }
        for op in [
            "browser.snapshot",
            "browser.read",
            "browser.reader",
            "browser.screenshot",
            "browser.click",
            "browser.annotate",
        ] {
            let r = agent.call(op, json!({"tab": "tab_bank"})).await;
            assert!(r.is_err(), "{level:?}: {op} reached a tab in a profile the agent was not given");
            if let Err(e) = &r {
                assert!(matches!(e.code, Code::Denied | Code::ApprovalRequired), "{level:?} {op}: {e:?}");
            }
            // Below Autonomous the owner may be asked first. Whatever they answer, it is refused.
            if let Err(e) = r
                && e.code == Code::ApprovalRequired
            {
                let ask = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap().to_string();
                owner(
                    &k,
                    "approvals.answer",
                    json!({"id": ask, "seen": chausar_kernel::testkit::seen(&ask), "approve": true}),
                )
                .await
                .unwrap();
            }
        }
        // Give anything approved above time to run, and refuse.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let tabs: i64 = k
            .db()
            .read(|c| {
                Ok(c.query_row("SELECT count(*) FROM browser_tabs WHERE profile_id=?", [&id], |r| r.get(0))?)
            })
            .unwrap();
        assert_eq!(tabs, 1, "{level:?}: no new tab was made in it");
        assert!(
            !chausar_browser::hub::Hub::of(&k).unwrap().is_running(&id),
            "{level:?}: its browser was started"
        );

        // The rule itself, by who asks: given to agt_1 only.
        owner(&k, "browser.profile_agents", json!({"id": id, "agents": ["agt_1"]})).await.unwrap();
        let may = |ctx: &chausar_kernel::Ctx| {
            chausar_browser::profiles::may_use(ctx, &id, ProfileKind::Named, None)
        };
        assert!(may(&agent).is_ok());
        assert_eq!(may(&testkit::agent(&k, "agt_2")).unwrap_err().code, Code::Denied);
        assert!(may(&testkit::owner(&k)).is_ok());
        let flow = k.ctx(
            Actor::Workflow { workflow_id: "wf_1".into(), run_id: "run_1".into(), step: None, reach: None },
            Some(&testkit::first_workspace(&k)),
        );
        assert_eq!(
            may(&flow).unwrap_err().code,
            Code::Denied,
            "{level:?}: a workflow borrowed a named profile"
        );
        // Another agent's own profile is not for anyone else; the shared one is for everyone.
        assert!(
            chausar_browser::profiles::may_use(&agent, "bprof_x", ProfileKind::Agent, Some("agt_1")).is_ok()
        );
        assert!(
            chausar_browser::profiles::may_use(&agent, "bprof_x", ProfileKind::Agent, Some("agt_2")).is_err()
        );
        assert!(chausar_browser::profiles::may_use(&flow, "bprof_s", ProfileKind::Shared, None).is_ok());
        // Agents cannot change who may use what, make, rename or forget a profile.
        for (op, input) in [
            ("browser.profile_agents", json!({"id": id, "agents": ["agt_1", "agt_9"]})),
            ("browser.profile_create", json!({"name": "Mine"})),
            ("browser.profile_update", json!({"id": id, "name": "Mine"})),
            ("browser.profile_default_set", json!({"agent":"agt_1","choice":"own","expected":"shared"})),
            ("browser.profile_default", json!({"agent":"agt_1"})),
            ("browser.profile_forget", json!({"id": id})),
            ("browser.recording_remove", json!({"tab": "tab_bank"})),
        ] {
            assert!(agent.call(op, input).await.is_err(), "{level:?}: an agent used {op}");
        }
        assert_eq!(owner(&k, "browser.profiles", json!({})).await.unwrap()[0]["agents"], json!(["agt_1"]));
    }
}

#[tokio::test]
async fn forgetting_a_profile_removes_its_folder_and_sign_ins_and_nothing_else() {
    let k = kernel(Autonomy::Prepare).await;
    let ws = testkit::first_workspace(&k);
    let keep = owner(&k, "browser.profile_create", json!({"name": "Shop"})).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let gone = owner(&k, "browser.profile_create", json!({"name": "Bank"})).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    for id in [&keep, &gone] {
        let dir = chausar_browser::hub::profile_dir(&k, id).unwrap();
        std::fs::create_dir_all(dir.join("Default")).unwrap();
        std::fs::write(dir.join("Default/Cookies"), "session=abc").unwrap();
    }
    tab_in(&k, "tab_bank", &gone);
    steps_in(&k, "tab_bank", &[("browser.open", json!({"url": "https://bank.example/"}))]);
    owner(&k, "browser.profile_agents", json!({"id": gone, "agents": ["agt_1"]})).await.unwrap();

    let r = owner(&k, "browser.profile_forget", json!({"id": gone})).await.unwrap();
    assert_eq!(r["tabs_closed"], 1);
    assert!(!chausar_browser::hub::profile_dir(&k, &gone).unwrap().exists(), "its sign-ins are gone");
    assert!(chausar_browser::hub::profile_dir(&k, &keep).unwrap().join("Default/Cookies").exists());
    let names: Vec<String> = owner(&k, "browser.profiles", json!({}))
        .await
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().into())
        .collect();
    assert_eq!(names, ["Shop"]);
    let state: String = k
        .db()
        .read(|c| Ok(c.query_row("SELECT state FROM browser_tabs WHERE id='tab_bank'", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(state, "closed");
    let left: i64 = k
        .db()
        .read(|c| Ok(c.query_row("SELECT count(*) FROM browser_profile_agents", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(left, 0);
    // What the owner may still want is kept: the recording of what was done.
    let rec = owner(&k, "browser.recordings", json!({})).await.unwrap();
    assert_eq!(rec[0]["steps"], 1);
    assert_eq!(
        owner(&k, "browser.profile_forget", json!({"id": gone})).await.unwrap_err().code,
        Code::NotFound
    );
    let _ = ws;
}

#[tokio::test]
async fn a_recording_lists_what_was_done_and_what_would_send() {
    let k = kernel(Autonomy::Prepare).await;
    tab_in(&k, "tab_a", "bprof_1");
    tab_in(&k, "tab_b", "bprof_1");
    steps_in(
        &k,
        "tab_a",
        &[
            ("browser.open", json!({"url": "https://shop.example/"})),
            ("browser.type", json!({"target": {"role": "textbox", "name": "Search"}, "text": "tea"})),
            ("browser.send", json!({"do": "click", "target": {"role": "button", "name": "Place order"}})),
        ],
    );
    steps_in(&k, "tab_b", &[("browser.open", json!({"url": "https://other.example/"}))]);
    let v = owner(&k, "browser.recordings", json!({})).await.unwrap();
    let a = v.as_array().unwrap().iter().find(|r| r["tab"] == "tab_a").unwrap();
    assert_eq!((a["steps"].as_u64(), a["consequential"].as_u64()), (Some(3), Some(1)));
    assert_eq!(a["by"], json!(["agent:agt_1"]));
    assert_eq!(a["title"], "Inbox");
    assert_eq!(a["first_url"], "https://shop.example/");
    assert_eq!(v.as_array().unwrap().len(), 2);

    // Removing one recording leaves the other and the tab.
    owner(&k, "browser.recording_remove", json!({"tab": "tab_a"})).await.unwrap();
    let v = owner(&k, "browser.recordings", json!({})).await.unwrap();
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(owner(&k, "browser.steps", json!({"tab": "tab_a"})).await.unwrap(), json!([]));
    assert_eq!(owner(&k, "browser.tab", json!({"tab": "tab_a"})).await.unwrap()["id"], "tab_a");
    assert_eq!(
        owner(&k, "browser.recording_remove", json!({"tab": "tab_a"})).await.unwrap_err().code,
        Code::NotFound
    );
}

#[tokio::test]
async fn granting_and_revoking_a_profile_also_controls_browser_lists_and_saved_work() {
    let k = kernel(Autonomy::Autonomous).await;
    let ws = testkit::first_workspace(&k);
    let bank = owner(&k, "browser.profile_create", json!({"name":"Bank"})).await.unwrap();
    let id = bank["id"].as_str().unwrap();
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO browser_profiles(id,workspace_id,name,kind,headless,created_at,updated_at)
                    VALUES('bprof_shared',?,'Team','shared',1,0,0)",
                [&ws],
            )?;
            Ok(())
        })
        .unwrap();
    for (n, tab, profile) in [(1, "tab_shop", "bprof_shared"), (2, "tab_bank", id)] {
        tab_in(&k, tab, profile);
        steps_in(&k, tab, &[("browser.open", json!({"url":"https://shop.example/"}))]);
        k.db().write(|tx| {
            tx.execute("INSERT INTO browser_history(tab_id,workspace_id,url,title,at)
                VALUES(?1,?2,'https://shop.example/',?1,?3)", params![tab,ws,n])?;
            tx.execute("INSERT INTO browser_downloads(id,tab_id,workspace_id,url,name,state,created_at,updated_at)
                VALUES(?1,?1,?2,'https://shop.example/',?1,'failed',?3,?3)", params![tab,ws,n])?;
            tx.execute("INSERT INTO browser_sites(profile_id, workspace_id, site, account_at,updated_at)
                VALUES(?,?,'shop.example',1,1)", params![profile,ws])?;
            tx.execute("INSERT INTO browser_held(id,workspace_id,profile_id,tab_id,site,what,shape,press,state,tries,created_at,updated_at)
                VALUES(?1,?2,?3,?1,'shop.example','submit','test','','held',1,1,1)",params![tab,ws,profile])?;
            Ok(())
        }).unwrap();
    }
    let agent = testkit::agent(&k, "agt_1");
    let other = testkit::agent(&k, "agt_2");
    let flow = k.ctx(
        Actor::Workflow { workflow_id: "wf_1".into(), run_id: "run_1".into(), step: None, reach: None },
        Some(&ws),
    );
    let lists = [
        "browser.profiles",
        "browser.tabs",
        "browser.history",
        "browser.downloads",
        "browser.recordings",
        "browser.sites",
        "browser.held",
    ];
    for grant in [true, false] {
        let agents = if grant { vec!["agt_1"] } else { vec![] };
        owner(&k, "browser.profile_agents", json!({"id":id,"agents":agents})).await.unwrap();
        for (who, allowed) in [(&agent, grant), (&other, false), (&flow, false)] {
            for op in lists {
                let rows = who.call(op, json!({})).await.unwrap();
                assert_eq!(rows.as_array().unwrap().len(), if allowed { 2 } else { 1 }, "{op} {rows}");
                if !allowed {
                    assert!(!rows.to_string().contains("tab_bank") && !rows.to_string().contains(id));
                }
            }
            for (op, field) in [("browser.history", "tab_id"), ("browser.downloads", "tab")] {
                let rows = who.call(op, json!({"limit":1})).await.unwrap();
                assert_eq!(rows[0][field], if allowed { "tab_bank" } else { "tab_shop" }, "{op} {rows}");
            }
            for op in ["browser.tab", "browser.annotations", "browser.steps", "browser.to_workflow"] {
                let r = who.call(op, json!({"tab":"tab_bank"})).await;
                if allowed {
                    assert!(r.is_ok(), "{op} {r:?}");
                } else {
                    assert_eq!(r.unwrap_err().code, Code::Denied, "{op}");
                }
            }
        }
    }
    // Only the recorder has access to both profiles. A different caller cannot borrow it.
    owner(&k, "browser.profile_agents", json!({"id":id,"agents":["agt_1"]})).await.unwrap();
    for (op, input) in [
        ("browser.ask_person", json!({"tab":"tab_bank","reason":"Check the page"})),
        ("browser.close", json!({"tab":"tab_bank"})),
        ("browser.replay", json!({"from":"tab_shop","into":"tab_bank"})),
    ] {
        let result = other.call(op, input).await.unwrap_err();
        assert_eq!(result.code, Code::Denied, "{op} {result:?}");
    }
    assert_eq!(owner(&k, "browser.tab", json!({"tab":"tab_bank"})).await.unwrap()["state"], "agent");
    assert!(chausar_browser::hub::Hub::of(&k).unwrap().running_profiles().is_empty());
}

#[tokio::test]
async fn history_and_downloads_say_where_things_went() {
    let k = kernel(Autonomy::Prepare).await;
    let ws = testkit::first_workspace(&k);
    let file = owner(&k, "files.write", json!({"path": "Downloads/invoice.pdf", "text": "x"})).await.unwrap();
    k.db()
        .write(|tx| {
            tx.execute("INSERT INTO browser_history(tab_id,workspace_id,url,title,at) VALUES('tab_a',?1,'https://shop.example/cart','Your cart',5)", [&ws])?;
            tx.execute("INSERT INTO browser_downloads(id,tab_id,workspace_id,url,name,file_id,path,state,created_at,updated_at) VALUES('dl_1','tab_a',?1,'https://shop.example/i.pdf','invoice.pdf',?2,'Downloads/invoice.pdf','saved',6,6)", params![ws, file["id"].as_str().unwrap()])?;
            Ok(())
        })
        .unwrap();
    let h = owner(&k, "browser.history", json!({})).await.unwrap();
    assert_eq!(
        (h[0]["title"].as_str(), h[0]["url"].as_str()),
        (Some("Your cart"), Some("https://shop.example/cart"))
    );
    let d = owner(&k, "browser.downloads", json!({})).await.unwrap();
    assert_eq!(d[0]["file_id"], file["id"]);
    assert_eq!(d[0]["path"], "Downloads/invoice.pdf");
    assert_eq!(d[0]["state"], "saved");
    // The file it names is really in the files.
    assert_eq!(
        owner(&k, "files.get", json!({"id": file["id"]})).await.unwrap()["path"],
        "Downloads/invoice.pdf"
    );
}

#[tokio::test]
async fn fixed_network_belongs_to_a_new_profile_and_the_host_owner() {
    for level in LEVELS {
        let k = kernel(level).await;
        let action = "browser.profile_network";
        let input = json!({"name":"Company","proxy":"https://trusted.example:8080"});
        let me = testkit::owner(&k);
        assert!(me.clone().with_paired(true).call(action, input.clone()).await.is_err());
        let agent = testkit::agent(&k, "agt_one");
        assert!(agent.call(action, input.clone()).await.is_err());
        let made = me.call(action, input).await.unwrap();
        let id = made["id"].as_str().unwrap();
        let edit = me
            .call("browser.profile_update", json!({"id":id,"name":"Accounts","network_proxy":null}))
            .await
            .unwrap_err();
        assert_eq!(edit.code, Code::InvalidInput);
        me.call("browser.profile_update", json!({"id":id, "name":"Accounts"})).await.unwrap();
        let all = me.call("browser.profiles", json!({})).await.unwrap();
        assert_eq!(all[0]["network_proxy"], "https://trusted.example:8080");
        assert!(
            !agent.call("browser.profiles", json!({})).await.unwrap().to_string().contains("trusted.example")
        );
        assert!(
            k.db()
                .write(|tx| {
                    tx.execute("UPDATE browser_profiles SET network_proxy=NULL WHERE id=?", [id])?;
                    Ok(())
                })
                .is_err()
        );
    }
}

#[tokio::test]
async fn tab_selection_is_reserved_for_the_owner_and_does_not_open_windows() {
    for level in LEVELS {
        let k = kernel(level).await;
        let id = owner(&k, "browser.profile_create", json!({"name":"Samples","headless":false}))
            .await
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        tab_in(&k, "tab_samples", &id);
        owner(&k, "browser.profile_agents", json!({"id": id, "agents":["agt_1"]})).await.unwrap();
        let op = "browser.select_tab";
        let input = json!({"tab":"tab_samples"});
        let denied = testkit::agent(&k, "agt_1").call(op, input.clone()).await.unwrap_err();
        assert_eq!(denied.code, Code::Denied, "{level:?}: a profile grant cannot select a tab");
        let other = k.ctx(Actor::Owner, Some("another_workspace"));
        assert!(other.call(op, input.clone()).await.is_err());
        owner(&k, op, input).await.unwrap();
        assert!(chausar_browser::hub::Hub::of(&k).unwrap().running_profiles().is_empty());
    }
}

#[tokio::test]
async fn element_picker_is_owner_only_and_never_restores_a_browser() {
    for level in LEVELS {
        let k = kernel(level).await;
        let id = owner(&k, "browser.profile_create", json!({"name": "Test"})).await.unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        tab_in(&k, "tab_stopped", &id);
        owner(&k, "browser.profile_agents", json!({"id":id,"agents":["agt_1"]})).await.unwrap();
        let input = json!({"tab":"tab_stopped"});
        let flow = k.ctx(
            Actor::Workflow { workflow_id: "wf_1".into(), run_id: "run_1".into(), step: None, reach: None },
            Some(&testkit::first_workspace(&k)),
        );
        let paired = |role| {
            k.ctx(
                Actor::Person { device_id: "dev_fixture".into(), role },
                Some(&testkit::first_workspace(&k)),
            )
        };
        for other in [
            testkit::agent(&k, "agt_1"),
            testkit::agent(&k, "agt_2"),
            flow,
            paired(chausar_kernel::Role::Viewer),
            paired(chausar_kernel::Role::Member),
        ] {
            let e = other.call("browser.elements", input.clone()).await.unwrap_err();
            assert_eq!(e.code, Code::Denied, "{level:?}: {e:?}");
        }
        let error = owner(&k, "browser.elements", input).await.unwrap_err();
        assert_eq!(error.code, Code::Conflict);
        assert!(!chausar_browser::hub::Hub::of(&k).unwrap().is_running(&id));
    }
}

#[tokio::test]
async fn site_reset_is_never_delegated_or_restored() {
    for level in LEVELS {
        let k = kernel(level).await;
        let ws = testkit::first_workspace(&k);
        let profile = owner(&k, "browser.profile_create", json!({"name":"Test"})).await.unwrap();
        let id = profile["id"].as_str().unwrap();
        tab_in(&k, "tab_stopped", id);
        owner(&k, "browser.profile_agents", json!({"id":id,"agents":["agt_1"]})).await.unwrap();
        let target = json!({"tab":"tab_stopped","profile_id":id,"profile_name":"Test","origin":"https://shop.example"});
        let reset = json!({"review":{"target":target,"review_id":"invented"},"confirmed":true});
        let paired = |role| k.ctx(Actor::Person { device_id: "dev_fixture".into(), role }, Some(&ws));
        for other in [
            testkit::agent(&k, "agt_1"),
            testkit::agent(&k, "agt_2"),
            k.ctx(
                Actor::Workflow {
                    workflow_id: "wf_1".into(),
                    run_id: "run_1".into(),
                    step: None,
                    reach: None,
                },
                Some(&ws),
            ),
            k.ctx(Actor::system("fixture"), Some(&ws)),
            paired(chausar_kernel::Role::Viewer),
            paired(chausar_kernel::Role::Member),
        ] {
            for (op, input) in [("browser.site_reset_review", &target), ("browser.site_reset", &reset)] {
                let e = other.call(op, input.clone()).await.unwrap_err();
                assert_eq!(e.code, Code::Denied, "{level:?} {op}: {e:?}");
            }
        }
        for (op, input) in [("browser.site_reset_review", target), ("browser.site_reset", reset)] {
            assert!(k.ctx(Actor::Owner, Some("elsewhere")).call(op, input.clone()).await.is_err());
            assert_eq!(owner(&k, op, input).await.unwrap_err().code, Code::Conflict);
        }
        assert!(!chausar_browser::hub::Hub::of(&k).unwrap().is_running(id));
    }
}
