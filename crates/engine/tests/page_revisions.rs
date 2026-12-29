//! The owner asks the agent that made a page for a draft. Chats, pages, runs and jobs are the real
//! ones. The only provider is an in-process script, so no account, network or person is involved.
use chausar_agents::Agents;
use chausar_dashboards::Dashboards;
use chausar_kernel::testkit::{self, eventually};
use chausar_kernel::{Actor, Clock, Code, Ctx, Kernel, Module, Role};
use chausar_providers::testkit::{Scripted, Step, answer, data, fail, module};
use chausar_server::ServerModule;
use serde_json::{Value, json};
use std::sync::Arc;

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
fn modules(model: &Arc<Scripted>) -> Vec<Box<dyn Module>> {
    vec![
        Box::new(module(model.clone())),
        Box::new(Agents),
        Box::new(Dashboards),
        Box::new(ServerModule::default()),
    ]
}

struct Bakery {
    k: Kernel,
    me: Ctx,
    model: Arc<Scripted>,
    chat: Value,
    bot: Ctx,
    board: Value,
    comment: Value,
}
/// A page the agent made in the owner's private chat, with a comment on one of its cards.
async fn bakery() -> Bakery {
    let model = Scripted::new([answer("Made it.")]);
    let k = testkit::kernel(modules(&model)).await;
    let me = testkit::owner(&k);
    let chat = ok(&me, "conversations.create", json!({})).await;
    let agent = chat["agent_ids"][0].clone();
    let message = json!({"conversation_id": chat["id"], "to": [agent], "text": "Private: the rent is late"});
    let sent = ok(&me, "messages.send", message).await;
    let run = text(&sent["run_id"]).to_string();
    settled(&k, &run).await;
    let bot = k.ctx(Actor::Agent { agent_id: text(&agent).into(), run_id: run }, me.workspace().ok());
    let card = |id: &str, title: &str, text: &str| json!({"id": id, "kind": "text", "title": title, "options": {"text": text}});
    let widgets = [card("oven", "Oven", "Heat at six"), card("till", "Till", "The code is 4711")];
    // Straight into the module, as the run itself is over by now.
    let page = json!({"id": "plan", "title": "Plan", "widgets": widgets});
    let board = ok(&me, "dashboards.save", json!({"title": "Bakery week", "pages": [page]})).await;
    k.db()
        .write(|tx| {
            Ok(tx.execute(
                "INSERT INTO dashboard_page_origins(dashboard_id,workspace_id,page_id,version,agent_id,run_id)
                 SELECT id, workspace_id, 'plan', 1, ?, ? FROM dashboards WHERE id=?",
                [text(&agent), bot.actor.run_id().unwrap(), text(&board["id"])],
            )?)
        })
        .unwrap();
    let said = json!({"id": board["id"], "widget": "oven", "text": "We have two", "version": 1});
    let comment = ok(&me, "dashboards.comment", said).await;
    Bakery { k, me, model, chat, bot, board, comment }
}
async fn settled(k: &Kernel, run: &str) {
    eventually("the run to end", || {
        k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT state IN ('done','stopped','failed') FROM runs WHERE id=?",
                    [run],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
}
impl Bakery {
    fn scope(&self) -> Value {
        json!({
            "id": self.board["id"], "comment": self.comment["id"], "stamp": self.comment["stamp"],
            "version": 1, "page": "plan", "cards": ["oven"], "request": "Keep it short"
        })
    }
    /// Look at what would be shared, then ask for just that.
    async fn ask(&self, scope: Value, after: Value) -> Value {
        ok(&self.me, "dashboards.revision_ask", self.agreed(scope, after).await).await
    }
    async fn agreed(&self, scope: Value, after: Value) -> Value {
        let brief = ok(&self.me, "dashboards.revision_brief", scope.clone()).await;
        json!({"scope": scope, "content": brief["content"], "after": after})
    }
    async fn read(&self, c: &Ctx) -> Value {
        ok(c, "dashboards.comments", json!({"id": self.board["id"]})).await[0].clone()
    }
    fn state(&self, id: &Value) -> String {
        self.k
            .db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT state FROM dashboard_revision_requests WHERE id=?",
                    [text(id)],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    }
    async fn over(&self, id: &Value) -> Value {
        eventually("the request to end", || self.state(id) != "working").await;
        self.read(&self.me).await
    }
    async fn version(&self) -> Value {
        ok(&self.me, "dashboards.get", json!({"id": self.board["id"]})).await["version"].clone()
    }
    fn count(&self, table: &str) -> i64 {
        self.k
            .db()
            .read(|c| Ok(c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?))
            .unwrap()
    }
    /// How often the agent was asked for a revision.
    fn turns(&self) -> usize {
        self.model.seen().iter().filter(|s| s.text().contains("Suggest a revision")).count()
    }
    /// A teammate with a paired device.
    fn mate(&self, id: &str, role: Role) -> Ctx {
        let ws = self.me.workspace().unwrap();
        let name = if role == Role::Viewer { "viewer" } else { "member" };
        self.k
            .db()
            .write(|tx| {
                Ok(tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?1,0,?3)",
                    [id, name, &json!([ws]).to_string()],
                )?)
            })
            .unwrap();
        self.k.ctx(Actor::Person { device_id: id.into(), role }, Some(ws)).with_device(Some(id), true)
    }
    fn draft(&self, comment: &Value) -> Value {
        json!({"id": self.board["id"], "revision": comment["draft"]})
    }
}
fn title(value: &str) -> Value {
    json!({"card": 1, "field": "title", "value": value})
}
fn changes(all: Vec<Value>) -> Step {
    data(json!({ "changes": all }))
}

