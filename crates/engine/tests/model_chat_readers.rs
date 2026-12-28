//! Synthetic paired devices and provider. The model request context uses the same
//! operation as the bot API, and desktop actions use the ordinary workspace context.
use chausar_kernel::{Actor, Code, Ctx, Kernel, Role, Signal, new_id, rusqlite::params, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call, say};
use serde_json::{Value, json};
use std::sync::Arc;

struct Desk {
    k: Kernel,
    owner: Ctx,
    first: Ctx,
    second: Ctx,
    ws: String,
    bot: String,
}

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn field(v: &Value, name: &str) -> String {
    v[name].as_str().unwrap().to_owned()
}

impl Desk {
    async fn start(brain: Arc<Scripted>) -> Self {
        let mut modules = chausar_engine::modules();
        modules.retain(|m| m.name() != "providers");
        modules.push(Box::new(chausar_providers::testkit::module(brain)));
        let k = testkit::kernel(modules).await;
        let ws = field(
            &op(&testkit::owner(&k), "workspaces.create", json!({"name":"Reader lab","kind":"business"}))
                .await,
            "id",
        );
        let owner = k.ctx(Actor::Owner, Some(&ws));
        let bot = field(
            &op(&owner, "agents.create", json!({"name":"Shared bot","autonomy":"autonomous","network":true}))
                .await,
            "id",
        );
        let first_id = new_id("dev");
        let second_id = new_id("dev");
        k.db()
            .write(|tx| {
                for id in [&first_id, &second_id] {
                    tx.execute(
                        "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                         VALUES(?1,?1,'member',?1,0,?2)",
                        params![id, json!([ws]).to_string()],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        let member = |device_id| k.ctx(Actor::Person { device_id, role: Role::Member }, Some(&ws));
        let (first, second) = (member(first_id), member(second_id));
        Self { k, owner, first, second, ws, bot }
    }

    async fn model_turn(&self, reader: &Ctx, text: &str) -> Value {
        self.model_turn_to(reader, &self.bot, text).await
    }

    async fn model_turn_to(&self, reader: &Ctx, bot: &str, text: &str) -> Value {
        let api = reader.clone().with_paired(true).with_remote_origin(true).with_model_request(new_id("req"));
        op(&api, "messages.send", json!({"to":[bot],"text":text})).await
    }

    async fn run(&self, reader: &Ctx, sent: &Value) -> Value {
        op(reader, "runs.get", json!({"id":sent["run_id"]})).await
    }

    async fn wait(&self, sent: &Value, expected: &str) {
        let run = field(sent, "run_id");
        testkit::eventually(expected, || {
            self.k
                .db()
                .read(|db| {
                    Ok(db.query_row("SELECT state FROM runs WHERE id=?", [&run], |r| r.get::<_, String>(0))?)
                })
                .is_ok_and(|state| state == expected)
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_readers_of_one_bot_cannot_read_or_stop_each_others_turns() {
    let brain = Scripted::replying(|turn| {
        if turn.text().contains("needle") {
            vec![say("A private partial reply"), Step::Hang]
        } else {
            vec![answer("Second reader reply")]
        }
    });
    let d = Desk::start(brain.clone()).await;
    let seq = d.k.db().last_seq().unwrap();
    let mut signals = d.k.signals();
    let first = d.model_turn(&d.first, "needle from the first reader").await;
    let first_chat = field(&d.run(&d.first, &first).await, "conversation_id");
    let first_run = field(&first, "run_id");
    let first_message = field(&first, "message_id");
    let signal: Arc<Signal> = tokio::time::timeout(std::time::Duration::from_secs(8), async {
        loop {
            let signal = signals.recv().await.unwrap();
            if signal.channel == first_chat && matches!(signal.kind.as_str(), "part" | "delta") {
                break signal;
            }
        }
    })
    .await
    .unwrap();
    let second_actor = &d.second.actor;
    let first_actor = &d.first.actor;
    let theirs = d.k.theirs(second_actor, Some(&d.ws)).unwrap();
    assert!(d.k.may_hear_signal(first_actor, &theirs, &signal));
    assert!(!d.k.may_hear_signal(second_actor, &theirs, &signal));
    assert!(!d.k.may_hear_signal(&Actor::Owner, &theirs, &signal));
    let listed = op(&d.second, "agents.list", json!({})).await;
    let bot = listed.as_array().unwrap().iter().find(|a| a["id"] == d.bot).unwrap();
    assert!(bot["run_id"].is_null());
    assert_eq!(bot["unread"], 0);
    let events = d.k.db().events_after(seq, 500).unwrap();
    for id in [&first_chat, &first_run, &first_message] {
        let event = events.iter().find(|e| e.entity_id == *id && e.kind == "created").unwrap();
        assert!(d.k.event_for(first_actor, &theirs, event.clone()).is_some());
        assert!(d.k.event_for(second_actor, &theirs, event.clone()).is_none());
    }
    let second = d.model_turn(&d.second, "Nothing from the first transcript").await;
    d.wait(&second, "done").await;
    let second_chat = field(&d.run(&d.second, &second).await, "conversation_id");
    assert_ne!(first_chat, second_chat);
    assert!(
        brain
            .seen()
            .iter()
            .find(|t| t.run_id == second["run_id"].as_str().unwrap())
            .unwrap()
            .history
            .is_empty()
    );

    let found = op(&d.second, "conversations.list", json!({"agent_id":d.bot,"limit":1})).await;
    assert_eq!(found[0]["id"], second_chat);
    let found =
        op(&d.second, "conversations.list", json!({"agent_id":d.bot,"history":{"title":"Model client"}}))
            .await;
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["id"], second_chat);
    let found = op(&d.second, "runs.list", json!({"agent_id":d.bot})).await;
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["id"], second["run_id"]);
    assert_eq!(op(&d.second, "messages.search", json!({"query":"needle"})).await, json!([]));
    assert_eq!(
        op(&d.first, "messages.search", json!({"query":"needle","limit":1})).await[0]["message_id"],
        first_message
    );
    assert!(!op(&d.second, "activity.list", json!({})).await.to_string().contains(&first_chat));
    for (name, input) in [
        ("conversations.get", json!({"id":first_chat})),
        ("messages.get", json!({"id":first_message})),
        ("messages.list", json!({"conversation_id":first_chat})),
        ("messages.send", json!({"conversation_id":first_chat,"text":"Intruding"})),
        ("runs.get", json!({"id":first_run})),
        ("runs.stop", json!({"id":first_run})),
        ("runs.stop", json!({"conversation_id":first_chat})),
        ("runs.resume", json!({"id":first_run})),
    ] {
        assert_eq!(d.second.call(name, input).await.unwrap_err().code, Code::NotFound, "{name}");
    }
    for input in [json!({"agent_id":d.bot}), json!({"all":true})] {
        assert_eq!(op(&d.second, "runs.stop", input).await["stopped"], 0);
        assert_eq!(d.run(&d.first, &first).await["state"], "working");
    }
    let Actor::Person { device_id, .. } = &d.second.actor else { unreachable!() };
    op(
        &d.owner,
        "devices.set_agents",
        json!({
            "id":device_id,
            "workspace_id":d.ws,
            "agents":{(d.bot.clone()):"chat"}
        }),
    )
    .await;
    assert_eq!(d.second.call("runs.stop", json!({"id":first_run})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(op(&d.first, "runs.stop", json!({"id":first_run})).await["stopped"], 1);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_reader_can_alternate_between_the_desktop_and_bot_without_exporting_or_forwarding() {
    let brain = Scripted::replying(|_| {
        vec![
            call("files.write", json!({"path":"should-not-exist.txt","text":"Fictional"})),
            answer("Synthetic answer"),
        ]
    });
    let d = Desk::start(brain.clone()).await;
    let outside = testkit::temp_home();
    let project = outside.dir("project").unwrap().canonicalize().unwrap();
    op(&d.owner, "agents.update", json!({"id": d.bot, "extra_dirs": [project]})).await;
    let home = d.k.home().root().canonicalize().unwrap();
    let first = d.model_turn(&d.first, "Fictional outside prompt").await;
    d.wait(&first, "done").await;
    let chat = field(&d.run(&d.first, &first).await, "conversation_id");
    let in_app = op(
        &d.first,
        "messages.send",
        json!({
            "conversation_id":chat,"text":"Fictional desktop prompt","files":[],"expect_files":[]
        }),
    )
    .await;
    d.wait(&in_app, "done").await;
    assert_eq!(d.run(&d.first, &in_app).await["conversation_id"], chat);
    let again = d.model_turn(&d.first, "Fictional return to API").await;
    d.wait(&again, "done").await;
    assert_eq!(d.run(&d.first, &again).await["conversation_id"], chat);
    let turns = brain.seen();
    assert_eq!(turns.len(), 3);
    for turn in &turns {
        assert!(turn.text().contains("<outside source=\"model client\">"));
        assert!(turn.tools.is_empty() && !turn.network && !turn.own_tools && !turn.had_mcp);
        assert!(turn.extra_dirs.is_empty() && turn.cwd.is_absolute() && !turn.cwd.starts_with(&home));
        assert_eq!(turn.results.len(), 1);
        assert!(turn.results[0].is_err());
    }
    assert_ne!(turns[0].cwd, turns[1].cwd);
    assert_ne!(turns[1].cwd, turns[2].cwd);
    std::fs::remove_dir_all(outside.root()).unwrap();
    assert!(turns[1].history.iter().any(|m| m.text.contains("Fictional outside prompt")));
    assert!(turns[2].history.iter().any(|m| m.text.contains("Fictional desktop prompt")));

    let channel = field(
        &op(
            &d.owner,
            "conversations.create",
            json!({
                "title":"Fictional public room","kind":"group","agent_ids":[d.bot]
            }),
        )
        .await,
        "id",
    );
    let message = op(&d.first, "messages.get", json!({"id":first["message_id"]})).await;
    let source = json!({"conversation_id":channel,"source_id":message["id"],"source_updated_at":message["updated_at"]});
    assert_eq!(
        d.first.call("messages.forward_preview", source.clone()).await.unwrap_err().code,
        Code::Conflict
    );
    assert_eq!(
        d.first
            .call(
                "messages.forward",
                json!({
                    "source":source,"revision":"reviewed","request_id":"7b21e08a-178a-48ba-9a01-321ef533735d"
                })
            )
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    assert_eq!(op(&d.first, "messages.list", json!({"conversation_id":channel})).await, json!([]));
    assert!(d.first.call("conversations.branch", json!({"id":chat})).await.is_err());

    let archive = d.k.home().root().join("reader-fixture.chausar");
    chausar_server::transfer::pack::export(&d.k, &d.ws, None, &archive).unwrap();
    let bytes = std::fs::read(archive).unwrap();
    let contents = String::from_utf8_lossy(&bytes);
    assert!(contents.contains("Fictional public room"));
    for word in [
        "Fictional outside prompt",
        "Fictional desktop prompt",
        "Fictional return to API",
        "Synthetic answer",
        "model-client:",
    ] {
        assert!(!contents.contains(word), "{word}");
    }
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renewed_workspace_grant_starts_a_fresh_conversation() {
    let brain = Scripted::replying(|_| vec![answer("Synthetic reply")]);
    let d = Desk::start(brain.clone()).await;
    let first = d.model_turn(&d.first, "Fictional earlier grant").await;
    d.wait(&first, "done").await;
    let old_chat = field(&d.run(&d.first, &first).await, "conversation_id");
    let Actor::Person { device_id, .. } = &d.first.actor else { unreachable!() };
    for workspace in [testkit::first_workspace(&d.k), d.ws.clone()] {
        op(&d.owner, "devices.set_workspaces", json!({"id":device_id,"workspaces":[workspace]})).await;
        assert_eq!(
            d.first.call("conversations.get", json!({"id":old_chat})).await.unwrap_err().code,
            Code::NotFound
        );
    }
    let fresh = d.model_turn(&d.first, "Fictional renewed grant").await;
    d.wait(&fresh, "done").await;
    assert_ne!(d.run(&d.first, &fresh).await["conversation_id"], old_chat);
    assert!(brain.last().unwrap().history.is_empty());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_with_two_bots_cannot_redirect_a_private_chat_through_ask() {
    let brain = Scripted::replying(|_| vec![answer("Synthetic reply")]);
    let d = Desk::start(brain.clone()).await;
    let other_bot = field(&op(&d.owner, "agents.create", json!({"name":"Other authorized bot"})).await, "id");
    for member in [&d.first, &d.second] {
        let Actor::Person { device_id, .. } = &member.actor else { unreachable!() };
        op(
            &d.owner,
            "devices.set_agents",
            json!({"id":device_id,"workspace_id":d.ws,"agents":{(&d.bot):"chat",(&other_bot):"chat"}}),
        )
        .await;
    }
    let original = d.model_turn(&d.first, "Fictional private history").await;
    d.wait(&original, "done").await;
    let chat = field(&d.run(&d.first, &original).await, "conversation_id");
    for (reader, bot) in [(&d.first, &other_bot), (&d.first, &d.bot), (&d.second, &other_bot)] {
        let denied = reader
            .call(
                "agents.ask",
                json!({"agent_id":bot,"conversation_id":chat,"prompt":"Reuse that history","background":true}),
            )
            .await
            .unwrap_err();
        assert_eq!(denied.code, Code::NotFound);
    }
    assert_eq!(brain.seen().len(), 1);
    let runs = op(&d.first, "runs.list", json!({"conversation_id":chat})).await;
    assert_eq!(runs.as_array().unwrap().len(), 1);
    assert_eq!(runs[0]["id"], original["run_id"]);

    let desktop =
        op(&d.first, "messages.send", json!({"conversation_id":chat,"text":"Desktop follow-up"})).await;
    d.wait(&desktop, "done").await;
    let again = d.model_turn(&d.first, "API follow-up").await;
    d.wait(&again, "done").await;
    for sent in [&desktop, &again] {
        assert_eq!(d.run(&d.first, sent).await["conversation_id"], chat);
    }
    let separate = d.model_turn_to(&d.first, &other_bot, "Start with the other bot").await;
    d.wait(&separate, "done").await;
    assert_ne!(d.run(&d.first, &separate).await["conversation_id"], chat);
    let turns = brain.seen();
    assert_eq!(turns.len(), 4);
    assert!(turns[1].history.iter().any(|m| m.text.contains("Fictional private history")));
    assert!(turns[2].history.iter().any(|m| m.text.contains("Desktop follow-up")));
    assert!(turns[3].history.is_empty());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn annual_totals_only_count_activity_visible_to_the_reader() {
    let d = Desk::start(Scripted::replying(|_| vec![answer("Synthetic reply")])).await;
    let shared = op(&d.owner, "conversations.create", json!({"agent_ids":[d.bot]})).await;
    let sent =
        op(&d.owner, "messages.send", json!({"conversation_id":shared["id"],"text":"Shared text"})).await;
    d.wait(&sent, "done").await;
    let baseline = op(&d.owner, "conversations.year", json!({})).await;
    assert_eq!(baseline["messages"], 1);
    assert_eq!(baseline["replies"], 1);
    assert_eq!(baseline["runs_done"], 1);

    let first = d.model_turn(&d.first, "First reader's text").await;
    d.wait(&first, "done").await;
    let first_chat = field(&d.run(&d.first, &first).await, "conversation_id");
    let task = op(
        &d.first,
        "tasks.create",
        json!({"title":"Fictional private task","about":{"type":"conversation","id":first_chat}}),
    )
    .await;
    op(&d.first, "tasks.update", json!({"id":task["id"],"event":"finish"})).await;
    // Retained work can link to a private run while its own chat is shared.
    d.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO runs(id,workspace_id,conversation_id,agent_id,parent_run_id,root_run_id,
                   depth,kind,title,state,budget,choice,autonomy,actor,created_at,ended_at,updated_at)
                 SELECT ?1,workspace_id,?2,agent_id,id,root_run_id,1,'ask',title,'done',budget,choice,
                   autonomy,actor,created_at,ended_at,updated_at FROM runs WHERE id=?3",
                params![new_id("run"), field(&shared, "id"), field(&first, "run_id")],
            )?;
            Ok(())
        })
        .unwrap();
    let first_year = op(&d.first, "conversations.year", json!({})).await;
    assert_eq!(first_year["messages"], 2);
    assert_eq!(first_year["conversations"], 2);
    assert_eq!(first_year["replies"], 2);
    assert_eq!(first_year["peak_messages"], 2);
    assert_eq!(first_year["runs_done"], 3);
    assert_eq!(first_year["helpers_done"], 1);
    assert_eq!(first_year["tasks_done"], 1);
    assert_eq!(op(&d.second, "conversations.year", json!({})).await, baseline);
    assert_eq!(op(&d.owner, "conversations.year", json!({})).await, baseline);

    let second = d.model_turn(&d.second, "Second reader's text").await;
    d.wait(&second, "done").await;
    let second_year = op(&d.second, "conversations.year", json!({})).await;
    assert_eq!(second_year["messages"], 2);
    assert_eq!(second_year["replies"], 2);
    assert_eq!(second_year["runs_done"], 2);
    assert_eq!(second_year["helpers_done"], 0);
    assert_eq!(second_year["tasks_done"], 0);
    assert_eq!(op(&d.first, "conversations.year", json!({})).await, first_year);
    assert_eq!(op(&d.owner, "conversations.year", json!({})).await, baseline);
    d.k.shutdown().await;
}

#[path = "model_chat_readers/member_memory.rs"]
mod member_memory;
