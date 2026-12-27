//! Real kernel and workspace calendar, with the minimum agent table normally
//! supplied by agents. No provider, external account or network.
use chausar_business::{Business, initiative::HomeUpdateMachine};
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, DAY, HOUR, Module, Role, Setup, machine, testkit};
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

async fn call(c: &Ctx, name: &str, i: Value) -> Value {
    c.call(name, i).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}
async fn home(c: &Ctx, r: i64) -> Value {
    call(c, "briefings.updates", json!({"expected":r})).await
}
async fn choose(c: &Ctx, r: i64, agent: &str, daily: i64) -> Value {
    call(c, "briefings.primary_save", json!({"expected":r,"agent_id":agent,"daily":daily})).await
}
async fn due(c: &Ctx, title: &str) -> Value {
    call(c, "objects.create", json!({"type":"commitment","fields":{"title":title,"due_on":"2026-01-05"}}))
        .await
}
fn add_team(c: &Ctx) {
    let ws = c.workspace().unwrap();
    c.write(|tx|{
        tx.execute_batch("CREATE TABLE agents(id TEXT PRIMARY KEY,workspace_id TEXT,state TEXT,hidden INTEGER,profile TEXT DEFAULT '{}')")?;
        for agent in ["agt_one","agt_two"] {
            tx.execute("INSERT INTO agents(id,workspace_id,state,hidden) VALUES(?,?,'active',0)",[agent,ws])?;
        }
        tx.execute("INSERT INTO agents(id,workspace_id,state,hidden) VALUES('agt_other','elsewhere','active',0)",[])?;
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn one_workspace_budget_survives_concurrent_windows_restart_agent_change_and_rollback() {
    assert!(machine::describe::<HomeUpdateMachine>().audit().is_empty());
    let folder = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(folder.clone(), clock.clone(), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    add_team(&c);
    for title in ["Proof", "Estimate", "Packing", "Last"] {
        due(&c, title).await;
    }
    assert_eq!(home(&c, 0).await, json!([]));
    choose(&c, 0, "agt_one", 1).await;
    let (a, b) = tokio::join!(home(&c, 1), home(&c, 1));
    assert_eq!(a, b);
    assert_eq!(a.as_array().unwrap().len(), 1);
    k.shutdown().await;
    let k = testkit::open(folder, clock.clone(), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    assert_eq!(home(&c, 1).await, a);
    call(&c, "briefings.update_dismiss", json!({"expected":1,"id":a[0]["id"]})).await;
    assert_eq!(home(&c, 1).await, json!([]));
    choose(&c, 1, "agt_two", 0).await;
    choose(&c, 2, "agt_two", 1).await;
    assert_eq!(home(&c, 3).await, json!([]));
    assert_eq!(
        c.call("briefings.primary_save", json!({"expected":1,"daily":3,"agent_id":"agt_two"}))
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    choose(&c, 3, "agt_two", 3).await;
    let first = home(&c, 4).await;
    assert_eq!(first.as_array().unwrap().len(), 2);
    clock.advance(-HOUR);
    assert_eq!(home(&c, 4).await, json!([]));
    clock.advance(HOUR);
    assert_eq!(home(&c, 4).await, first);
    clock.advance(DAY);
    let tomorrow = home(&c, 4).await;
    assert_eq!(tomorrow.as_array().unwrap().len(), 1);
    assert_ne!(a[0]["source_id"], tomorrow[0]["source_id"]);
    assert_eq!(home(&c, 4).await, tomorrow);
}

#[tokio::test]
async fn quiet_snooze_permission_loss_and_resolution_leave_no_stale_suggestion() {
    let clock = Clock::manual(testkit::START - 4 * HOUR);
    let k = testkit::open(testkit::temp_home(), clock.clone(), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    add_team(&c);
    let promise = due(&c, "Artwork @Other").await;
    assert_eq!(choose(&c, 0, "agt_one", 3).await["quiet"], true);
    assert_eq!(home(&c, 1).await, json!([]));
    clock.advance(HOUR);
    let paused = call(
        &c,
        "briefings.primary_save",
        json!({"agent_id":"agt_one","daily":3,"expected":1,"snooze":true}),
    )
    .await;
    assert_eq!(paused["snooze_until"], testkit::START + 14 * HOUR);
    assert_eq!(home(&c, 2).await, json!([]));
    clock.advance(DAY);
    assert_eq!(home(&c, 2).await[0]["source_id"], promise["id"]);
    c.write(|tx| {
        tx.execute("UPDATE agents SET hidden=1 WHERE id='agt_one'", [])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(home(&c, 2).await, json!([]));
    assert_eq!(call(&c, "briefings.primary", json!({})).await["available"], false);
    choose(&c, 2, "agt_two", 3).await;
    assert_eq!(home(&c, 3).await[0]["source_id"], promise["id"]);
    call(&c, "objects.move", json!({"id":promise["id"],"event":"complete"})).await;
    assert_eq!(home(&c, 3).await, json!([]));
    due(&c, "Second").await;
    call(&c,"permissions.save",json!({"policy":{"title":"Keep records private","rule":"deny","scope":{"tools":["objects.get"],"agent_ids":["agt_two"]}}})).await;
    assert_eq!(home(&c, 3).await, json!([]));
}

#[tokio::test]
async fn private_at_every_level_and_only_an_active_visible_agent_here() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(Business), Box::new(Level(level))]).await;
        let c = testkit::owner(&k);
        let ws = c.workspace().unwrap();
        add_team(&c);
        c.write(|tx| {
            tx.execute("UPDATE agents SET state='paused' WHERE id='agt_two'", [])?;
            Ok(())
        })
        .unwrap();
        for (agent, daily) in [("agt_other", 1), ("agt_two", 1), ("agt_one", 2), ("missing", 3)] {
            assert_eq!(
                c.call("briefings.primary_save", json!({"expected":0,"agent_id":agent,"daily":daily}))
                    .await
                    .unwrap_err()
                    .code,
                Code::InvalidInput
            );
        }
        for actor in [
            Actor::Agent { agent_id: "agt_one".into(), run_id: "run_test".into() },
            Actor::Person { device_id: "dev_x".into(), role: Role::Member },
            Actor::Person { device_id: "dev_x".into(), role: Role::Viewer },
            Actor::system("not_the_owner"),
        ] {
            let who = k.ctx(actor, Some(ws));
            for (name, input) in [
                ("briefings.primary", json!({})),
                ("briefings.primary_save", json!({"expected":0,"agent_id":"agt_one","daily":3})),
                ("briefings.updates", json!({"expected":0})),
                ("briefings.update_dismiss", json!({"expected":0,"id":"upd_fake"})),
            ] {
                let error = who.call(name, input).await.unwrap_err();
                assert_eq!(error.code, Code::Denied, "{name} {error:?}");
            }
        }
        assert_eq!(call(&c, "briefings.primary", json!({})).await["revision"], 0);
    }
}

// Start at the persisted result of an approved private follow-up. The engine
// tests cover the chat, time parsing and approval that write this timestamp.
fn snooze(c: &Ctx, item: &Value, until: i64) {
    c.write(|tx| {
        assert_eq!(
            tx.execute(
                "UPDATE briefing_updates SET snooze_until=?, updated_at=? WHERE id=? AND state='shown'",
                rusqlite::params![until, tx.now, item["id"].as_str().unwrap()],
            )?,
            1
        );
        Ok(())
    })
    .unwrap();
}

#[tokio::test]
async fn overnight_snooze_returns_once_on_home_across_restarts() {
    let folder = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(folder.clone(), clock.clone(), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    add_team(&c);
    // 17:30 today to 07:30 tomorrow, both on January 5 UTC.
    c.write(|tx| {
        tx.execute("UPDATE workspaces SET timezone='Pacific/Auckland'", [])?;
        Ok(())
    })
    .unwrap();
    choose(&c, 0, "agt_one", 1).await;
    due(&c, "Sample").await;
    let original = home(&c, 1).await;
    snooze(&c, &original[0], testkit::START + 14 * HOUR);
    assert_eq!(home(&c, 1).await, json!([]));
    k.shutdown().await;

    let k = testkit::open(folder.clone(), clock.clone(), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    clock.advance(14 * HOUR - 1);
    assert_eq!(home(&c, 1).await, json!([]));
    clock.advance(1);
    let (a, b) = tokio::join!(home(&c, 1), home(&c, 1));
    assert_eq!(a, original);
    assert_eq!(b, original);
    k.shutdown().await;

    let k = testkit::open(folder, clock.clone(), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    assert_eq!(home(&c, 1).await, original);
    clock.advance(-1);
    assert_eq!(home(&c, 1).await, json!([]));
    clock.advance(DAY + 1);
    assert_eq!(home(&c, 1).await, json!([]));
}

#[tokio::test]
async fn snooze_spends_one_slot_per_display_day_and_waits_if_full() {
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(testkit::temp_home(), clock.clone(), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    add_team(&c);
    choose(&c, 0, "agt_one", 1).await;
    due(&c, "Sample").await;
    let original = home(&c, 1).await;
    snooze(&c, &original[0], clock.now() + HOUR);
    let other = due(&c, "Packing").await;
    assert_eq!(home(&c, 1).await, json!([]));
    clock.advance(HOUR);
    assert_eq!(home(&c, 1).await, original);
    snooze(&c, &original[0], clock.now() + DAY);

    clock.advance(DAY - HOUR);
    let next = home(&c, 1).await;
    assert_eq!(next[0]["source_id"], other["id"]);
    clock.advance(HOUR);
    assert_eq!(home(&c, 1).await, next);
    call(&c, "briefings.update_dismiss", json!({"expected":1,"id":next[0]["id"]})).await;
    assert_eq!(home(&c, 1).await, json!([]));

    clock.advance(DAY);
    // This new, earlier deadline sorts ahead of the requested reminder.
    call(
        &c,
        "objects.create",
        json!({"type":"commitment","fields":{
            "title":"Estimate", "due_on":"2026-01-04"
        }}),
    )
    .await;
    assert_eq!(home(&c, 1).await, original);
    call(&c, "briefings.update_dismiss", json!({"expected":1,"id":original[0]["id"]})).await;
    assert_eq!(home(&c, 1).await, json!([]));
}

#[tokio::test]
async fn due_snoozes_still_need_live_permitted_evidence_and_an_awake_workspace() {
    use chausar_kernel::hold::{self, Why};

    let clock = Clock::manual(testkit::START);
    let k = testkit::open(testkit::temp_home(), clock.clone(), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    add_team(&c);
    choose(&c, 0, "agt_one", 3).await;
    let done = due(&c, "Completed").await;
    let private = due(&c, "Restricted").await;
    let changed = due(&c, "Old name").await;
    let shown = home(&c, 1).await;
    for item in shown.as_array().unwrap() {
        snooze(&c, item, clock.now() + 15 * HOUR);
    }
    call(&c, "objects.move", json!({"id":done["id"],"event":"complete"})).await;
    call(
        &c,
        "permissions.save",
        json!({"policy":{
            "title":"Private record","rule":"deny",
            "scope":{"tools":["objects.get"],"object_ids":[private["id"]]}
        }}),
    )
    .await;
    call(&c, "objects.update", json!({"id":changed["id"],"fields":{"title":"New name"}})).await;
    clock.advance(15 * HOUR); // 01:00 in Kolkata, still the previous UTC date.
    assert_eq!(home(&c, 1).await, json!([]));
    c.write(|tx| hold::put(tx, c.workspace()?, Why::Leaving)).unwrap();
    clock.advance(6 * HOUR);
    assert_eq!(home(&c, 1).await, json!([]));
    c.write(|tx| hold::lift(tx, c.workspace()?)).unwrap();
    let back = home(&c, 1).await;
    assert_eq!(back.as_array().unwrap().len(), 1);
    assert_eq!(back[0]["source_id"], changed["id"]);
    assert_eq!(back[0]["title"], "New name");
    assert!(shown.as_array().unwrap().iter().any(|item| item["id"] == back[0]["id"]));
}

#[tokio::test]
async fn same_day_snooze_does_not_repeat_or_transfer_to_a_new_primary() {
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(testkit::temp_home(), clock.clone(), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    add_team(&c);
    choose(&c, 0, "agt_one", 1).await;
    due(&c, "Sample").await;
    let original = home(&c, 1).await;
    snooze(&c, &original[0], clock.now() + HOUR);
    choose(&c, 1, "agt_two", 1).await;
    clock.advance(HOUR);
    assert_eq!(home(&c, 2).await, original);
    let recipient: String =
        c.read(|db| Ok(db.query_row("SELECT agent_id FROM briefing_updates", [], |r| r.get(0))?)).unwrap();
    assert_eq!(recipient, "agt_one");
    clock.advance(DAY);
    assert_eq!(home(&c, 2).await, json!([]));
}