#[tokio::test]
async fn the_original_agent_drafts_and_the_owner_publishes() {
    let b = bakery().await;
    b.model.then([changes(vec![title("Ovens"), json!({"card": 2, "field": "title", "value": "Reached"})])]);
    let brief = ok(&b.me, "dashboards.revision_brief", b.scope()).await;
    assert_eq!(brief["agent_id"], b.chat["agent_ids"][0]);
    assert_eq!(b.turns(), 0, "looking asks nobody");
    let asked = b.ask(b.scope(), Value::Null).await;
    let comment = b.over(&asked["id"]).await;
    assert_eq!((&comment["request"]["state"], &comment["request"]["left_out"]), (&json!("ready"), &json!(1)));

    // The agent got the chosen card and the comment. Not the other card, a note's text or the chat.
    let seen = b.model.last().unwrap();
    assert!(seen.text().contains("We have two") && seen.text().contains("Keep it short"));
    let all = format!("{seen:?}");
    for private in ["Till", "4711", "Heat at six", "the rent is late"] {
        assert!(!all.contains(private), "{private}");
    }
    assert!(seen.tools.is_empty() && !seen.own_tools);

    // A draft is not the dashboard. It says where it came from and what publishing would change.
    assert_eq!(b.version().await, 1);
    let draft = ok(&b.me, "dashboards.revision", b.draft(&comment)).await;
    assert_eq!(draft["request"]["id"], asked["id"]);
    assert_eq!(
        draft["changes"],
        json!([{"widget_id": "oven", "card": "Oven", "field": "title", "before": "Oven", "after": "Ovens"}])
    );
    let saved = ok(&b.me, "dashboards.revision_publish", b.draft(&comment)).await;
    assert_eq!((&saved["version"], &saved["pages"][0]["widgets"][0]["title"]), (&json!(2), &json!("Ovens")));
    assert_eq!(b.read(&b.me).await["state"], "resolved");
    b.k.shutdown().await;
}

#[tokio::test]
async fn a_lost_answer_is_found_and_a_failure_is_asked_again_once() {
    let b = bakery().await;
    b.model.then([fail(Code::InvalidInput, "The model said no.")]);
    let first = b.agreed(b.scope(), Value::Null).await;
    let asked = ok(&b.me, "dashboards.revision_ask", first.clone()).await;
    // The same request again, as after a lost answer.
    assert_eq!(ok(&b.me, "dashboards.revision_ask", first.clone()).await["id"], asked["id"]);
    let failed = b.over(&asked["id"]).await;
    assert_eq!(failed["request"]["state"], "failed");
    assert!(!text(&failed["request"]["problem"]["message"]).is_empty());
    assert!(failed.get("draft").is_none() && b.version().await == 1);
    assert_eq!(ok(&b.me, "dashboards.revision_ask", first).await["id"], asked["id"]);
    assert_eq!(b.count("dashboard_revision_requests"), 1);

    // Trying again is a request of its own, with a run of its own.
    b.model.then([changes(vec![title("Ovens")])]);
    let again = b.agreed(b.scope(), asked["id"].clone()).await;
    let (x, y) = tokio::join!(
        b.me.call("dashboards.revision_ask", again.clone()),
        b.me.call("dashboards.revision_ask", again)
    );
    let second = x.unwrap();
    assert_eq!(second["id"], y.unwrap()["id"]);
    assert_ne!(second["id"], asked["id"]);
    assert_eq!(b.over(&second["id"]).await["request"]["state"], "ready");
    assert_eq!((b.count("dashboard_revision_requests"), b.count("dashboard_revisions")), (2, 1));

    // Somebody who last saw the first one looks again before anything is asked.
    let late = b.agreed(b.scope(), Value::Null).await;
    assert_eq!(refused(&b.me, "dashboards.revision_ask", late).await, Code::Conflict);
    // With a draft waiting, that one comes first.
    let third = b.agreed(b.scope(), second["id"].clone()).await;
    assert_eq!(refused(&b.me, "dashboards.revision_ask", third).await, Code::NotAllowedNow);
    b.k.shutdown().await;
}

