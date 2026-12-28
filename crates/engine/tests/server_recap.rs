//! No live provider, network or profile. Use the production registry, actual grants,
//! and retained chat rows for exact local dates and historical outcomes.
use chausar_kernel::{Actor, Code, Ctx, Kernel, Role, new_id, rusqlite::params, testkit};
use chausar_providers::testkit::{Scripted, answer};
use serde_json::{Value, json};

const OP: &str = "conversations.recap";

async fn engine() -> Kernel {
    let mut modules = chausar_engine::modules();
    modules.retain(|m| m.name() != "providers");
    modules.push(Box::new(chausar_providers::testkit::module(Scripted::replying(|_| {
        vec![answer("Synthetic reply")]
    }))));
    testkit::kernel(modules).await
}

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn create(c: &Ctx, name: &str, input: Value) -> String {
    op(c, name, input).await["id"].as_str().unwrap().to_owned()
}

fn paired(k: &Kernel, ws: &str, device: &str, role: Role) -> Ctx {
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES(?1,'Fictional device',?2,?1,0,?3)",
                params![device, chausar_kernel::enum_str(&role)?, json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    if role == Role::Owner {
        k.ctx(Actor::Owner, Some(ws)).with_device(Some(device), true)
    } else {
        k.ctx(Actor::Person { device_id: device.to_owned(), role }, Some(ws)).with_device(Some(device), true)
    }
}

fn post(c: &Ctx, chat: &str, at: i64) -> String {
    let id = new_id("msg");
    let (sender, device) = match &c.actor {
        Actor::Owner => ("owner", None),
        Actor::Person { device_id, .. } => ("person", Some(device_id)),
        _ => unreachable!(),
    };
    c.k.db().write(|tx| {
        tx.execute(
            "INSERT INTO messages(id,workspace_id,conversation_id,sender,device_id,state,text,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?5,'complete','Private request',?6,?6)",
            params![id, c.workspace()?, chat, sender, device, at],
        )?;
        Ok(())
    }).unwrap();
    id
}

fn run(c: &Ctx, msg: &str, agent: &str, state: &str, at: i64) -> String {
    let id = new_id("run");
    c.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO runs(id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,
                state,budget,choice,autonomy,actor,created_at,updated_at)
             SELECT ?1,workspace_id,conversation_id,?2,?1,0,'chat','Private title',
                ?3,'{}','{}','prepare',?4,?5,?5 FROM messages WHERE id=?6",
                params![id, agent, state, serde_json::to_string(&c.actor)?, at, msg],
            )?;
            tx.execute(
                "INSERT INTO run_inputs(run_id,kind,ref,text,at) VALUES(?,'message',?,'Private input',?)",
                params![id, msg, at],
            )?;
            Ok(())
        })
        .unwrap();
    id
}

fn reply(k: &Kernel, run: &str, state: &str, at: i64) {
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,run_id,state,text,created_at,updated_at)
             SELECT ?1,workspace_id,conversation_id,'agent',agent_id,id,?2,'Private reply',?3,?3 FROM runs WHERE id=?4",
            params![new_id("msg"), state, at, run],
        )?;
        Ok(())
    }).unwrap();
}

fn time(s: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis()
}

