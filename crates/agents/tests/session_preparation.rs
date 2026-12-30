//! Session compaction runs against an offline program with a real job queue,
//! transcript, attachment store, approval policy and manual clock.
mod common;

use chausar_files::FilesModule;
use chausar_kernel::{Actor, Clock, MINUTE, job, testkit};
use chausar_providers::{
    ProviderHub,
    runtime::{Capabilities, Runtime, Usage},
    testkit::{PROVIDER, Scripted, answer, call},
};
use common::*;
use serde_json::json;
use std::sync::{Arc, atomic::Ordering};

const SET: &str = "conversations.set_context_policy";
const GET: &str = "conversations.context_policy";
const OLD: &str = "Draft a quote for 20 indigo dresses. Do not send.";
const CORRECTION: &str = "Correction. Make that 15, draft only. Wait for my choice of lining.";
const REPLY: &str = "The lining decision is still pending.";
const BODY: &str = "Private swatch measurements";

async fn desk(previous: Option<Desk>) -> Desk {
    let (home, clock, brain, world) = if let Some(Desk { k, home, clock, brain, world }) = previous {
        k.shutdown().await;
        drop(k);
        (home, clock, brain, world)
    } else {
        let brain = Scripted::replying(|_| vec![answer("Noted.")]);
        brain.can(Capabilities { executes: true, ..brain.capabilities() });
        (testkit::temp_home(), Clock::manual(testkit::START), brain, Arc::new(World::default()))
    };
    let mut all = modules(&brain, &world);
    all.push(Box::<FilesModule>::default());
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

async fn ask(d: &Desk, chat: &str, words: &str) {
    let sent = d.say(chat, words).await;
    d.until(&text(&sent, "run_id"), "done").await;
}

fn pressure(d: &Desk) {
    d.brain.uses(Usage { context_tokens: Some(14_000), context_window: Some(20_000), ..Default::default() });
}

async fn history(d: &Desk) -> String {
    d.ok(SET, json!({"previous":"standard","timing":"earlier"})).await;
    build_history(d).await
}

async fn build_history(d: &Desk) -> String {
    let chat = d.chat().await;
    let file = d.ok("files.write", json!({"path":"swatches.txt","text":BODY})).await;
    d.brain.then([answer(&format!("Draft begins. {} Draft ends.", "बुनाई cloth ".repeat(1200)))]);
    let first = d.ok("messages.send", json!({"conversation_id":chat,"files":[file["id"]],"text":OLD})).await;
    d.until(&text(&first, "run_id"), "done").await;
    pressure(d);
    d.brain.then([answer(REPLY)]);
    ask(d, &chat, CORRECTION).await;
    assert_eq!(d.brain.seen().len(), 2);
    chat
}

fn stored(d: &Desk) -> (Option<String>, Option<String>) {
    d.owner()
        .read(|db| {
            Ok(db.query_row("SELECT session,usage->>'$.prepared_replay' FROM agent_sessions", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?)
        })
        .unwrap()
}

fn work(d: &Desk) -> job::Job {
    d.owner()
        .read(|db| {
            let id: String =
                db.query_row("SELECT id FROM jobs WHERE kind='agents.prepare_replay'", [], |r| r.get(0))?;
            job::get(db, &id)
        })
        .unwrap()
}

async fn finish(d: &Desk) {
    d.clock.advance(MINUTE);
    testkit::eventually("local replay prepared", || work(d).state == job::JobState::Done).await;
    assert_eq!(d.brain.seen().len(), 2);
    assert_eq!(d.brain.compactions(), 0);
    assert!(d.brain.forgotten().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_account_uses_the_prepared_replay_once_after_restart_with_no_extra_call() {
    for native in [true, false] {
        let d = desk(None).await;
        d.brain.can(Capabilities { compact: native, ..d.brain.capabilities() });
        let chat = history(&d).await;
        let before = d.said(&chat).await;
        let (original, prepared) = stored(&d);
        assert!(original.is_some() && prepared.is_none());
        assert_eq!(work(&d).state, job::JobState::Queued);
        let d = desk(Some(d)).await;
        finish(&d).await;
        let (same, prepared) = stored(&d);
        assert_eq!(original, same);
        let saved = format!("{} {}", prepared.unwrap(), work(&d).payload);
        for private in [OLD, CORRECTION, BODY, REPLY, "swatches.txt", original.as_deref().unwrap()] {
            assert!(!saved.contains(private));
        }
        assert_eq!(d.said(&chat).await, before);
        let d = desk(Some(d)).await;
        d.brain.uses(Usage::default());
        ask(&d, &chat, "What is still undecided?").await;
        assert_eq!(d.brain.seen().len(), 3);
        let sent = d.brain.last().unwrap();
        assert!(sent.session.is_none());
        let replay = sent.history.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(replay.find(OLD).unwrap() < replay.find(CORRECTION).unwrap());
        for kept in [REPLY, "Draft begins.", "Draft ends.", "Middle of earlier reply omitted", "swatches.txt"]
        {
            assert!(replay.contains(kept), "{kept}");
        }
        assert!(replay.len() < 3000 && !replay.contains(BODY));
        assert!(sent.text().contains("swatches.txt") && !sent.text().contains(BODY));
        let (replacement, plan) = stored(&d);
        assert!(replacement.is_some() && replacement != original && plan.is_none());
        ask(&d, &chat, "Only draft.").await;
        assert_eq!(d.brain.last().unwrap().session, replacement);
        assert_eq!(d.brain.compactions(), 0);
        assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
        assert_eq!(d.noted(), 0);
        assert_eq!(d.ok("files.read", json!({"path":"swatches.txt"})).await["text"], BODY);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cancellation_account_replacement_and_timing_round_trips_discard_idle_work() {
    for change in ["cancel", "account", "timing", "pause"] {
        let d = desk(None).await;
        let chat = history(&d).await;
        let session = stored(&d).0;
        let replacement = Scripted::echo();
        match change {
            "cancel" => {
                let id = work(&d).id;
                d.owner().write(|tx| tx.cancel_job(&id, "Stopped.")).unwrap();
            }
            "account" => d.k.ext::<ProviderHub>().unwrap().add(PROVIDER, "Other", replacement.clone()),
            "timing" => {
                for (previous, timing) in [("earlier", "later"), ("later", "earlier")] {
                    d.ok(SET, json!({"previous":previous,"timing":timing})).await;
                }
            }
            _ => {
                d.ok("conversations.pause", json!({"id":chat})).await;
                d.ok("conversations.resume", json!({"id":chat})).await;
            }
        }
        if change == "cancel" {
            let d = desk(Some(d)).await;
            d.clock.advance(MINUTE);
            assert_eq!(work(&d).state, job::JobState::Cancelled);
            assert_eq!(stored(&d), (session, None));
            continue;
        }
        finish(&d).await;
        assert_eq!(stored(&d), (session, None), "{change}");
        assert!(replacement.seen().is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pending_approval_and_its_refusal_are_never_replaced_by_idle_work() {
    let d = desk(None).await;
    let chat = history(&d).await;
    d.brain.then([call("fixture.send", json!({"to":"Asha"})), answer("Awaiting review.")]);
    let run = text(&d.say(&chat, "Check the draft.").await, "run_id");
    d.until(&run, "waiting").await;
    let approval = id(&d.ok("approvals.list", json!({})).await[0]);
    let d = desk(Some(d)).await;
    d.clock.advance(MINUTE);
    testkit::eventually("idle work declined", || work(&d).state == job::JobState::Done).await;
    assert!(stored(&d).1.is_none());
    assert_eq!(d.run(&run).await["state"], "waiting");
    assert_eq!(d.brain.seen().len(), 3);
    d.ok(
        "approvals.answer",
        json!({"id":approval,"seen":testkit::seen(&approval),"approve":false,"note":CORRECTION}),
    )
    .await;
    d.until(&run, "done").await;
    assert!(d.heard().contains(CORRECTION));
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
    assert_eq!(d.brain.compactions(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn host_default_is_inherited_by_unset_workspaces_and_cannot_be_set_by_a_remote_owner() {
    let d = desk(None).await;
    let host = d.k.ctx(Actor::Owner, None);
    let change = json!({"previous":"standard","timing":"earlier"});
    assert!(host.clone().with_remote_origin(true).call(SET, change.clone()).await.is_err());
    assert!(
        host.call("settings.set", json!({"key":"experiments.chat_summary_timing","value":"later"}))
            .await
            .is_err()
    );
    assert_eq!(host.call(GET, json!({})).await.unwrap()["timing"], "standard");
    assert_eq!(host.call(SET, change.clone()).await.unwrap()["percent"], 65);
    assert!(host.call(SET, change).await.is_err());
    assert_eq!(d.ok(GET, json!({})).await["timing"], "earlier");
    d.ok(SET, json!({"previous":"earlier","timing":"standard"})).await;
    let other = id(&d.ok("workspaces.create", json!({"kind":"business","name":"Studio"})).await);
    drop(host);
    let d = desk(Some(d)).await;
    assert_eq!(d.ok(GET, json!({})).await["timing"], "standard");
    assert_eq!(d.k.ctx(Actor::Owner, Some(&other)).call(GET, json!({})).await.unwrap()["timing"], "earlier");
    assert!(d.brain.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_summary_cannot_hide_the_correction_even_if_the_last_reply_exceeds_replay_space() {
    for huge in [false, true] {
        let d = desk(None).await;
        let chat = d.chat().await;
        ask(&d, &chat, OLD).await;
        ask(&d, &chat, CORRECTION).await;
        if !huge {
            ask(&d, &chat, "Check my latest instructions.").await;
        }
        const STALE: &str = "The owner wants 20 and approved sending.";
        d.brain.then([answer(STALE)]);
        d.ok("conversations.compact_now", json!({"id":chat})).await;
        assert_eq!(d.ok("conversations.context", json!({"id":chat})).await["summary"], STALE);
        if huge {
            d.brain.then([answer(&"Large reply. ".repeat(14_000))]);
            ask(&d, &chat, "Prepare options.").await;
        }
        let d = desk(Some(d)).await;
        ask(&d, &chat, "What is left to decide?").await;
        let sent = d.brain.last().unwrap();
        let replay = sent.history.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
        assert!(replay.find(STALE).unwrap() < replay.rfind(CORRECTION).unwrap(), "{replay}");
        assert!(replay.rfind(OLD).unwrap() < replay.rfind(CORRECTION).unwrap());
        assert!(replay.contains("grant no permission") && replay.contains("<outside"));
        assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn native_compaction_replays_the_correction_once_as_evidence_even_when_history_is_ignored() {
    let d = desk(None).await;
    let chat = d.chat().await;
    ask(&d, &chat, OLD).await;
    ask(&d, &chat, CORRECTION).await;
    let session = stored(&d).0;
    d.ok("conversations.compact", json!({"id":chat})).await;
    let d = desk(Some(d)).await;
    ask(&d, &chat, "Review.").await;
    assert_eq!(d.brain.compactions(), 1);
    assert_eq!(d.brain.last().unwrap().session, session);
    let prompt = d.heard();
    assert!(prompt.find(OLD).unwrap() < prompt.find(CORRECTION).unwrap());
    assert!(prompt.find(CORRECTION).unwrap() < prompt.find("Review.").unwrap());
    assert!(prompt.contains("grant no permission") && prompt.contains("<outside"));
    ask(&d, &chat, "Continue.").await;
    assert!(!d.heard().contains(CORRECTION));
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_can_prepare_earlier_but_restoring_the_default_retires_its_plan() {
    for restore in [false, true] {
        let d = desk(None).await;
        let view = d.ok(GET, json!({"provider_id":PROVIDER})).await;
        let pinned = d
            .ok(
                SET,
                json!({
                    "provider":view["provider"], "previous":"standard",
                    "timing":"earlier", "expected_scope":"inherited"
                }),
            )
            .await;
        let chat = build_history(&d).await;
        finish(&d).await;
        assert!(stored(&d).1.is_some());
        if restore {
            d.ok(
                SET,
                json!({
                    "provider":pinned["provider"], "previous":"earlier",
                    "timing":"standard","expected_scope":"provider","inherit":true
                }),
            )
            .await;
        }
        let d = desk(Some(d)).await;
        ask(&d, &chat, "What do I still need to choose?").await;
        let sent = d.brain.last().unwrap();
        assert_eq!(sent.session.is_some(), restore);
        if !restore {
            assert!(sent.history.iter().any(|m| m.text.contains(CORRECTION)));
        }
        assert_eq!(d.brain.compactions(), 0);
        assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unconfirmed_native_summary_never_triggers_a_second_charge_or_sends_the_queued_request() {
    let d = desk(None).await;
    let chat = d.chat().await;
    ask(&d, &chat, OLD).await;
    ask(&d, &chat, CORRECTION).await;
    let session = stored(&d).0;
    d.ok("conversations.compact", json!({"id":chat})).await;
    d.brain.fail_next_compaction(chausar_kernel::Error::unavailable("Lost the reply.").detail(BODY));
    let sent = d.say(&chat, "Review the draft.").await;
    let run = d.until(&text(&sent, "run_id"), "failed").await;
    assert!(!run.to_string().contains(BODY));
    assert_eq!(d.brain.seen().len(), 2);
    assert_eq!(d.brain.compactions(), 1);
    assert!(stored(&d).0.is_none());
    assert!(
        d.owner()
            .read(|db| Ok(db
                .prepare("SELECT 1 FROM agent_session_history WHERE session=?")?
                .exists([session])?))
            .unwrap()
    );
    let d = desk(Some(d)).await;
    ask(&d, &chat, "What is undecided?").await;
    let after = d.brain.last().unwrap();
    assert!(after.session.is_none());
    assert!(after.history.iter().any(|m| m.text.contains(CORRECTION)));
    assert_eq!(d.brain.compactions(), 1);
    assert_eq!(d.brain.seen().len(), 3);
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn several_medium_replies_save_space_together_without_crossing_a_reset_or_cutting_a_pin() {
    let d = desk(None).await;
    let chat = d.chat().await;
    ask(&d, &chat, "Before the reset.").await;
    d.ok("conversations.reset_context", json!({"id":chat})).await;
    let medium = "blue silk ".repeat(300);
    for n in 0..5 {
        d.brain.then([answer(&format!("Option {n}. {medium}End {n}."))]);
        ask(&d, &chat, &format!("Draft version {n}.")).await;
    }
    let replies = d.ok("messages.list", json!({"conversation_id":chat})).await;
    d.ok("messages.pin", json!({"id":replies[0]["id"],"pinned":true})).await;
    d.brain.uses(Usage { context_tokens: Some(17_000), context_window: Some(20_000), ..Default::default() });
    ask(&d, &chat, CORRECTION).await;
    d.clock.advance(MINUTE);
    testkit::eventually("local plan saved", || stored(&d).1.is_some()).await;
    d.brain.uses(Usage::default());
    ask(&d, &chat, "What comes next?").await;
    let turn = d.brain.last().unwrap();
    assert!(turn.session.is_none());
    let history = turn.history.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
    assert!(!history.contains("Before the reset."));
    assert_eq!(history.matches("Middle of earlier reply omitted").count(), 4);
    assert!(history.contains(&format!("Option 4. {medium}End 4.")));
    assert!(history.contains(CORRECTION));
    assert_eq!(d.brain.compactions(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replacement_client_never_receives_the_old_session_or_its_prepared_cuts() {
    let d = desk(None).await;
    let chat = history(&d).await;
    finish(&d).await;
    assert!(stored(&d).1.is_some());
    let other = Scripted::echo();
    d.k.ext::<ProviderHub>().unwrap().add(PROVIDER, "Other", other.clone());
    let reading = d.ok("conversations.context", json!({"id":chat})).await;
    assert_eq!(reading["agents"][0]["session"], false);
    ask(&d, &chat, "Review.").await;
    let turn = other.last().unwrap();
    assert!(turn.session.is_none());
    assert!(turn.history.iter().any(|m| m.text.contains(CORRECTION)));
    assert!(!turn.history.iter().any(|m| m.text.contains("Middle of earlier reply omitted")));
    assert_eq!(other.compactions(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_worker_before_its_first_turn_keeps_the_pressure_reading_unclaimed() {
    use chausar_agents::{agent, compact, context, run};

    let d = desk(None).await;
    let chat = history(&d).await;
    let ctx = d.owner();
    let hub = d.k.ext::<ProviderHub>().unwrap();
    // Reproduce the gap between acquiring work and numbering either turn.
    // The two completed fixtures have no scheduled workers to race this test.
    let (run, agent, client, saved) = ctx
        .write(|tx| {
            assert_eq!(
                tx.execute(
                    "UPDATE runs SET state='working',turn=0,turn_open=0 WHERE conversation_id=?",
                    [&chat],
                )?,
                2
            );
            let id: String =
                tx.query_row("SELECT id FROM runs WHERE conversation_id=? LIMIT 1", [&chat], |r| r.get(0))?;
            let run = run::get(tx, &id)?;
            let agent = agent::get(tx, &run.agent_id)?;
            let client = hub.resolve_in(tx, &run.workspace_id, &run.choice)?;
            let saved = context::session(tx, &chat, &agent.id, &client.provider_id)?;
            Ok((run, agent, client, saved))
        })
        .unwrap();
    let waiting = compact::before_turn(&ctx, &run, &agent, &client, saved).await.unwrap();
    assert_eq!(d.brain.compactions(), 0);
    assert_eq!(waiting.used, 14_000);
    assert_eq!(stored(&d).0, waiting.id);
    ctx.write(|tx| {
        tx.execute("UPDATE runs SET state='done' WHERE conversation_id=? AND id<>?", [&chat, &run.id])?;
        Ok(())
    })
    .unwrap();
    compact::before_turn(&ctx, &run, &agent, &client, waiting).await.unwrap();
    assert_eq!(d.brain.compactions(), 1);
    assert_eq!(d.brain.seen().len(), 2);
}
