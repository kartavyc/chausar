//! Real workflow runs and agent admissions with workers left off so the same
//! pending requests are observed before and after a restart.
use chausar_kernel::{Clock, Code, Ctx, Home, Kernel, testkit};
use chausar_workflows::engine::{
    start::{self, NewRun},
    store::{self, Cause, Mode, Source},
};
use serde_json::{Value, json};

fn open(home: Home) -> Kernel {
    testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![
            Box::new(chausar_providers::testkit::module(chausar_providers::testkit::Scripted::echo())),
            Box::new(chausar_agents::Agents),
            Box::new(chausar_workflows::Workflows),
        ],
    )
}

fn request(k: &Kernel, source: Source, input: Value) -> Ctx {
    let ws = testkit::first_workspace(k);
    let r = k
        .db()
        .write(|tx| {
            let def = serde_json::from_value(json!({
                "nodes":[{"id":"start","kind":"trigger","config":{"on":"message"}},
                    {"id":"agent","kind":"agent","config":{"prompt":"Read a message"}}],
                "edges":[{"from":"start","to":"agent"}]
            }))?;
            let hash = store::keep(tx, &def)?;
            start::start(
                tx,
                NewRun {
                    workspace_id: ws.clone(),
                    workflow_id: Some(chausar_kernel::new_id("wf")),
                    routine_id: None,
                    version: Some(1),
                    hash,
                    title: "Incoming request".into(),
                    mode: Mode::Live,
                    cause: Cause { source, by: "system:workflows".into(), key: None },
                    trigger_node: Some("start".into()),
                    input,
                    options: Default::default(),
                    hands: vec![],
                },
            )
        })
        .unwrap();
    k.ctx(r.actor("agent", None), Some(&ws))
}

fn direct(k: &Kernel, person: &str) -> Ctx {
    request(k, Source::Message, json!({"channel":"slack","person_id":person,"from":"sender","text":"Hello"}))
}
async fn ask(c: &Ctx, key: &str) -> chausar_kernel::Result<Value> {
    c.call("agents.ask", json!({"prompt":"Read one request","background":true,"key":key})).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sender_has_two_places_across_workflows_and_devices_even_after_restart() {
    let home = testkit::temp_home();
    let k = open(home.clone());
    let a = direct(&k, "one");
    let b = request(
        &k,
        Source::Event,
        json!({"topic":"inbox","event":"received","data":{"channel":"telegram","person_id":"one","from":"other-handle"}}),
    );
    let first = ask(&a, "first").await.unwrap();
    ask(&b, "second").await.unwrap();
    assert_eq!(ask(&a, "third").await.unwrap_err().code, Code::RateLimited);
    assert_eq!(ask(&a, "first").await.unwrap()["run_id"], first["run_id"]);
    k.shutdown().await;
    let k = open(home);
    let later = direct(&k, "one");
    assert_eq!(ask(&later, "third").await.unwrap_err().code, Code::RateLimited);
    let owner = testkit::owner(&k);
    owner.call("runs.stop", json!({"id":first["run_id"]})).await.unwrap();
    ask(&later, "third").await.unwrap();
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_agent_has_twenty_places_without_starving_other_agents_or_the_owners_work() {
    let k = open(testkit::temp_home());
    for n in 0..19 {
        ask(&direct(&k, &format!("person{n}")), &format!("queued{n}")).await.unwrap();
    }
    let left = direct(&k, "a");
    let right = direct(&k, "b");
    let (a, b) = tokio::join!(
        tokio::spawn(async move { ask(&left, "left").await }),
        tokio::spawn(async move { ask(&right, "right").await })
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_ne!(a.is_ok(), b.is_ok());
    let err = a.err().or(b.err()).unwrap();
    assert_eq!(err.code, Code::RateLimited);
    assert!(err.message.contains("twenty"));
    let owner = testkit::owner(&k);
    owner.call("agents.create", json!({"name":"Asha"})).await.unwrap();
    let next = direct(&k, "another");
    next.call("agents.ask", json!({"agent_id":"Asha","prompt":"Another agent","background":true}))
        .await
        .unwrap();
    ask(&owner, "manual").await.unwrap();
    for (i, (source, channel)) in
        [(Source::Message, "gmail"), (Source::Schedule, "slack"), (Source::Webhook, "slack")]
            .iter()
            .enumerate()
    {
        let c = request(&k, *source, json!({"channel":channel,"person_id":"one"}));
        ask(&c, &format!("unrelated{i}")).await.unwrap();
    }
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn provider_ids_without_a_person_are_scoped_to_channel_and_connection() {
    let k = open(testkit::temp_home());
    let sender = |channel: &str, connection: &str, author: &str| {
        request(&k, Source::Message, json!({"channel":channel, "connection_id":connection, "from":author}))
    };
    ask(&sender("discord", "alpha", "123"), "one").await.unwrap();
    ask(&sender("discord", "alpha", "123"), "two").await.unwrap();
    let third = ask(&sender("discord", "alpha", "123"), "three").await.unwrap_err();
    assert_eq!(third.code, Code::RateLimited);
    assert!(third.message.contains("two"));
    ask(&sender("discord", "beta", "123"), "other-account").await.unwrap();
    ask(&sender("whatsapp", "alpha", "123"), "other-channel").await.unwrap();
    ask(&sender("discord", "alpha", "456"), "other-person").await.unwrap();
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retry_key_never_returns_another_callers_or_another_requests_run() {
    let k = open(testkit::temp_home());
    let owner = testkit::owner(&k);
    let first = json!({"prompt":"Recheck stock", "key":"one", "background":true,
            "context":{"a":3,"b":4}, "tools":["memory.search","files.read"]});
    let run = owner.call("agents.ask", first.clone()).await.unwrap();
    let retry = json!({"prompt":"Recheck stock", "key":"one", "background":true,
            "context":{"b":4,"a":3}, "tools":["files.read","memory.search","files.read"]});
    assert_eq!(owner.call("agents.ask", retry).await.unwrap(), run);
    for caller in [direct(&k, "another"), owner.clone().with_paired(true)] {
        assert_eq!(caller.call("agents.ask", first.clone()).await.unwrap_err().code, Code::Conflict);
    }
    let other = owner.call("agents.create", json!({"name":"Bela"})).await.unwrap();
    for (field, changed) in [
        ("agent_id", other["id"].clone()),
        ("context", json!({"a":3,"b":5})),
        ("prompt", json!("Discard stock")),
        ("budget", json!({"turns":3})),
        ("choice", json!({"model":"other"})),
        ("tools", json!(["files.read"])),
    ] {
        let mut input = first.clone();
        input[field] = changed;
        assert_eq!(owner.call("agents.ask", input).await.unwrap_err().code, Code::Conflict, "{field}");
    }
    k.shutdown().await;
}