#[tokio::test]
async fn local_period_counts_one_group_post_and_each_recipient_run_and_filters_replies() {
    let k = engine().await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    k.db()
        .write(|tx| {
            tx.execute("UPDATE workspaces SET timezone='America/New_York' WHERE id=?", [ws])?;
            Ok(())
        })
        .unwrap();
    let a = create(&owner, "agents.create", json!({"name":"Alpha"})).await;
    let b = create(&owner, "agents.create", json!({"name":"Beta"})).await;
    let room = create(&owner, "conversations.create", json!({"agent_ids":[a,b]})).await;
    // A 23-hour day. The UTC date is already March 11 at the last local instant.
    let start = time("2024-03-10T00:00:00-05:00");
    let end = time("2024-03-11T00:00:00-04:00");
    let earlier = post(&owner, &room, start - 1);
    run(&owner, &earlier, &a, "done", start);
    let group = post(&owner, &room, start);
    let success = run(&owner, &group, &a, "done", start);
    run(&owner, &group, &b, "failed", start);
    reply(&k, &success, "complete", start);
    reply(&k, &success, "writing", start);
    reply(&k, &success, "complete", end - 1);
    reply(&k, &success, "complete", end);
    let late = post(&owner, &room, end - 1);
    run(&owner, &late, &a, "stopped", end - 1);
    run(&owner, &late, &b, "done", end);
    post(&owner, &room, end);
    for state in ["over_budget", "waiting", "blocked", "queued", "working", "checking"] {
        let msg = post(&owner, &room, start + 1);
        run(&owner, &msg, &a, state, start + 1);
    }
    let period = json!({"days":1,"through":"2024-03-10"});
    let recap = op(&owner, OP, period.clone()).await;
    assert_eq!(
        recap,
        json!({
            "start":"2024-03-10","through":"2024-03-10","today":"2026-01-04","timezone":"America/New_York",
            "messages":8,"active_days":1,"daily":[8],"active_agents":2,
            "runs":9,"done":1,"failed":1,"stopped":2,"open":5,"replies":2,
            "agents":[
                {"agent_id":a,"name":"Alpha","runs":8,"done":1,"failed":0,"stopped":2,"open":5,"replies":2},
                {"agent_id":b,"name":"Beta","runs":1,"done":0,"failed":1,"stopped":0,"open":0,"replies":0}
            ]
        })
    );
    op(&owner, "conversations.branch", json!({"id":room})).await;
    assert_eq!(op(&owner, OP, period).await, recap);
    let longer = op(&owner, OP, json!({"days":4,"through":"2024-03-11"})).await;
    assert_eq!(longer["daily"], json!([0, 1, 8, 1]));
    assert_eq!(longer["active_days"], 3);
    assert_eq!(longer["replies"], 3);
    k.shutdown().await;
}

