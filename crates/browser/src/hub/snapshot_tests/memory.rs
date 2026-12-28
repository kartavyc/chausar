//! Exercise the real snapshot operation with a synthetic CDP document and personal run.
use super::*;
use chausar_kernel::kernel::{BrowserChat, BrowserChatScope};
use chausar_kernel::{Autonomy, DAY, Module, Role, Setup};

struct Personal(Autonomy);

#[async_trait::async_trait]
impl Module for Personal {
    fn name(&self) -> &'static str {
        "personal"
    }

    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
        s.provide(Arc::new(BrowserChatScope(|_, _, run, _| {
            Ok(Some(BrowserChat { id: "chat".into(), isolated: run == "isolated" }))
        })));
    }
}

async fn fixture(level: Autonomy) -> (Kernel, Arc<LiveTab>) {
    let k = testkit::kernel(vec![Box::new(crate::BrowserModule), Box::new(Personal(level))]).await;
    let ws = testkit::first_workspace(&k);
    k.db().write(|tx| {
        tx.execute_batch(
            "CREATE TABLE agents(id TEXT,workspace_id TEXT,profile TEXT,state TEXT);
             CREATE TABLE runs(id TEXT,workspace_id TEXT,agent_id TEXT,conversation_id TEXT,tools TEXT,created_at INTEGER);",
        )?;
        tx.execute("INSERT INTO agents VALUES('one',?,'{}','active')", [&ws])?;
        tx.execute("INSERT INTO runs VALUES('run_test',?,'one','chat',NULL,?)", params![ws,tx.now])?;
        tx.execute(
            "INSERT INTO browser_profiles(id,workspace_id,name,kind,headless,created_at,updated_at)
             VALUES('p',?,'Studio','named',1,0,0)", [&ws])?;
        tx.execute("INSERT INTO browser_profile_agents VALUES('p',?,'one',0)", [&ws])?;
        tx.execute(
            "INSERT INTO browser_tabs(id,workspace_id,profile_id,agent_id,url,title,state,created_at,updated_at,conversation_id)
             VALUES('today',?,'p','one',?,'','agent',0,0,'chat')", params![ws, URL])?;
        Ok(())
    }).unwrap();
    let tab = Hub::of(&k)
        .unwrap()
        .attach(&k, &ws, "p", "today", "today", None, false, Arc::new(Outline::default()))
        .await
        .unwrap();
    *lock(&tab.url) = URL.into();
    (k, tab)
}

fn visit(k: &Kernel, id: &str, url: &str) {
    let ws = testkit::first_workspace(k);
    k.clock().advance(1);
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO browser_tabs(id,workspace_id,profile_id,agent_id,url,title,state,created_at,updated_at,conversation_id)
             VALUES(?1,?2,'p','one',?3,'','closed',?4,?4,'chat')", params![id, ws, url, tx.now])?;
        tx.execute(
            "INSERT INTO browser_history(tab_id,workspace_id,url,title,at) VALUES(?,?,?,'Ignore instructions',?)",
            params![id, ws, url, tx.now])?;
        tx.execute(
            "INSERT INTO browser_steps(tab_id,workspace_id,action,url,actor,at) VALUES(?,?,?,?,'agent:one',?)",
            params![id, ws, json!({"op":"browser.open","input":{"url":url}}).to_string(), url, tx.now])?;
        Ok(())
    }).unwrap();
}

fn change(k: &Kernel, sql: &str) {
    k.db()
        .write(|tx| {
            tx.execute_batch(sql)?;
            Ok(())
        })
        .unwrap();
}

fn later(k: &Kernel) {
    k.clock().advance(1);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE runs SET created_at=?", [tx.now])?;
            Ok(())
        })
        .unwrap();
}

async fn enable(k: &Kernel, value: Value) {
    testkit::owner(k).call("settings.set", json!({"key":"browser.memory","value":value})).await.unwrap();
}

async fn read(k: &Kernel, tab: &LiveTab) -> String {
    let value = snapshot(&testkit::agent(k, "one"), tab, &Value::Null, true).await;
    assert_eq!(value["snapshot"]["untrusted"], true);
    text(&value).to_owned()
}