#[tokio::test]
async fn an_answer_that_changes_nothing_leaves_no_draft() {
    let b = bakery().await;
    let mut last = Value::Null;
    for useless in [vec![], vec![title("Oven")], vec![json!({"card": 7, "field": "title", "value": "Lost"})]]
    {
        b.model.then([changes(useless)]);
        let asked = b.ask(b.scope(), last).await;
        let comment = b.over(&asked["id"]).await;
        assert_eq!(comment["request"]["state"], "failed");
        assert!(comment.get("draft").is_none());
        last = asked["id"].clone();
    }
    assert_eq!(b.count("dashboard_revisions"), 0);
    b.k.shutdown().await;
}

#[tokio::test]
async fn an_edit_while_the_agent_works_wins() {
    let b = bakery().await;
    let what = b.agreed(b.scope(), Value::Null).await;
    b.model.then([Step::Pause(std::time::Duration::from_millis(400)), changes(vec![title("Ovens")])]);
    let asked = ok(&b.me, "dashboards.revision_ask", what.clone()).await;
    let mut now = b.board.clone();
    now["pages"][0]["widgets"][1]["title"] = json!("Counter");
    ok(
        &b.me,
        "dashboards.save",
        json!({"id": now["id"], "version": 1, "title": now["title"], "pages": now["pages"]}),
    )
    .await;
    let comment = b.over(&asked["id"]).await;
    assert_eq!(comment["request"]["state"], "failed");
    assert!(comment.get("draft").is_none());

    // What was agreed to for the old version does not count for the new one.
    let mut stale = what;
    stale["after"] = asked["id"].clone();
    assert_eq!(refused(&b.me, "dashboards.revision_ask", stale.clone()).await, Code::Conflict);
    stale["scope"]["version"] = json!(2);
    assert_eq!(refused(&b.me, "dashboards.revision_ask", stale).await, Code::Conflict);
    let kept = ok(&b.me, "dashboards.get", json!({"id": b.board["id"]})).await;
    let titles: Vec<_> = (0..2).map(|i| text(&kept["pages"][0]["widgets"][i]["title"])).collect();
    assert_eq!((&kept["version"], titles), (&json!(2), vec!["Oven", "Counter"]));
    b.k.shutdown().await;
}

#[tokio::test]
async fn stopping_or_resolving_ends_the_run_too() {
    let b = bakery().await;
    b.model.then([Step::Hang]);
    let asked = b.ask(b.scope(), Value::Null).await;
    eventually("the agent to start", || b.turns() == 1).await;
    // Meanwhile nobody can put another draft in its way.
    let mut pages = b.board["pages"].clone();
    pages[0]["widgets"][0]["title"] = json!("Mine");
    let mine =
        json!({"id": b.board["id"], "comment": b.comment["id"], "stamp": 0, "version": 1, "pages": pages});
    assert_eq!(refused(&b.me, "dashboards.revision_draft", mine.clone()).await, Code::NotAllowedNow);
    let which = json!({"id": b.board["id"], "request": asked["id"]});
    ok(&b.me, "dashboards.revision_stop", which.clone()).await;
    ok(&b.me, "dashboards.revision_stop", which).await;
    assert_eq!(b.state(&asked["id"]), "stopped");
    settled(&b.k, &b.model.last().unwrap().run_id).await;

    b.model.then([Step::Hang]);
    let second = b.ask(b.scope(), asked["id"].clone()).await;
    eventually("the agent to start again", || b.turns() == 2).await;
    let close = json!({"id": b.board["id"], "comment": b.comment["id"], "resolved": true, "stamp": 0});
    ok(&b.me, "dashboards.comment_resolve", close).await;
    assert_eq!(b.state(&second["id"]), "stopped");
    settled(&b.k, &b.model.last().unwrap().run_id).await;
    assert_eq!((b.count("dashboard_revisions"), b.version().await), (0, json!(1)));
    b.k.shutdown().await;
}