#[tokio::test]
async fn current_agent_grants_cover_the_whole_chat_and_all_totals_even_after_a_seat_is_removed() {
    let k = engine().await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let member = paired(&k, ws, "dev_recap", Role::Member);
    let other = paired(&k, ws, "dev_other", Role::Member);
    let a = create(&owner, "agents.create", json!({"name":"Visible"})).await;
    let b = create(&owner, "agents.create", json!({"name":"Restricted"})).await;
    let direct = create(&owner, "conversations.create", json!({"agent_ids":[a]})).await;
    let group = create(&owner, "conversations.create", json!({"agent_ids":[a,b]})).await;
    let separate = create(&owner, "conversations.create", json!({"agent_ids":[b]})).await;
    let period = json!({"days":7});
    let empty = op(&member, OP, period.clone()).await;
    for c in [&owner, &other] {
        let msg = post(c, &direct, k.now());
        let work = run(c, &msg, &a, "done", k.now());
        reply(&k, &work, "complete", k.now());
    }
    assert_eq!(op(&member, OP, period.clone()).await, empty);
    let msg = post(&member, &direct, k.now());
    let work = run(&member, &msg, &a, "done", k.now());
    reply(&k, &work, "complete", k.now());
    // A later instruction in somebody else's run cannot claim it. A retained
    // request with a mismatching starter is not enough evidence either.
    let other_post = post(&other, &direct, k.now());
    let joined = run(&other, &other_post, &a, "done", k.now());
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO run_inputs(run_id,kind,ref,text,at) VALUES(?,'message',?,'Later input',?)",
                params![joined, msg, tx.now],
            )?;
            Ok(())
        })
        .unwrap();
    run(&other, &msg, &a, "done", k.now());
    let direct_only = op(&member, OP, period.clone()).await;
    assert_eq!(direct_only["messages"], 1);
    assert_eq!(direct_only["runs"], 1);
    assert_eq!(direct_only["replies"], 1);
    assert!(!direct_only.to_string().contains("Private"));
    for (chat, agent) in [(&group, &a), (&separate, &b)] {
        let msg = post(&member, chat, k.now());
        run(&member, &msg, agent, "done", k.now());
    }
    k.db()
        .write(|tx| {
            tx.execute(
                "DELETE FROM conversation_agents WHERE conversation_id=? AND agent_id=?",
                params![group, b],
            )?;
            Ok(())
        })
        .unwrap();
    let both = op(&member, OP, period.clone()).await;
    assert_eq!(both["runs"], 3);
    assert_eq!(both["active_agents"], 2);
    let grant = |agents: Value| json!({"id":"dev_recap","workspace_id":ws,"agents":agents});
    op(&owner, "devices.set_agents", grant(json!({(&a):"view"}))).await;
    assert_eq!(op(&member, OP, period.clone()).await, direct_only);
    op(&owner, "devices.set_agents", grant(json!({}))).await;
    assert_eq!(op(&member, OP, period.clone()).await, empty);
    op(&owner, "devices.set_agents", grant(Value::Null)).await;
    assert_eq!(op(&member, OP, period.clone()).await, both);
    op(&owner, "agents.update", json!({"id":b,"hidden":true})).await;
    assert_eq!(op(&member, OP, period.clone()).await, direct_only);
    op(&owner, "devices.revoke", json!({"id":"dev_recap"})).await;
    assert_eq!(member.call(OP, period).await.unwrap_err().code, Code::NotFound);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_turn_follows_a_continuous_reader_and_never_reappears_after_workspace_revocation() {
    let k = engine().await;
    let other_ws = testkit::first_workspace(&k);
    let ws =
        create(&testkit::owner(&k), "workspaces.create", json!({"name":"Studio","kind":"business"})).await;
    let owner = k.ctx(Actor::Owner, Some(&ws));
    let member = paired(&k, &ws, "dev_personal", Role::Member);
    let other = paired(&k, &ws, "dev_unrelated", Role::Member);
    let linked = paired(&k, &ws, "dev_linked", Role::Member);
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE devices SET task_keys=? WHERE id='dev_linked'",
                [json!({"rooms":{(&ws):"dev_personal"}}).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    let bot = create(&owner, "agents.create", json!({"name":"Assistant"})).await;
    let period = json!({"days":1});
    let empty = op(&member, OP, period.clone()).await;
    let api = member.clone().with_remote_origin(true).with_model_request(new_id("req"));
    let sent = op(&api, "messages.send", json!({"to":[bot],"text":"Fictional question"})).await;
    let id = sent["run_id"].as_str().unwrap();
    testkit::eventually("synthetic reply", || {
        k.db()
            .read(|db| {
                Ok(db.prepare_cached("SELECT 1 FROM runs WHERE id=? AND state='done'")?.exists([id])?)
            })
            .unwrap()
    })
    .await;
    let recap = op(&member, OP, period.clone()).await;
    assert_eq!(recap["messages"], 1);
    assert_eq!(recap["done"], 1);
    assert_eq!(recap["replies"], 1);
    assert_eq!(op(&linked, OP, period.clone()).await, recap);
    for reader in [&owner, &other] {
        assert_eq!(op(reader, OP, period.clone()).await, empty);
    }
    assert!(api.call(OP, period.clone()).await.is_err());
    op(&owner, "devices.set_workspaces", json!({"id":"dev_personal","workspaces":[other_ws]})).await;
    assert_eq!(member.call(OP, period.clone()).await.unwrap_err().code, Code::NotFound);
    // Same engine, different workspace. Even an authorized owner sees only the open room.
    let elsewhere = k.ctx(Actor::Owner, Some(&other_ws));
    let chat = create(&elsewhere, "conversations.create", json!({})).await;
    post(&elsewhere, &chat, k.now());
    assert_eq!(op(&elsewhere, OP, period.clone()).await["messages"], 1);
    assert_eq!(op(&owner, OP, period.clone()).await, empty);
    op(&owner, "devices.set_workspaces", json!({"id":"dev_personal","workspaces":[ws]})).await;
    assert_eq!(op(&member, OP, period.clone()).await, empty);
    k.shutdown().await;
}

#[tokio::test]
async fn invalid_periods_and_untrusted_or_stale_readers_cannot_request_a_digest() {
    let k = engine().await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let period = json!({"days":1});
    let empty = op(&owner, OP, period.clone()).await;
    assert_eq!(empty["daily"], json!([0]));
    assert_eq!(empty["through"], empty["today"]);
    assert_eq!(op(&owner, OP, json!({"days":366})).await["daily"].as_array().unwrap().len(), 366);
    for input in [
        json!({}),
        json!({"days":0}),
        json!({"days":367}),
        json!({"days":-1}),
        json!({"days":1,"through":"2025-02-29"}),
        json!({"days":1,"through":"2025-2-03"}),
        json!({"days":1,"through":"9999-12-31"}),
        json!({"days":2,"through":"1970-01-01"}),
        json!({"days":1,"device_id":"dev_other"}),
        json!({"days":1,"workspace_id":ws}),
    ] {
        assert!(owner.call(OP, input.clone()).await.is_err(), "{input}");
    }
    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        let agent = create(&owner, "agents.create", json!({"name":autonomy,"autonomy":autonomy})).await;
        assert!(testkit::agent(&k, &agent).call(OP, period.clone()).await.is_err());
    }
    let workflow =
        Actor::Workflow { workflow_id: new_id("wfl"), run_id: new_id("wfr"), step: None, reach: None };
    assert!(k.ctx(workflow, Some(ws)).call(OP, period.clone()).await.is_err());
    assert!(k.ctx(Actor::Owner, None).call(OP, period.clone()).await.is_err());
    let member = paired(&k, ws, "dev_downgraded", Role::Member);
    let remote = paired(&k, ws, "dev_remote", Role::Owner);
    let chat = create(&owner, "conversations.create", json!({})).await;
    post(&owner, &chat, k.now());
    post(&member, &chat, k.now());
    post(&owner, &chat, k.now() + 1);
    assert_eq!(op(&remote, OP, period.clone()).await["messages"], 1);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET role='viewer' WHERE id='dev_downgraded'", [])?;
            tx.execute("UPDATE devices SET revoked_at=? WHERE id='dev_remote'", [tx.now])?;
            Ok(())
        })
        .unwrap();
    assert!(remote.call(OP, period.clone()).await.is_err());
    assert!(member.call(OP, period.clone()).await.is_err());
    let viewer = k.ctx(Actor::Person { device_id: "dev_downgraded".into(), role: Role::Viewer }, Some(ws));
    assert_eq!(op(&viewer, OP, period.clone()).await, empty);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE workspaces SET timezone='broken' WHERE id=?", [ws])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(owner.call(OP, period).await.unwrap_err().code, Code::InvalidInput);
    k.shutdown().await;
}

