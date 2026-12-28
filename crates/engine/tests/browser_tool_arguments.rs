//! Scripted model calls through the real agent toolbox and browser module. Stored tabs and
//! unanswered approvals exercise dispatch without launching a browser or using a connection.

use chausar_agents::Agents;
use chausar_browser::{BrowserModule, hub::Hub};
use chausar_kernel::{Code, Ctx, Kernel, rusqlite::params, testkit};
use chausar_providers::testkit::{Scripted, answer, call};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn fixture() -> (Kernel, Ctx, Arc<Scripted>, String) {
    let model = Scripted::new([]);
    let k = testkit::kernel(vec![
        Box::new(chausar_providers::testkit::module(model.clone())),
        Box::new(Agents),
        Box::new(BrowserModule),
    ])
    .await;
    let owner = testkit::owner(&k);
    let agent = op(&owner, "agents.lead", json!({})).await["id"].as_str().unwrap().to_owned();
    let other = op(&owner, "agents.create", json!({"name":"Another agent"})).await;
    let elsewhere =
        op(&owner, "workspaces.create", json!({"name":"Another workspace","kind":"business"})).await;
    let ws = owner.workspace().unwrap();
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO browser_profiles(id,workspace_id,name,kind,agent_id,headless,created_at,updated_at)
             VALUES('profile_local',?1,'Local sample','agent',?2,1,0,0),
                   ('profile_other',?1,'Other sample','agent',?3,1,0,0),
                   ('profile_elsewhere',?4,'Elsewhere sample','shared',NULL,1,0,0)",
            params![ws, agent, other["id"].as_str().unwrap(), elsewhere["id"].as_str().unwrap()],
        )?;
        tx.execute(
            "INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,created_at,updated_at)
             VALUES('tab_local',?1,'profile_local','https://sample.invalid/','Local sample','agent',0,0),
                   ('tab_held',?1,'profile_local','https://sample.invalid/held','Held sample','person',0,0),
                   ('tab_other',?1,'profile_other','https://sample.invalid/other','Other sample','agent',0,0),
                   ('tab_elsewhere',?2,'profile_elsewhere','https://sample.invalid/stay','Elsewhere sample','agent',0,0)",
            params![ws, elsewhere["id"].as_str().unwrap()],
        )?;
        Ok(())
    }).unwrap();
    (k, owner, model, agent)
}

async fn ask(owner: &Ctx, agent: &str, tools: &[&str], background: bool) -> Value {
    tokio::time::timeout(
        Duration::from_secs(30),
        op(
            owner,
            "agents.ask",
            json!({"agent_id":agent,"prompt":"Check the sample tab","tools":tools,"background":background}),
        ),
    )
    .await
    .expect("scripted run starts or finishes")
}

