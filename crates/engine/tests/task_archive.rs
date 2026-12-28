//! Who may archive a task and still read it, and how archived work lives beside quiet and dated work.
use chausar_agents::Agents;
use chausar_kernel::rusqlite::params;
use chausar_kernel::testkit::{self, START};
use chausar_kernel::{Actor, Clock, Code, Ctx, DAY, Kernel, Role};
use chausar_workflows::Workflows;
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn board(c: &Ctx, input: Value) -> Vec<Value> {
    ok(c, "tasks.board", input).await["tasks"].as_array().unwrap().clone()
}
async fn archived(c: &Ctx) -> Vec<String> {
    let mut titles: Vec<_> = board(c, json!({"archived":true}))
        .await
        .iter()
        .map(|t| t["title"].as_str().unwrap().to_owned())
        .collect();
    titles.sort();
    titles
}
async fn archive(c: &Ctx, id: &Value) -> Value {
    let seen = ok(c, "tasks.get", json!({ "id": id })).await["updated_at"].clone();
    ok(c, "tasks.archive", json!({"id":id,"expected_update":seen})).await
}

fn person(k: &Kernel, ws: &str, id: &str, role: Role) -> Ctx {
    k.ctx(Actor::Person { device_id: id.into(), role }, Some(ws))
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_archives_and_restores_while_the_team_can_still_read_it() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    for name in ["tasks.archive", "tasks.restore"] {
        let op = k.ops().get(name).unwrap();
        assert!(!op.spec.agent && op.owners_only(), "{name}");
    }
    let private = testkit::first_workspace(&k);
    let made = ok(
        &k.ctx(Actor::Owner, None),
        "workspaces.create",
        json!({"name":"Fictional studio","kind":"business"}),
    )
    .await;
    let ws = made["id"].as_str().unwrap().to_owned();
    k.db()
        .write(|tx| {
            for (id, name, role, room) in [
                ("dev_m", "Asha", "member", &ws),
                ("dev_v", "Viewer", "viewer", &ws),
                ("dev_p", "Private user", "member", &private),
            ] {
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?,?,?,?,0,?)",
                    [id, name, role, id, &json!([room]).to_string()],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let host = k.ctx(Actor::Owner, Some(&ws));
    let member = person(&k, &ws, "dev_m", Role::Member);
    let viewer = person(&k, &ws, "dev_v", Role::Viewer);
    let stranger = person(&k, &private, "dev_p", Role::Member);

    let team = ok(&member, "tasks.people", json!({})).await;
    let asha = team.as_array().unwrap().iter().find(|p| p["mine"] == true).unwrap().clone();
    let task =
        ok(&host, "tasks.create_for_person", json!({"person":asha,"task":{"title":"Interview dates"}})).await;
    let id = &task["id"];
    let put_away = json!({"id":id,"expected_update":task["updated_at"]});
    for c in [&member, &viewer, &stranger] {
        assert!(c.call("tasks.archive", put_away.clone()).await.is_err());
    }
    assert_eq!(ok(&host, "tasks.get", json!({ "id": id })).await, task);
    let kept = ok(&host, "tasks.archive", put_away).await;

    for c in [&member, &viewer] {
        assert_eq!(archived(c).await, ["Interview dates"]);
        assert_eq!(ok(c, "tasks.get", json!({ "id": id })).await["archived_at"], kept["archived_at"]);
        assert!(board(c, json!({})).await.is_empty());
        assert!(c.call("tasks.restore", json!({ "id": id })).await.is_err());
    }
    assert!(archived(&stranger).await.is_empty());
    assert!(stranger.call("tasks.get", json!({ "id": id })).await.is_err());
    // It is on nobody's list any more, and a member cannot bring it back by changing it.
    assert!(board(&member, json!({"focus":"mine"})).await.is_empty());
    assert_eq!(ok(&member, "tasks.assigned", json!({})).await, json!([]));
    let expected = json!({"expected_responsibility":kept["responsibility"]["revision"],
        "expected_state":kept["state"],"expected_attempts":kept["attempts"],"expected_update":kept["updated_at"],
        "expected_run":kept["run_id"],"expected_agent":kept["agent_id"]});
    for (op, input) in [
        ("tasks.update", json!({"id":id,"event":"finish"})),
        ("tasks.update", json!({"id":id,"brief":"Changed"})),
        ("tasks.assign_person", json!({"id":id,"expected":expected,"choice":{"action":"clear"}})),
    ] {
        let e = member.call(op, input).await.unwrap_err();
        assert_eq!(e.code, Code::NotAllowedNow, "{op}: {e:?}");
    }
    assert_eq!(ok(&host, "tasks.get", json!({ "id": id })).await, kept);

    ok(&host, "tasks.restore", json!({ "id": id })).await;
    assert_eq!(board(&member, json!({"focus":"mine"})).await.len(), 1);
    assert_eq!(ok(&member, "tasks.assigned", json!({})).await.as_array().unwrap().len(), 1);
    ok(&member, "tasks.update", json!({"id":id,"event":"finish"})).await;
}

#[tokio::test]
async fn the_quiet_sweep_and_reminders_leave_archived_tasks_alone() {
    let clock = Clock::manual(START);
    let k = testkit::open(testkit::temp_home(), clock.clone(), vec![Box::new(Agents), Box::new(Workflows)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap().to_owned();
    let mut ids = vec![];
    for (title, due) in [("Archived plan", None), ("Dated plan", Some(START + DAY)), ("Quiet plan", None)] {
        ids.push(ok(&c, "tasks.create", json!({"title":title,"due_at":due})).await["id"].clone());
    }
    archive(&c, &ids[0]).await;
    archive(&c, &ids[1]).await;
    ok(&c, "tasks.set_aside_configure", json!({"enabled":true})).await;
    clock.advance(14 * DAY);
    testkit::eventually("the sweep saves its next check", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM jobs WHERE workspace_id=? AND kind='agents.set_aside_tasks'
                     AND state='waiting' AND run_at=?",
                    params![ws, START + 15 * DAY],
                    |r| r.get::<_, i64>(0),
                )? == 1)
            })
            .unwrap()
    })
    .await;
    assert_eq!(archived(&c).await, ["Archived plan", "Dated plan"]);
    let quiet = board(&c, json!({"set_aside":true})).await;
    assert_eq!(quiet.iter().map(|t| &t["id"]).collect::<Vec<_>>(), [&ids[2]]);
    assert_eq!(ok(&c, "tasks.get", json!({ "id": ids[1] })).await["overdue"], false);

    // The reminder it slept through comes round once it is back.
    ok(&c, "tasks.restore", json!({ "id": ids[1] })).await;
    let dated = ids[1].as_str().unwrap();
    testkit::eventually("the restored task is overdue", || {
        k.db()
            .read(|db| {
                Ok(db.query_row("SELECT overdue FROM tasks WHERE id=?", [dated], |r| r.get::<_, bool>(0))?)
            })
            .unwrap()
    })
    .await;

    // A quiet task can go on to the archive. From there only a restore puts it on the board.
    let kept = archive(&c, &ids[2]).await;
    assert!(kept["set_aside_at"].is_null() && kept["archived_at"].is_i64());
    assert!(c.call("tasks.restore_set_aside", json!({ "id": ids[2] })).await.is_err());
    ok(&c, "tasks.restore", json!({ "id": ids[2] })).await;
    assert!(board(&c, json!({})).await.iter().any(|t| t["id"] == ids[2]));
    k.shutdown().await;
}