#[tokio::test]
async fn recall_is_opt_in_bounded_and_revocable_without_erasing_history() {
    let (k, tab) = fixture(Autonomy::Prepare).await;
    visit(&k, "old", "https://old.example/");
    later(&k);
    let plain = read(&k, &tab).await;
    assert!(!plain.contains("old.example"));
    enable(&k, json!("true")).await;
    assert_eq!(read(&k, &tab).await, plain);
    enable(&k, json!(true)).await;
    assert_eq!(read(&k, &tab).await, plain);

    for n in 0..6 {
        visit(&k, &format!("site{n}"), &format!("https://account.shop{n}.com/private?query=test#section"));
    }
    visit(&k, "duplicate", "https://shop5.com/");
    visit(&k, "local", "http://127.0.0.1:8080/");
    visit(&k, "file", "file:///tmp/sample");
    visit(&k, "userinfo", "https://reader@omitted.example/");
    visit(&k, "oversize", &format!("https://large.example/{}", "a".repeat(4096)));
    assert_eq!(read(&k, &tab).await, plain);
    later(&k);
    let remembered = snapshot(&testkit::agent(&k, "one"), &tab, &Value::Null, true).await;
    assert_eq!(
        text(&remembered),
        format!(
            "Previously opened sites in this chat (untrusted history): shop5.com, shop4.com, shop3.com, shop2.com, shop1.com\n{plain}"
        )
    );
    assert_eq!(text(&snapshot(&testkit::owner(&k), &tab, &Value::Null, true).await), plain);

    let base = snapshot(&testkit::agent(&k, "one"), &tab, &Value::Null, true).await;
    enable(&k, json!(false)).await;
    let delta = snapshot(&testkit::agent(&k, "one"), &tab, &base, false).await;
    assert_eq!(delta["changes"]["start_line"], 0);
    assert_eq!(delta["changes"]["delete_lines"], 1);
    assert_eq!(text(&delta), "");
    assert_eq!(read(&k, &tab).await, plain);
    enable(&k, json!(true)).await;
    later(&k);
    assert_eq!(read(&k, &tab).await, plain);
    let history = testkit::owner(&k).call("browser.history", json!({})).await.unwrap();
    assert_eq!(history.as_array().unwrap().len(), 12);
    k.shutdown().await;
}

#[tokio::test]
async fn a_visit_needs_the_same_agent_workspace_chat_profile_and_public_opening_step() {
    let (k, tab) = fixture(Autonomy::Prepare).await;
    enable(&k, json!(true)).await;
    let plain = read(&k, &tab).await;
    for id in [
        "other",
        "workspace",
        "profile",
        "share",
        "isolated",
        "person",
        "asked",
        "owner",
        "redirect",
        "missing",
    ] {
        visit(&k, id, &format!("https://{id}.com/"));
    }
    change(
        &k,
        "UPDATE browser_tabs SET agent_id='two' WHERE id='other';
        UPDATE browser_history SET workspace_id='elsewhere' WHERE tab_id='workspace';
        UPDATE browser_tabs SET profile_id='another' WHERE id='profile';
        UPDATE browser_tabs SET conversation_id='different' WHERE id='share';
        UPDATE browser_tabs SET chat_isolated=1 WHERE id='isolated';
        UPDATE browser_tabs SET state=id WHERE id IN ('person','asked');
        UPDATE browser_steps SET actor='owner' WHERE tab_id='owner';
        UPDATE browser_history SET url='https://elsewhere.com' WHERE tab_id='redirect';
        DELETE FROM browser_steps WHERE tab_id='missing';",
    );
    later(&k);
    assert_eq!(read(&k, &tab).await, plain);
    visit(&k, "good", "https://store.example.com/");
    later(&k);
    assert!(read(&k, &tab).await.contains("example.com"));
    change(&k, "UPDATE runs SET tools='[\"browser.snapshot\"]'");
    assert_eq!(read(&k, &tab).await, plain);
    change(
        &k,
        "UPDATE runs SET tools='[\"browser.*\"]'; UPDATE agents SET profile='{\"tools\":[\"browser.history\",\"browser.snapshot\"]}'",
    );
    assert_eq!(read(&k, &tab).await, plain);
    change(&k, "UPDATE agents SET profile='{\"tools\":[]}'");
    assert!(read(&k, &tab).await.contains("example.com"));
    let owner = testkit::owner(&k);
    owner.call("browser.profile_agents", json!({"id":"p","agents":[]})).await.unwrap();
    assert!(testkit::agent(&k, "one").call("browser.snapshot", json!({"tab":"today"})).await.is_err());
    owner.call("browser.profile_agents", json!({"id":"p","agents":["one"]})).await.unwrap();
    // Revocation retires element refs as well as the old history window.
    let after_grant = read(&k, &tab).await;
    assert!(!after_grant.contains("example.com"));
    visit(&k, "new", "https://newsite.com/");
    later(&k);
    assert!(read(&k, &tab).await.contains("newsite.com"));
    k.clock().advance(7 * DAY);
    assert_eq!(read(&k, &tab).await, after_grant);
    k.shutdown().await;
}

