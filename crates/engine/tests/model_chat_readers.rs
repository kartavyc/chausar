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
        let api = reader.clone().with_paired(true).with_remote_origin(true).with_model_request(new_id("req"));
        op(&api, "messages.send", json!({"to":[self.bot],"text":text})).await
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
