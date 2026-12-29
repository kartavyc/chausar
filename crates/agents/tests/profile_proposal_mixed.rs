//! A single chat review, local accounts and an owner-only portrait decision.
mod common;

use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::{Code, testkit};
use chausar_providers::ProviderHub;
use chausar_providers::testkit::{PROVIDER, Scripted, answer, call};
use common::{Desk, id, management::caller, text};
use serde_json::{Value, json};

const PROPOSE: &str = "agents.propose_profile";

async fn studio() -> (Desk, String, String) {
    let brain = Scripted::echo();
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Bindery", brain.clone());
    for (account, name) in [("studio", "Studio desk"), ("east", "East desk"), ("west", "West desk")] {
        hub.add(account, name, Scripted::echo());
    }
    let d = Desk::on(hub, brain).await;
    let manager = id(&d.ok("agents.create", json!({"name":"Mira","provider_id":PROVIDER})).await);
    let worker = id(&d
        .ok(
            "agents.create",
            json!({
                "name":"Leena", "role":"Intake", "instructions":"Record requests.",
                "provider_id":PROVIDER, "wait_for_ai":true, "network":true,
                "fallbacks":[{"provider_id":"west"},{"provider_id":"east"}]
            }),
        )
        .await);
    (d, manager, worker)
}

fn mixed(worker: &str) -> Value {
    json!({
        "id":worker,
        "changes":{
            "name":"Lina", "role":"Dispatch coordinator", "instructions":"Check stock before packing.",
            "ai":{"provider_id":"studio","model":"studio-pro","effort":"high"},
            "fallbacks":[{"provider_id":"east","model":"east-fast","effort":"low"},{"provider_id":"west"}],
            "wait_for_ai":false, "network":false, "autonomy":"suggest", "tools":["fixture.find"], "notify":"nothing"
        },
        "deferred":["portrait","further_access","personal_notifications"]
    })
}

fn card(d: &Desk, id: &str) -> Approval {
    d.k.db().read(|db| approval::get(db, id)).unwrap()
}

async fn ask(d: &Desk, manager: &str, worker: &str) -> String {
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[manager]})).await);
    d.brain.then([call(PROPOSE, mixed(worker)), answer("Please review the profile changes.")]);
    let message = d
        .say(
            &chat,
            "Rename Leena to Lina, our dispatch coordinator. Have her check stock before packing. \
         Use Studio desk with studio-pro and high reasoning. Try East desk with east-fast and low reasoning, \
         then West desk automatically. Suggestions only, no internet, just the record finder. \
         Mute her by default. I also want a fern picture, a new folder and my own alerts.",
        )
        .await;
    let run = text(&message, "run_id");
    d.until(&run, "waiting").await;
    let calls = d.ok("runs.calls", json!({"id":run})).await;
    text(&calls[0], "approval_id")
}

fn yes(id: &str) -> Value {
    json!({"id":id,"seen":testkit::seen(id),"approve":true})
}