fn no_page_actions(k: &Kernel) {
    k.db()
        .read(|db| {
            let changes: i64 = db.query_row("SELECT count(*) FROM browser_steps", [], |row| row.get(0))?;
            assert_eq!(changes, 0);
            let tabs: i64 =
                db.query_row("SELECT count(*) FROM browser_tabs WHERE updated_at=0", [], |row| row.get(0))?;
            assert_eq!(tabs, 4);
            Ok(())
        })
        .unwrap();
    assert!(Hub::of(k).unwrap().running_profiles().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn repairs_reach_the_typed_browser_call_and_preserve_scope() {
    let (k, owner, model, agent) = fixture().await;
    op(&owner, "agents.update", json!({"id":agent,"autonomy":"prepare"})).await;
    model.then([
        call("browser.tab", json!({"name":"browser.tab","arguments":{"tabId":"tab_local"}})),
        call("tools.call", json!({"name":"browser.tab","input":{"tab_id":"tab_local"}})),
        call("browser.tab", json!({"tabId":"tab_elsewhere"})),
        call("browser.click", json!({"tab_id":"tab_other","target":"[e912]"})),
        call("browser.snapshot", json!({"tab_id":"tab_held"})),
        call("browser.wait", json!({"tabId":"tab_held","timeoutMs":25,"text":"Sample"})),
        answer("Checked."),
    ]);
    ask(&owner, &agent, &["browser.*"], false).await;
    let results = model.last().unwrap().results;
    for r in &results[..2] {
        assert!(r.as_ref().unwrap().as_str().unwrap().contains("Local sample"), "{r:?}");
    }
    for (r, code) in
        results[2..].iter().zip([Code::NotFound, Code::Denied, Code::NotAllowedNow, Code::NotAllowedNow])
    {
        assert_eq!(r.as_ref().unwrap_err().code, code, "{r:?}");
    }
    assert_eq!(results.len(), 6);

    model.then([
        call("tools.call", json!({"name":"browser.click","input":{"tabId":"tab_local","ref":"[e912]"}})),
        answer("Checked."),
    ]);
    let run = ask(&owner, &agent, &["browser.tab"], false).await;
    let results = model.last().unwrap().results;
    assert_eq!(results[0].as_ref().unwrap_err().code, Code::Denied);
    assert_eq!(op(&owner, "runs.calls", json!({"id":run["run_id"]})).await, json!([]));
    assert_eq!(op(&owner, "approvals.list", json!({})).await, json!([]));
    assert_eq!(
        owner.call("browser.tab", json!({"tabId":"tab_local"})).await.unwrap_err().code,
        Code::InvalidInput
    );
    no_page_actions(&k);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_unambiguous_canonical_actions_reach_browser_approval() {
    let (k, owner, model, agent) = fixture().await;
    op(&owner, "agents.update", json!({"id":agent,"autonomy":"suggest"})).await;
    let invalid = [
        ("browser.click", json!({"tab":"tab_held","tabId":"tab_local","ref":"e912"})),
        ("browser.click", json!({"tabId":"tab_held","ref":"e912","target":{"ref":"e913"}})),
        ("browser.click", json!({"tabId":"tab_held","target":"#continue"})),
        ("browser.click", json!({"tabId":"tab_held","target":"[e912] button \"Continue\""})),
        ("browser.click", json!({"tabId":"tab_held","target":{"ref":"e912","revision":3}})),
        ("browser.click", json!({"tabId":"tab_held","ref":"e912","x":1,"y":2})),
        ("browser.click", json!({"tabId":"tab_held","x":1})),
        ("browser.click", json!({"name":"browser.type","arguments":{"tab":"tab_held","ref":"e912"}})),
        ("browser.click", json!({"name":"browser.click","arguments":["tab_held","e912"]})),
        (
            "browser.type",
            json!({"tabId":"tab_held","ref":"e912","text":"Sample","clear":true,"replace":false}),
        ),
        ("browser.type", json!({"tabId":"tab_held","ref":"e912","text":"Sample","replace":"false"})),
        ("browser.type", json!({"tabId":"tab_held","ref":"[e912]","text":"Sample","submit":"true"})),
        ("browser.type", json!({"tabId":"tab_held","ref":"[e912]","text":"Sample","script":"doSomething()"})),
        ("browser.wait", json!({"tabId":"tab_held","state":"attached","timeoutMs":25})),
        ("browser.open", json!({"url":"https://sample.invalid/","tabId":"tab_held"})),
        ("browser.pay", json!({"tabId":"tab_held","do":"click","ref":"e912"})),
    ];
    let count = invalid.len();
    model.then(invalid.into_iter().map(|(tool, input)| call(tool, input)).chain([answer("Checked.")]));
    let run = ask(&owner, &agent, &["browser.*"], false).await;
    let results = model.last().unwrap().results;
    assert_eq!(results.len(), count);
    assert_eq!(results[0].as_ref().unwrap_err().data, Some(json!({"field":"tab","alias":"tabId"})));
    assert_eq!(results[2].as_ref().unwrap_err().data, Some(json!({"field":"target"})));
    assert_eq!(results[7].as_ref().unwrap_err().data, Some(json!({"field":"arguments"})));
    for r in &results {
        assert_eq!(r.as_ref().unwrap_err().code, Code::InvalidInput, "{r:?}");
    }
    assert_eq!(op(&owner, "runs.calls", json!({"id":run["run_id"]})).await, json!([]));
    assert_eq!(op(&owner, "approvals.list", json!({})).await, json!([]));
    no_page_actions(&k);

    model.then([
        call("browser.click", json!({"tab_id":"tab_held","target":" [e912] "})),
        call("tools.call", json!({"name":"browser.type","input":{"tabId":"tab_held","target":{"ref":"e913"},"text":" linen ","replace":false}})),
        answer("Waiting for review."),
    ]);
    let run = ask(&owner, &agent, &["browser.*"], true).await;
    testkit::eventually("browser approval wait", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT state='waiting' FROM runs WHERE id=?",
                    [run["run_id"].as_str().unwrap()],
                    |row| row.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
    let results = model.last().unwrap().results;
    assert_eq!(results.len(), 2);
    for (r, tool, input) in [
        (&results[0], "browser.click", json!({"tab":"tab_held","ref":"e912"})),
        (&results[1], "browser.type", json!({"tab":"tab_held","ref":"e913","text":" linen ","clear":false})),
    ] {
        let result = r.as_ref().unwrap();
        assert_eq!(result["status"], "waiting_for_owner");
        let id = result["approval_id"].as_str().unwrap();
        let saved = k.db().read(|db| chausar_kernel::approval::get(db, id)).unwrap();
        assert_eq!(saved.tool, tool);
        assert_eq!(saved.input, input);
    }
    no_page_actions(&k);
    k.shutdown().await;
}
