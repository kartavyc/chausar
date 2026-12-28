use chausar_agents::Agents;
use chausar_kernel::people::agents::{AgentLevel, AgentScope};
use chausar_kernel::{Actor, Clock, Code, Ctx, Module, Role, Setup, testkit};
use rusqlite::params;
use serde_json::{Value, json};

const FROM: i64 = testkit::START;
const BEFORE: i64 = FROM + 86_400_000;

async fn agent(c: &Ctx, name: &str) -> String {
    c.call("agents.create", json!({"name":name})).await.unwrap()["id"].as_str().unwrap().into()
}

async fn chat(c: &Ctx, agent: &str) -> String {
    c.call("conversations.create", json!({"agent_ids":[agent]})).await.unwrap()["id"].as_str().unwrap().into()
}

fn seed(c: &Ctx, chat: &str, agent: &str, runs: &[(u32, &str, i64, i64)]) {
    c.write(|tx| {
        for (n, state, created, updated) in runs {
            let id = format!("run_{n:032x}");
            tx.execute(
                "INSERT INTO runs(id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,
                                  budget,choice,autonomy,actor,created_at,updated_at)
                 VALUES(?1,?2,?3,?4,?1,0,'chat','Review supplies',?5,'{}','{}','prepare',?6,?7,?8)",
                params![id, c.workspace()?, chat, agent, state, json!(Actor::Owner).to_string(), created, updated],
            )?;
        }
        Ok(())
    })
    .unwrap();
}

async fn assert_page(c: &Ctx, input: Value, expected: &[u32]) {
    let runs = c.call("runs.list", input).await.unwrap();
    let ids: Vec<_> = runs.as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(ids, expected.iter().map(|n| format!("run_{n:032x}")).collect::<Vec<_>>());
}

#[tokio::test]
async fn filters_before_limiting_and_pages_past_timestamp_ties() {
    let k = testkit::open(testkit::temp_home(), Clock::manual(testkit::START), vec![Box::new(Agents)]);
    let owner = testkit::owner(&k);
    let reviewer = agent(&owner, "Supply reviewer").await;
    let bookkeeper = agent(&owner, "Bookkeeper").await;
    let thread = chat(&owner, &reviewer).await;
    seed(
        &owner,
        &thread,
        &reviewer,
        &[
            (1, "failed", FROM - 10, FROM),
            (2, "failed", FROM, FROM + 5),
            (3, "failed", FROM, BEFORE - 1),
            (4, "done", FROM + 1, FROM + 1),
            (5, "failed", FROM + 1, BEFORE),
            (6, "waiting", FROM + 1, FROM + 1),
            (7, "failed", FROM - 10, FROM - 1),
        ],
    );
    seed(&owner, &chat(&owner, &bookkeeper).await, &bookkeeper, &[(8, "failed", FROM + 1, FROM + 1)]);
    let other =
        owner.call("workspaces.create", json!({"name":"Second workshop","kind":"personal"})).await.unwrap();
    let other = k.ctx(Actor::Owner, other["id"].as_str());
    let other_agent = agent(&other, "Supply reviewer").await;
    seed(&other, &chat(&other, &other_agent).await, &other_agent, &[(9, "failed", FROM + 1, FROM + 1)]);

    let failed =
        json!({"agent_id":reviewer,"state":"failed","updated_from":FROM,"updated_before":BEFORE,"limit":1});
    assert_page(&owner, failed.clone(), &[3]).await;
    let mut next = failed.clone();
    next["before_id"] = json!(format!("run_{:032x}", 3));
    assert_page(&owner, next.clone(), &[2]).await;
    next["before_id"] = json!(format!("run_{:032x}", 2));
    assert_page(&owner, next, &[1]).await;
    let found = owner.call("runs.get", json!({"id":format!("run_{:032x}", 1)})).await.unwrap();
    assert_eq!(found["state"], "failed");
    assert_eq!(found["conversation_id"], thread);

    let mut waiting = failed.clone();
    waiting["state"] = json!("waiting");
    assert_page(&owner, waiting, &[6]).await;
    assert_page(&other, failed, &[]).await;
    assert_page(&other, json!({"updated_from":FROM}), &[9]).await;
    assert_page(&owner, json!({"agent_id":reviewer,"state":"failed","updated_before":FROM}), &[7]).await;
    assert_eq!(
        owner.call("runs.list", json!({"before_id":format!("run_{:032x}", 9)})).await.unwrap_err().code,
        Code::NotFound
    );
}

struct ChosenAgent;
impl Module for ChosenAgent {
    fn name(&self) -> &'static str {
        "history_test_access"
    }
    fn register(&self, s: &mut Setup) {
        s.agent_scope(|db, _, ws| {
            let allowed: String = db.query_row(
                "SELECT id FROM agents WHERE workspace_id=? AND name='Supply reviewer'",
                [ws],
                |r| r.get(0),
            )?;
            Ok(Some(AgentScope([(allowed, AgentLevel::View)].into())))
        });
    }
}

#[tokio::test]
async fn inaccessible_rows_do_not_take_up_places_or_open_as_details() {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(Agents), Box::new(ChosenAgent)],
    );
    let owner = testkit::owner(&k);
    let reviewer = agent(&owner, "Supply reviewer").await;
    let bookkeeper = agent(&owner, "Bookkeeper").await;
    let private = chat(&owner, &reviewer).await;
    owner
        .write(|tx| {
            tx.execute("UPDATE conversations SET origin='model-client:fixture' WHERE id=?", [&private])?;
            Ok(())
        })
        .unwrap();
    seed(&owner, &private, &reviewer, &[(3, "waiting", FROM + 2, FROM + 2)]);
    seed(&owner, &chat(&owner, &bookkeeper).await, &bookkeeper, &[(2, "waiting", FROM + 1, FROM + 1)]);
    seed(&owner, &chat(&owner, &reviewer).await, &reviewer, &[(1, "waiting", FROM, FROM)]);

    let reader = owner.with_actor(Actor::Person { device_id: "fixture".into(), role: Role::Viewer });
    let waiting = json!({"state":"waiting","updated_from":FROM,"updated_before":BEFORE,"limit":1});
    assert_page(&reader, waiting.clone(), &[1]).await;
    let mut hidden_agent = waiting;
    hidden_agent["agent_id"] = json!(bookkeeper);
    assert_eq!(reader.call("runs.list", hidden_agent).await.unwrap_err().code, Code::NotFound);
    for n in [2, 3] {
        let id = format!("run_{n:032x}");
        assert_eq!(reader.call("runs.get", json!({"id":id})).await.unwrap_err().code, Code::NotFound);
        assert_eq!(reader.call("runs.list", json!({"before_id":id})).await.unwrap_err().code, Code::NotFound);
    }
}
