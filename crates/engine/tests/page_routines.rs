//! A routine started from the page it belongs to. Chats, pages and runs are made with the real
//! operations. The engine is never started, so no worker, model or timer does anything by itself.
use chausar_agents::Agents;
use chausar_dashboards::Dashboards;
use chausar_kernel::{Actor, Clock, Code, Ctx, Kernel, Role, testkit};
use chausar_providers::manage::Providers;
use chausar_workflows::Workflows;
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn refused(c: &Ctx, op: &str, input: Value) -> Code {
    match c.call(op, input).await {
        Ok(v) => panic!("{op} was allowed: {v}"),
        Err(e) => e.code,
    }
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}

/// The agent of a chat, at work on the owner's message there.
async fn turn(me: &Ctx, chat: &Value) -> Ctx {
    let agent = &chat["agent_ids"][0];
    let sent = ok(
        me,
        "messages.send",
        json!({"conversation_id": chat["id"], "to": [agent], "text": "Make a page for the bakery"}),
    )
    .await;
    let actor = Actor::Agent { agent_id: text(agent).into(), run_id: text(&sent["run_id"]).into() };
    me.k.ctx(actor, me.workspace().ok())
}
async fn make_page(c: &Ctx) -> Value {
    let note = json!({"id": "oven", "kind": "text", "title": "Oven", "options": {"text": "Heat at six"}});
    let page = json!({"id": "plan", "title": "Plan", "widgets": [note]});
    ok(c, "dashboards.save", json!({"title": "Bakery week", "pages": [page]})).await
}
/// One more page, as an ordinary save by whoever asks.
async fn add_page(c: &Ctx, id: &Value, page: &str) -> Value {
    let mut now = ok(c, "dashboards.get", json!({"id": id})).await;
    let extra = json!({"id": page, "title": page, "widgets": []});
    now["pages"].as_array_mut().unwrap().push(extra);
    let input = json!({"id": id, "version": now["version"], "title": now["title"], "pages": now["pages"]});
    ok(c, "dashboards.save", input).await
}
async fn routine(me: &Ctx, action: Value) -> Value {
    let input = json!({"title": "Count the loaves", "schedule": {"every": "1h"}, "do": action});
    let saved = ok(me, "routines.save", input).await;
    ok(me, "routines.get", json!({"id": saved["id"]})).await
}
fn on(board: &Value, page: &str, routine: &Value) -> Value {
    json!({
        "dashboard_id": board["id"], "page": page, "version": board["version"],
        "routine_id": routine["id"], "expected": routine["revision"],
    })
}
fn press(mut input: Value, key: &str) -> Value {
    input["key"] = json!(key);
    input
}
fn runs(k: &Kernel) -> i64 {
    k.db().read(|c| Ok(c.query_row("SELECT count(*) FROM workflow_runs", [], |r| r.get(0))?)).unwrap()
}

struct Bakery {
    k: Kernel,
    me: Ctx,
    chat: Value,
    bot: Ctx,
    board: Value,
    routine: Value,
}
async fn bakery() -> Bakery {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(Providers::known(&[])), Box::new(Agents), Box::new(Dashboards), Box::new(Workflows)],
    );
    let me = testkit::owner(&k);
    let chat = ok(&me, "conversations.create", json!({})).await;
    let bot = turn(&me, &chat).await;
    let board = make_page(&bot).await;
    let action =
        json!({"agent_id": chat["agent_ids"][0], "prompt": "Count them", "conversation_id": chat["id"]});
    let routine = routine(&me, action).await;
    Bakery { k, me, chat, bot, board, routine }
}