#[tokio::test]
async fn a_restart_goes_on_with_the_same_request() {
    let b = bakery().await;
    b.model.then([Step::Hang]);
    let asked = b.ask(b.scope(), Value::Null).await;
    eventually("the agent to start", || b.turns() == 1).await;
    let run = b.model.last().unwrap().run_id;
    let home = testkit::power_cut(&b.k).home(&b.k).await;
    let model = Scripted::replying(|_| vec![changes(vec![title("Ovens")])]);
    let k = testkit::open(home, Clock::manual(testkit::START + 60_000), modules(&model));
    k.start().await.unwrap();
    let me = testkit::owner(&k);
    let b = Bakery { k, me, model, ..b };
    let comment = b.over(&asked["id"]).await;
    assert_eq!((&comment["request"]["id"], &comment["request"]["state"]), (&asked["id"], &json!("ready")));
    assert!(b.model.seen().iter().all(|s| s.run_id == run), "no second run");
    assert_eq!((b.count("dashboard_revision_requests"), b.count("dashboard_revisions")), (1, 1));
    b.k.shutdown().await;
}

#[tokio::test]
async fn nobody_but_the_owner_asks_stops_or_learns_of_it() {
    let b = bakery().await;
    b.model.then([changes(vec![title("Ovens")])]);
    let what = b.agreed(b.scope(), Value::Null).await;
    let mates = [b.mate("asha", Role::Member), b.mate("ravi", Role::Viewer)];
    for other in mates.iter().chain([&b.bot]) {
        for (op, input) in [
            ("dashboards.revision_brief", b.scope()),
            ("dashboards.revision_ask", what.clone()),
            ("dashboards.revision_stop", json!({"id": b.board["id"], "request": "rvq_1"})),
        ] {
            assert_eq!(refused(other, op, input).await, Code::Denied, "{op} {}", other.actor);
        }
    }
    let asked = ok(&b.me, "dashboards.revision_ask", what).await;
    let mine = b.over(&asked["id"]).await;
    for other in &mates {
        let theirs = b.read(other).await;
        assert!(theirs.get("request").is_none() && theirs.get("draft").is_none(), "{}", other.actor);
    }
    let heard: i64 =
        b.k.db()
            .read(|c| {
                let sql = "SELECT count(*) FROM events WHERE entity_id=?1 OR instr(data, ?1) > 0";
                Ok(c.query_row(sql, [text(&mine["draft"])], |r| r.get(0))?)
            })
            .unwrap();
    assert_eq!(heard, 0, "no event names the waiting draft");
    b.k.shutdown().await;
}

#[tokio::test]
async fn only_an_open_private_chat_with_its_maker_can_be_asked() {
    let b = bakery().await;
    // The owner's own page has nobody behind it, and a card is asked about on its own page.
    let mut pages = b.board["pages"].clone();
    pages.as_array_mut().unwrap().push(json!({"id": "mine", "title": "Mine", "widgets": []}));
    let input = json!({"id": b.board["id"], "version": 1, "title": "Bakery week", "pages": pages});
    ok(&b.me, "dashboards.save", input).await;
    let all = json!({"id": b.board["id"], "text": "Say more", "version": 2});
    let on_all = ok(&b.me, "dashboards.comment", all).await;
    let mut scope = b.scope();
    scope["version"] = json!(2);
    let with = |at: &str, to: Value| {
        let mut s = scope.clone();
        s[at] = to;
        s
    };
    assert_eq!(
        refused(&b.me, "dashboards.revision_brief", with("page", json!("mine"))).await,
        Code::InvalidInput
    );
    assert_eq!(
        refused(&b.me, "dashboards.revision_brief", with("cards", json!(["van"]))).await,
        Code::InvalidInput
    );
    let mut other = with("comment", on_all["id"].clone());
    ok(&b.me, "dashboards.revision_brief", other.clone()).await;
    (other["page"], other["cards"]) = (json!("mine"), json!([]));
    assert_eq!(refused(&b.me, "dashboards.revision_brief", other).await, Code::NotAllowedNow);

    let what = b.agreed(scope, Value::Null).await;
    ok(&b.me, "conversations.archive", json!({"id": b.chat["id"]})).await;
    assert_eq!(refused(&b.me, "dashboards.revision_ask", what).await, Code::NotAllowedNow);
    assert_eq!((b.count("dashboard_revision_requests"), b.turns()), (0, 0));
    b.k.shutdown().await;
}

#[tokio::test]
async fn the_lifecycle_is_sound() {
    let k = testkit::kernel(vec![Box::new(Dashboards)]).await;
    let machines = k.machines();
    let m = machines.iter().find(|m| m.name == "dashboard revision request").expect("registered");
    assert_eq!(m.audit(), Vec::<String>::new());
}