#[tokio::test]
async fn ranking_is_stable_and_keeps_totals_beyond_twenty_agents() {
    let k = engine().await;
    let owner = testkit::owner(&k);
    let mut ids = Vec::new();
    for n in 0..21 {
        let agent = create(&owner, "agents.create", json!({"name":format!("Agent {n}")})).await;
        let chat = create(&owner, "conversations.create", json!({"agent_ids":[agent]})).await;
        let post_id = post(&owner, &chat, k.now());
        run(&owner, &post_id, &agent, "done", k.now());
        if n == 20 {
            let another = post(&owner, &chat, k.now());
            run(&owner, &another, &agent, "failed", k.now());
        }
        ids.push(agent);
    }
    let busiest = ids.pop().unwrap();
    ids.sort();
    let period = json!({"days":1});
    let recap = op(&owner, OP, period.clone()).await;
    assert_eq!(recap["active_agents"], 21);
    assert_eq!(recap["runs"], 22);
    assert_eq!(recap["messages"], 22);
    assert_eq!(recap["done"], 21);
    assert_eq!(recap["failed"], 1);
    let agents = recap["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 20);
    assert_eq!(agents[0]["agent_id"], busiest);
    for (row, expected) in agents[1..].iter().zip(&ids) {
        assert_eq!(row["agent_id"], expected.as_str());
    }
    assert_eq!(op(&owner, OP, period).await, recap);
    k.shutdown().await;
}