#[tokio::test]
async fn a_press_starts_one_run_and_a_lost_answer_finds_it_again() {
    let b = bakery().await;
    let first = on(&b.board, "plan", &b.routine);
    assert_eq!(
        refused(&b.me, "routines.run_from_page", press(first.clone(), "a")).await,
        Code::NotAllowedNow
    );
    ok(&b.me, "routines.put_on_page", first.clone()).await;
    assert_eq!(refused(&b.me, "routines.run_from_page", press(first.clone(), " ")).await, Code::InvalidInput);

    let run = ok(&b.me, "routines.run_from_page", press(first.clone(), "a")).await;
    assert_eq!(run["routine_id"], b.routine["id"]);
    let again = |key: &str| b.me.call("routines.run_from_page", press(first.clone(), key));
    assert_eq!(again("a").await.unwrap()["id"], run["id"]);
    // Another press while it is going does not start a second one.
    assert_eq!(again("b").await.unwrap_err().code, Code::Conflict);
    ok(&b.me, "workflows.run_cancel", json!({"id": run["id"]})).await;

    // The page, the routine and even the button are different by now. The answer is the same.
    let newer = add_page(&b.me, &b.board["id"], "extra").await;
    ok(&b.me, "routines.pause", json!({"id": b.routine["id"]})).await;
    let button = json!({"id": b.board["id"], "page": "plan", "routine_id": b.routine["id"]});
    ok(&b.me, "dashboards.page_routine_remove", button).await;
    assert_eq!(again("a").await.unwrap()["id"], run["id"]);
    assert_eq!(again("c").await.unwrap_err().code, Code::Conflict);
    assert_eq!(runs(&b.k), 1);

    // The same key on another version is another request.
    let now = ok(&b.me, "routines.get", json!({"id": b.routine["id"]})).await;
    let second = on(&newer, "plan", &now);
    ok(&b.me, "routines.put_on_page", second.clone()).await;
    let other = ok(&b.me, "routines.run_from_page", press(second, "a")).await;
    assert_ne!(other["id"], run["id"]);
    assert_eq!(runs(&b.k), 2);
    b.k.shutdown().await;
}

#[tokio::test]
async fn two_presses_with_one_key_at_the_same_time_start_one_run() {
    let b = bakery().await;
    let at = on(&b.board, "plan", &b.routine);
    ok(&b.me, "routines.put_on_page", at.clone()).await;
    let input = press(at, "same");
    let (x, y) = tokio::join!(
        b.me.call("routines.run_from_page", input.clone()),
        b.me.call("routines.run_from_page", input)
    );
    assert_eq!(x.unwrap()["id"], y.unwrap()["id"]);
    assert_eq!(runs(&b.k), 1);
    b.k.shutdown().await;
}

#[tokio::test]
async fn an_edit_to_the_page_or_the_routine_needs_a_new_look() {
    let b = bakery().await;
    let seen = on(&b.board, "plan", &b.routine);
    ok(&b.me, "routines.put_on_page", seen.clone()).await;

    // The routine says something else than what was read.
    let edit = json!({
        "id": b.routine["id"], "title": "Count the loaves", "schedule": {"every": "1h"},
        "do": {"agent_id": b.chat["agent_ids"][0], "prompt": "Throw them away", "conversation_id": b.chat["id"]},
    });
    ok(&b.me, "routines.save", edit).await;
    for op in ["routines.run_from_page", "routines.put_on_page"] {
        let input = if op.ends_with("run_from_page") { press(seen.clone(), "a") } else { seen.clone() };
        assert_eq!(refused(&b.me, op, input).await, Code::Conflict, "{op}");
    }

    // The page moved on, so the old approval does not count for the new version.
    let now = ok(&b.me, "routines.get", json!({"id": b.routine["id"]})).await;
    let newer = add_page(&b.bot, &b.board["id"], "extra").await;
    assert_eq!(
        refused(&b.me, "routines.run_from_page", press(on(&b.board, "plan", &now), "a")).await,
        Code::Conflict
    );
    assert_eq!(
        refused(&b.me, "routines.run_from_page", press(on(&newer, "plan", &now), "a")).await,
        Code::Conflict
    );
    let list = ok(&b.me, "dashboards.page_routines", json!({"id": b.board["id"]})).await;
    assert_eq!(list[0]["routines"][0]["current"], false);
    // It was put on one page only.
    ok(&b.me, "routines.put_on_page", on(&newer, "plan", &now)).await;
    assert_eq!(
        refused(&b.me, "routines.run_from_page", press(on(&newer, "extra", &now), "a")).await,
        Code::NotAllowedNow
    );
    assert_eq!(runs(&b.k), 0);
    ok(&b.me, "routines.run_from_page", press(on(&newer, "plan", &now), "a")).await;
    b.k.shutdown().await;
}

