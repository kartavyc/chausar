mod common;

use chausar_kernel::{Actor, Code, Forget, Role, testkit};
use chausar_providers::testkit::Scripted;
use common::{Desk, id, text};
use serde_json::{Value, json};

const HISTORY: &str = "agents.instruction_history";
const RESTORE: &str = "agents.restore_instructions";

async fn history(d: &Desk, agent: &str) -> Value {
    d.ok(HISTORY, json!({"id":agent})).await
}

async fn edit(d: &Desk, agent: &str, instructions: &str) {
    d.ok("agents.update", json!({"id":agent,"instructions":instructions})).await;
}

fn restore(agent: &str, seen: &Value, index: usize) -> Value {
    json!({"id":agent,"version_id":seen["versions"][index]["id"],"revision":seen["revision"]})
}

fn stored(d: &Desk, agent: &str) -> i64 {
    d.k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM agent_instruction_versions WHERE agent_id=?",
                [agent],
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_saves_the_replaced_text_and_only_changes_instructions() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Editor").await;
    assert_eq!(history(&d, &a).await["versions"], json!([]));
    edit(&d, &a, "  पहला निर्देश  ").await;
    edit(&d, &a, "पहला निर्देश").await;
    edit(&d, &a, "Second draft").await;
    let before = history(&d, &a).await;
    assert_eq!(before["current"], "Second draft");
    let prior = &before["versions"];
    assert_eq!(prior.as_array().unwrap().len(), 2);
    assert_eq!(prior[0]["instructions"], "पहला निर्देश");
    assert_eq!(prior[0]["restored"], false);
    assert!(prior[0]["created_at"].is_i64());
    assert_eq!(prior[1]["instructions"], "");

    let d = d.restart().await;
    d.ok(
        "agents.update",
        json!({"id":a,"name":"New editor","role":"Proofreader","tools":["fixture.note"],"pinned":true}),
    )
    .await;
    assert_eq!(history(&d, &a).await, before);
    let request = restore(&a, &before, 0);
    let updated = d.ok(RESTORE, request.clone()).await;
    assert_eq!(updated["instructions"], "पहला निर्देश");
    assert_eq!(updated["name"], "New editor");
    assert_eq!(updated["role"], "Proofreader");
    assert_eq!(updated["tools"], json!(["fixture.note"]));
    assert_eq!(updated["pinned"], true);
    let after = history(&d, &a).await;
    assert_ne!(before["revision"], after["revision"]);
    assert_eq!(after["versions"][0]["restored"], true);
    assert_eq!(after["versions"][0]["instructions"], "Second draft");
    assert_eq!(after["versions"][1], prior[0]);
    assert_eq!(d.call(RESTORE, request.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.call(RESTORE, restore(&a, &after, 1)).await.unwrap_err().code, Code::Conflict);
    assert_eq!(history(&d, &a).await, after);

    // Even a return to identical text on a frozen clock invalidates the old review.
    d.ok(RESTORE, restore(&a, &after, 0)).await;
    assert_eq!(d.call(RESTORE, request).await.unwrap_err().code, Code::Conflict);
    let latest = history(&d, &a).await;
    assert_eq!(latest["current"], before["current"]);
    assert_eq!(d.ok(RESTORE, restore(&a, &latest, 3)).await["instructions"], "");
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_review_is_bound_to_one_workspace_and_agent_and_never_exported() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Private notes").await;
    let private = "Use the private orchard map.";
    edit(&d, &a, private).await;
    edit(&d, &a, "Use the public route.").await;
    let seen = history(&d, &a).await;
    let read = json!({"id":a});
    let save = restore(&a, &seen, 0);
    let other = id(&d.ok("workspaces.create", json!({"name":"Other shop","kind":"business"})).await);
    let foreign = d.k.ctx(Actor::Owner, Some(&other));
    for (op, input) in [(HISTORY, read.clone()), (RESTORE, save.clone())] {
        assert_eq!(foreign.call(op, input.clone()).await.unwrap_err().code, Code::NotFound);
        let remote = d.owner().with_remote_origin(true);
        assert_eq!(remote.call(op, input.clone()).await.unwrap_err().code, Code::Denied);
        for actor in [
            Actor::Person { device_id: "viewer".into(), role: Role::Viewer },
            Actor::Person { device_id: "member".into(), role: Role::Member },
            Actor::Workflow { workflow_id: "wf".into(), run_id: "run".into(), step: None, reach: None },
            Actor::System { name: "fixture".into() },
        ] {
            assert!(d.owner().with_actor(actor).call(op, input.clone()).await.is_err());
        }
    }
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":a,"autonomy":level})).await;
        let agent = testkit::agent(&d.k, &a);
        for (op, input) in [(HISTORY, read.clone()), (RESTORE, save.clone())] {
            assert_eq!(agent.call(op, input).await.unwrap_err().code, Code::Denied, "{level}");
        }
    }
    let copy = id(&d.ok("agents.duplicate", read.clone()).await);
    let empty = history(&d, &copy).await;
    assert_eq!(empty["versions"], json!([]));
    let forged = json!({"id":copy,"version_id":save["version_id"],"revision":empty["revision"]});
    assert_eq!(d.call(RESTORE, forged).await.unwrap_err().code, Code::Conflict);
    for (op, input) in [
        ("agents.get", read.clone()),
        ("agents.list", json!({})),
        ("agents.export", json!({"ids":[a]})),
        ("agents.remove_preview", read.clone()),
    ] {
        assert!(!d.ok(op, input).await.to_string().contains(private), "{op}");
    }
    let leaked: bool = d
        .k
        .db()
        .read(|db| {
            Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE instr(data,?)>0)", [private], |r| {
                r.get(0)
            })?)
        })
        .unwrap();
    assert!(!leaked);
    assert_eq!(history(&d, &a).await, seen);
    d.ok("agents.archive", read.clone()).await;
    assert_eq!(d.call(HISTORY, read.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(d.call(RESTORE, save).await.unwrap_err().code, Code::NotAllowedNow);
    d.ok("agents.restore", read.clone()).await;
    assert_eq!(history(&d, &a).await, seen);
    d.ok("agents.remove", read).await;
    assert_eq!(stored(&d, &a), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn limits_apply_to_storage_and_erasure_invalidates_an_open_review() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Archivist").await;
    edit(&d, &a, "old").await;
    let mut expired = restore(&a, &history(&d, &a).await, 0);
    for n in 1..=23 {
        edit(&d, &a, &format!("Edition {n}")).await;
    }
    let seen = history(&d, &a).await;
    assert_eq!(stored(&d, &a), 20);
    assert_eq!(seen["versions"].as_array().unwrap().len(), 20);
    assert_eq!(seen["versions"][0]["instructions"], "Edition 22");
    assert_eq!(seen["versions"][19]["instructions"], "Edition 3");
    expired["revision"] = seen["revision"].clone();
    assert_eq!(d.call(RESTORE, expired).await.unwrap_err().code, Code::Conflict);
    let change = json!({"id":a,"instructions":"Changed","expected_instructions":"Edition 22"});
    assert_eq!(d.call("agents.update", change).await.unwrap_err().code, Code::Conflict);
    assert_eq!(history(&d, &a).await, seen);

    edit(&d, &a, "Ask nila@example.test about the route.").await;
    edit(&d, &a, "Read the map.").await;
    let before = history(&d, &a).await;
    let request = restore(&a, &before, 0);
    let profile = d.ok("agents.get", json!({"id":a})).await;
    d.k.forget(
        "owner",
        &Forget {
            workspace_id: text(&profile, "workspace_id"),
            record_id: "per_fiction".into(),
            addresses: vec!["nila@example.test".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let after = history(&d, &a).await;
    assert_eq!(stored(&d, &a), 19);
    assert!(!after.to_string().contains("nila@example.test"));
    assert_eq!(after["current"], "Read the map.");
    assert_eq!(d.call(RESTORE, request).await.unwrap_err().code, Code::Conflict);
    assert_eq!(history(&d, &a).await, after);
}

#[tokio::test(flavor = "multi_thread")]
async fn restoring_replaces_the_provider_session_without_replaying_old_settings() {
    let d = Desk::new(Scripted::echo()).await;
    let a = id(&d.lead().await);
    edit(&d, &a, "Follow the blue schedule.").await;
    edit(&d, &a, "Follow the amber schedule.").await;
    let chat = d.chat().await;
    for prompt in ["When do we start?", "What follows?"] {
        d.until(&text(&d.say(&chat, prompt).await, "run_id"), "done").await;
    }
    let previous = d.brain.last().unwrap();
    assert!(previous.session.is_some());
    assert!(previous.system.contains("Follow the amber schedule."));
    let seen = history(&d, &a).await;
    d.ok(RESTORE, restore(&a, &seen, 0)).await;
    let d = d.restart().await;
    d.until(&text(&d.say(&chat, "Check the schedule again.").await, "run_id"), "done").await;
    let next = d.brain.last().unwrap();
    assert!(next.session.is_none());
    assert!(next.system.contains("Follow the blue schedule."));
    assert!(!next.system.contains("Follow the amber schedule."));
}

#[tokio::test(flavor = "multi_thread")]
async fn unsafe_or_oversized_legacy_text_is_replaceable_but_never_copied_into_history() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Reader").await;
    for legacy in ["Hidden\u{202e}direction".to_owned(), "x".repeat(65537)] {
        edit(&d, &a, &legacy).await;
        assert_eq!(d.call(HISTORY, json!({"id":a})).await.unwrap_err().code, Code::InvalidInput);
        let count = stored(&d, &a);
        edit(&d, &a, "Read the agenda.").await;
        assert_eq!(stored(&d, &a), count);
    }
    let seen = history(&d, &a).await;
    assert_eq!(seen["versions"].as_array().unwrap().len(), 2);
    assert_eq!(seen["versions"][0]["instructions"], "Read the agenda.");
    assert_eq!(seen["versions"][1]["instructions"], "");
}