#[tokio::test(flavor = "multi_thread")]
async fn one_review_saves_the_exact_order_and_leaves_the_picture_and_grants_to_the_owner() {
    let (d, manager, worker) = studio().await;
    let read = || d.ok("agents.get", json!({"id":worker}));
    let original = read().await;
    let id = ask(&d, &manager, &worker).await;
    let pending = card(&d, &id);
    assert_eq!(pending.input, mixed(&worker));
    assert_eq!(pending.facts.object_id.as_deref(), Some(worker.as_str()));
    let shown = &pending.facts.shown;
    let row = |name: &str| shown.iter().find(|r| r.label == name).unwrap();
    assert_eq!(row("Agent").text, "Lina");
    assert_eq!(row("Role").text, "Dispatch coordinator");
    assert_eq!(row("Instructions").before.as_deref(), Some("Record requests."));
    assert_eq!(row("AI account").text, "Studio desk (studio)");
    assert_eq!(row("AI model").text, "studio-pro");
    assert_eq!(row("Reasoning effort").text, "high");
    assert_eq!(row("Automatic AI backups").before.as_deref(), Some("Off"));
    let backups = row("Backup AI accounts, models and reasoning");
    assert_eq!(backups.before.as_deref(), Some("West desk (west) /  / \nEast desk (east) /  / "));
    assert_eq!(backups.text, "East desk (east) / east-fast / low\nWest desk (west) /  / ");
    assert_eq!(row("May use").text, "fixture.find");
    assert_eq!(row("Internet for its commands").text, "No");
    assert_eq!(row("Tells you about").text, "Nothing");
    assert_eq!(shown.iter().filter(|r| r.label == "Still to do").count(), 3);
    assert_eq!(read().await, original);
    let mut edited = yes(&id);
    edited["input"] = mixed(&worker);
    edited["input"]["deferred"] = json!([]);
    assert_eq!(d.call("approvals.answer", edited).await.unwrap_err().code, Code::InvalidInput);
    d.ok("approvals.answer", yes(&id)).await;
    testkit::eventually("mixed review saved", || card(&d, &id).state == ApprovalState::Done).await;
    let saved = read().await;
    let changes = &pending.input["changes"];
    for field in ["name", "role", "instructions", "wait_for_ai", "network", "autonomy", "tools", "notify"] {
        assert_eq!(saved[field], changes[field], "{field}");
    }
    // The read model spells out optional choices omitted in the proposal.
    let mut backups = changes["fallbacks"].clone();
    backups[1]["model"] = Value::Null;
    backups[1]["effort"] = Value::Null;
    assert_eq!(saved["fallbacks"], backups);
    for field in ["provider_id", "model", "effort"] {
        assert_eq!(saved[field], changes["ai"][field], "{field}");
    }
    for field in ["portrait", "extra_dirs", "browser_profile", "management", "reader_notify"] {
        assert_eq!(saved[field], original[field], "{field}");
    }
    assert_eq!(card(&d, &id).facts.shown, *shown);
    let picture = json!({"id":worker, "previous":"", "rgba":"2c7341ff".repeat(96 * 96)});
    let revision = d.ok("agents.set_portrait", picture.clone()).await;
    assert_eq!(d.call("agents.set_portrait", picture).await.unwrap_err().code, Code::Conflict);
    assert_eq!(read().await["portrait"], revision);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_connection_picture_or_workspace_rule_invalidates_the_whole_review() {
    for edit in ["picture", "workspace rule", "connection"] {
        let (d, manager, worker) = studio().await;
        let id = ask(&d, &manager, &worker).await;
        if edit == "picture" {
            d.ok("agents.set_portrait", json!({"id":worker,"previous":"","rgba":"f0af20ff".repeat(96*96)}))
                .await;
        } else if edit == "workspace rule" {
            d.ok("agents.require_ai", json!({"choice":{"provider_id":PROVIDER,"model":"scripted-1"}})).await;
        } else {
            // Same name and ID, a different connection behind it.
            d.k.ext::<ProviderHub>().unwrap().add("west", "West desk", Scripted::echo());
        }
        let read = || d.ok("agents.get", json!({"id":worker}));
        let latest = read().await;
        assert_eq!(d.call("approvals.answer", yes(&id)).await.unwrap_err().code, Code::Conflict);
        assert_eq!(card(&d, &id).state, ApprovalState::Pending);
        d.ok("approvals.answer", json!({"id":id,"approve":false})).await;
        assert_eq!(card(&d, &id).state, ApprovalState::Declined);
        assert_eq!(read().await, latest);
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_or_missing_accounts_do_not_create_a_partial_review() {
    let (d, manager, worker) = studio().await;
    let author = caller(&d, &manager).await;
    for account in ["east", "studio", "absent"] {
        let mut input = mixed(&worker);
        input["changes"]["fallbacks"][1] = json!({"provider_id":account, "model":"other-model"});
        let error = author.call(PROPOSE, input).await.unwrap_err();
        assert!(matches!(error.code, Code::InvalidInput | Code::NotFound | Code::Missing), "{error:?}");
    }
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
    assert_eq!(d.ok("agents.get", json!({"id":worker})).await["name"], "Leena");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn losing_management_withdraws_the_entire_pending_request() {
    let (d, manager, worker) = studio().await;
    let id = ask(&d, &manager, &worker).await;
    let before = d.ok("agents.get", json!({"id":worker})).await;
    d.ok("agents.update", json!({"id":manager, "management":{"mode":"off","revision":""}})).await;
    assert_eq!(card(&d, &id).state, ApprovalState::Withdrawn);
    assert!(d.call("approvals.answer", yes(&id)).await.is_err());
    assert_eq!(d.ok("agents.get", json!({"id":worker})).await, before);
    d.k.shutdown().await;
}

const ALLOW: &str = "agents.allow_profile_access";

async fn increase(d: &Desk, manager: &str, worker: &str) -> Value {
    d.ok(
        "agents.update",
        json!({"id":worker,"autonomy":"suggest", "tools":["fixture.find"],"network":false}),
    )
    .await;
    let author = caller(d, manager).await;
    let mut input = mixed(worker);
    input["changes"]["autonomy"] = json!("autonomous");
    input["changes"]["network"] = json!(true);
    input["changes"]["tools"] = json!(["fixture.find", "fixture.note"]);
    let error = author.call(PROPOSE, input).await.unwrap_err();
    assert_eq!(error.code, Code::ApprovalRequired);
    let id = text(&error.data.unwrap(), "approval_id");
    let pending = card(d, &id);
    assert!(pending.facts.shown.iter().any(|line| line.label == "Access needs your permission"));
    let allow = json!({"id":worker, "approval_id":id, "seen":pending.facts.bound});
    assert!(d.call(ALLOW, allow.clone()).await.is_err());
    d.ok("approvals.answer", yes(&id)).await;
    testkit::eventually("profile saved without the grant", || card(d, &id).state == ApprovalState::Done)
        .await;
    let shared = d.ok("agents.get", json!({"id":worker})).await;
    assert_eq!(shared["name"], "Lina");
    assert_eq!(shared["model"], "studio-pro");
    assert_eq!(shared["notify"], "nothing");
    assert_eq!(shared["autonomy"], "suggest");
    assert_eq!(shared["network"], false);
    assert_eq!(shared["tools"], json!(["fixture.find"]));
    assert!(author.call(ALLOW, allow.clone()).await.is_err());
    allow
}

#[tokio::test(flavor = "multi_thread")]
async fn access_requires_a_separate_exact_owner_decision_and_cannot_be_replayed() {
    let (d, manager, worker) = studio().await;
    let allow = increase(&d, &manager, &worker).await;
    for key in ["id", "seen", "approval_id"] {
        let mut wrong = allow.clone();
        wrong[key] = json!(manager);
        assert!(d.call(ALLOW, wrong).await.is_err());
    }
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":manager,"autonomy":level})).await;
        assert!(testkit::agent(&d.k, &manager).call(ALLOW, allow.clone()).await.is_err());
    }
    let portrait =
        d.ok("agents.set_portrait", json!({"id":worker,"previous":"","rgba":"2299ccff".repeat(96*96)})).await;
    d.ok(ALLOW, allow.clone()).await;
    let saved = d.ok("agents.get", json!({"id":worker})).await;
    assert_eq!(saved["portrait"], portrait);
    assert_eq!(saved["autonomy"], "autonomous");
    assert_eq!(saved["tools"], json!(["fixture.find", "fixture.note"]));
    assert_eq!(saved["network"], true);
    d.ok("agents.update", json!({"id":worker,"autonomy":"suggest","tools":["fixture.find"],"network":false}))
        .await;
    assert_eq!(d.call(ALLOW, allow).await.unwrap_err().code, Code::Conflict);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_window_or_replaced_backup_invalidates_the_separate_access_choice() {
    for replacement in [false, true] {
        let (d, manager, worker) = studio().await;
        let allow = increase(&d, &manager, &worker).await;
        if replacement {
            d.k.ext::<ProviderHub>().unwrap().add("east", "East desk", Scripted::echo());
        } else {
            d.ok("agents.update", json!({"id":worker,"tools":["fixture.page"]})).await;
        }
        let before = d.ok("agents.get", json!({"id":worker})).await;
        assert_eq!(d.call(ALLOW, allow).await.unwrap_err().code, Code::Conflict);
        assert_eq!(d.ok("agents.get", json!({"id":worker})).await, before);
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_increase_does_not_release_earlier_requests_or_raise_their_run_level() {
    let (d, manager, worker) = studio().await;
    d.ok("agents.update", json!({"id":worker,"autonomy":"suggest"})).await;
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[worker]})).await);
    d.brain.then([call("fixture.send", json!({"to":"Sample desk","text":"Check sample stock."}))]);
    let run = text(&d.say(&chat, "Prepare a sample note.").await, "run_id");
    d.until(&run, "waiting").await;
    let calls = d.ok("runs.calls", json!({"id":run})).await;
    let earlier = text(&calls[0], "approval_id");
    let proposer = caller(&d, &manager).await;
    let e = proposer
        .call(PROPOSE, json!({"id":worker,"changes":{"autonomy":"autonomous","notify":"nothing"}}))
        .await
        .unwrap_err();
    let review = text(&e.data.unwrap(), "approval_id");
    d.ok("approvals.answer", yes(&review)).await;
    testkit::eventually("the owner can make a separate decision", || {
        card(&d, &review).state == ApprovalState::Done
    })
    .await;
    d.ok(ALLOW, json!({"id":worker,"approval_id":review,"seen":testkit::seen(&review)})).await;
    assert_eq!(card(&d, &earlier).state, ApprovalState::Pending);
    assert_eq!(d.run(&run).await["autonomy"], "suggest");
    assert_eq!(d.world.sent.load(std::sync::atomic::Ordering::SeqCst), 0);
    d.ok("approvals.answer", json!({"id":earlier,"approve":false})).await;
    d.k.shutdown().await;
}