#[tokio::test]
async fn nobody_but_the_owner_sees_approves_or_presses_it() {
    let b = bakery().await;
    let at = on(&b.board, "plan", &b.routine);
    ok(&b.me, "routines.put_on_page", at.clone()).await;
    let ws = b.me.workspace().ok();
    let person = |role| b.k.ctx(Actor::Person { device_id: "asha".into(), role }, ws);
    let button = json!({"id": b.board["id"], "page": "plan", "routine_id": b.routine["id"]});
    for other in [person(Role::Member), person(Role::Viewer), b.bot.clone()] {
        for (op, input) in [
            ("dashboards.page_routines", json!({"id": b.board["id"]})),
            ("dashboards.page_routine_remove", button.clone()),
            ("routines.put_on_page", at.clone()),
            ("routines.run_from_page", press(at.clone(), "a")),
        ] {
            assert_eq!(refused(&other, op, input).await, Code::Denied, "{op} {}", other.actor);
        }
    }
    let elsewhere = ok(&b.me, "workspaces.create", json!({"name": "Elsewhere", "kind": "business"})).await;
    let away = b.k.ctx(Actor::Owner, elsewhere["id"].as_str());
    assert_eq!(refused(&away, "routines.run_from_page", press(at, "a")).await, Code::NotFound);
    assert_eq!(runs(&b.k), 0);
    b.k.shutdown().await;
}

#[tokio::test]
async fn only_the_same_agent_reporting_in_the_same_chat_fits() {
    let b = bakery().await;
    let agent = &b.chat["agent_ids"][0];
    let chat = &b.chat["id"];
    let second = ok(&b.me, "conversations.create", json!({"agent_ids": [agent]})).await;
    let helper = ok(&b.me, "agents.create", json!({"name": "Helper"})).await;
    for action in [
        json!({"agent_id": agent, "prompt": "Count", "conversation_id": second["id"]}),
        json!({"agent_id": agent, "prompt": "Count"}),
        json!({"agent_id": helper["id"], "prompt": "Count", "conversation_id": chat}),
        json!({"op": "dashboards.list", "input": {}}),
    ] {
        let other = routine(&b.me, action.clone()).await;
        assert_eq!(
            refused(&b.me, "routines.put_on_page", on(&b.board, "plan", &other)).await,
            Code::InvalidInput,
            "{action}"
        );
    }

    // Approved here, then sent to report in another chat: the button does not follow it.
    ok(&b.me, "routines.put_on_page", on(&b.board, "plan", &b.routine)).await;
    let moved = json!({
        "id": b.routine["id"], "title": "Count the loaves", "schedule": {"every": "1h"},
        "do": {"agent_id": agent, "prompt": "Count them", "conversation_id": second["id"]},
    });
    ok(&b.me, "routines.save", moved).await;
    let now = ok(&b.me, "routines.get", json!({"id": b.routine["id"]})).await;
    let input = press(on(&b.board, "plan", &now), "a");
    assert_eq!(refused(&b.me, "routines.run_from_page", input).await, Code::InvalidInput);
    assert_eq!(runs(&b.k), 0);
    b.k.shutdown().await;
}

#[tokio::test]
async fn a_page_keeps_the_chat_that_first_made_it() {
    let b = bakery().await;
    let second = ok(&b.me, "conversations.create", json!({"agent_ids": b.chat["agent_ids"]})).await;
    let there = turn(&b.me, &second).await;
    add_page(&there, &b.board["id"], "extra").await;
    add_page(&b.me, &b.board["id"], "mine").await;
    let list = ok(&b.me, "dashboards.page_routines", json!({"id": b.board["id"]})).await;
    let homes: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (text(&p["page"]), text(&p["origin"]["conversation_id"])))
        .collect();
    // The owner's own page has no chat behind it.
    assert_eq!(homes, [("plan", text(&b.chat["id"])), ("extra", text(&second["id"]))]);
    b.k.shutdown().await;
}

#[tokio::test]
async fn a_shared_or_closed_chat_ends_it() {
    let b = bakery().await;
    // A page made in a channel belongs to everyone there.
    let channel = ok(&b.me, "conversations.create", json!({"kind": "group"})).await;
    let public = make_page(&turn(&b.me, &channel).await).await;
    let list = ok(&b.me, "dashboards.page_routines", json!({"id": public["id"]})).await;
    assert_eq!(list, json!([]));
    assert_eq!(
        refused(&b.me, "routines.put_on_page", on(&public, "plan", &b.routine)).await,
        Code::NotAllowedNow
    );

    let at = on(&b.board, "plan", &b.routine);
    ok(&b.me, "routines.put_on_page", at.clone()).await;
    ok(&b.me, "conversations.archive", json!({"id": b.chat["id"]})).await;
    assert_eq!(refused(&b.me, "routines.run_from_page", press(at, "a")).await, Code::NotAllowedNow);
    let list = ok(&b.me, "dashboards.page_routines", json!({"id": b.board["id"]})).await;
    assert!(list[0].get("origin").is_none());
    assert_eq!(list[0]["routines"][0]["current"], false);
    assert_eq!(runs(&b.k), 0);
    b.k.shutdown().await;
}