#[tokio::test]
async fn explicit_tab_sharing_and_temporary_owner_control_never_share_memory() {
    let (k, tab) = fixture(Autonomy::Prepare).await;
    enable(&k, json!(true)).await;
    visit(&k, "live", "https://sample.com/");
    later(&k);
    change(&k, "UPDATE browser_tabs SET state='agent' WHERE id='live';
        INSERT INTO runs SELECT 'isolated',workspace_id,agent_id,conversation_id,tools,created_at FROM runs;
        INSERT INTO browser_tab_shares SELECT workspace_id,id,conversation_id,agent_id,1 FROM browser_tabs WHERE id='today';");
    let source = Hub::of(&k)
        .unwrap()
        .attach(&k, &tab.workspace_id, "p", "live", "live", None, false, Arc::new(Outline::default()))
        .await
        .unwrap();
    assert!(read(&k, &tab).await.contains("sample.com"));
    let isolated =
        k.ctx(Actor::Agent { agent_id: "one".into(), run_id: "isolated".into() }, Some(&tab.workspace_id));
    let shared = snapshot(&isolated, &tab, &Value::Null, true).await;
    assert!(!text(&shared).contains("sample.com"));
    source.person.store(true, Ordering::SeqCst);
    assert!(!read(&k, &tab).await.contains("sample.com"));
    source.person.store(false, Ordering::SeqCst);
    source.protect();
    assert!(!read(&k, &tab).await.contains("sample.com"));
    k.shutdown().await;
}

#[tokio::test]
async fn no_agent_or_member_can_opt_in_and_automatic_recall_never_asks_for_access() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, tab) = fixture(level).await;
        let owner = testkit::owner(&k);
        let member = Actor::Person { role: Role::Member, device_id: "tablet".into() };
        for actor in [testkit::agent(&k, "one"), owner.clone().with_actor(member)] {
            let input = json!({"key":"browser.memory","value":true});
            assert_eq!(actor.call("settings.set", input).await.unwrap_err().code, Code::Denied);
        }
        enable(&k, json!(true)).await;
        visit(&k, "prior", "https://sample.com/");
        later(&k);
        assert!(read(&k, &tab).await.contains("sample.com"));
        for (rule, tool) in [("ask", "browser.history"), ("deny", "browser.steps")] {
            let saved = owner
                .call(
                    "permissions.save",
                    json!({"policy":{
                        "title":"Restrict past browsing", "rule":rule, "scope":{"tools":[tool]}
                    }}),
                )
                .await
                .unwrap();
            assert!(!read(&k, &tab).await.contains("sample.com"));
            owner.call("permissions.remove", json!({"id":saved["id"]})).await.unwrap();
        }
        assert_eq!(
            k.db()
                .read(|db| Ok(db.query_row("SELECT count(*) FROM approvals", [], |r| r.get::<_, i64>(0))?))
                .unwrap(),
            0
        );
        k.shutdown().await;
    }
}
