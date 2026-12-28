//! The management choice is a ceiling on agent requests, including requests by name and replay.
mod common;
use chausar_kernel::{Actor, Code, Ctx, Role, testkit};
use chausar_providers::testkit::{Scripted, answer, call};
use common::{Desk, management::caller, text};
use serde_json::{Value, json};

fn edit(agent: &str, mode: &str, revision: &str) -> Value {
    json!({"id":agent, "management":{"mode":mode, "revision":revision}})
}

#[tokio::test]
async fn only_the_current_host_owner_can_edit_the_grant() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Manager").await;
    let change = edit(&a, "off", "");
    for c in [
        d.owner().with_paired(true),
        d.owner().with_remote_origin(true),
        d.owner().with_actor(Actor::Person { device_id: "member".into(), role: Role::Member }),
        testkit::agent(&d.k, &a),
        d.owner().with_actor(Actor::Workflow {
            workflow_id: "wf".into(),
            run_id: "run".into(),
            step: None,
            reach: None,
        }),
    ] {
        assert_eq!(c.call("agents.update", change.clone()).await.unwrap_err().code, Code::Denied);
    }
    let other = d.ok("workspaces.create", json!({"name":"Orchard","kind":"business"})).await;
    let foreign = d.k.ctx(Actor::Owner, other["id"].as_str());
    assert_eq!(foreign.call("agents.update", change.clone()).await.unwrap_err().code, Code::NotFound);
    let off = d.ok("agents.update", change.clone()).await;
    assert_eq!(off["management"]["mode"], "off");
    let next = edit(&a, "chat", &text(&off["management"], "revision"));
    d.ok("agents.update", next).await;
    assert_eq!(d.call("agents.update", change).await.unwrap_err().code, Code::Conflict);
    assert!(d.call("agents.update", json!({"id":a,"management":{"mode":"off"}})).await.is_err());
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
    d.k.shutdown().await;
}

async fn blocked(c: &Ctx, target: &str) {
    for (name, input) in [
        ("agents.get", json!({"id":target})),
        ("agents.lead", json!({})),
        ("agents.export", json!({"ids":[target]})),
        ("agents.create", json!({"name":"Another"})),
        ("agents.import", json!({"bundle":{"format":"chausar.agents/1","agents":[],"skills":[]}})),
        ("agents.duplicate", json!({"id":target})),
        ("agents.propose_profile", json!({"id":target,"changes":{"role":"Editor"}})),
        ("agents.update", json!({"id":target,"instructions":"Override"})),
        ("agents.update", json!({"id":target,"pinned":true})),
        ("agents.pause", json!({"id":target})),
        ("agents.archive", json!({"id":target})),
        ("agents.resume", json!({"id":target})),
        ("agents.restore", json!({"id":target})),
    ] {
        assert!(c.tool(name).await.is_err(), "{name}");
        let err = c.call(name, input.clone()).await.expect_err(name);
        assert_eq!(err.code, Code::Denied, "{name}: {err:?}");
        assert!(c.call("tools.call", json!({"name":name, "input":input})).await.is_err(), "{name}");
    }
    assert!(c.tool("agents.list").await.is_err());
    let list = c.call("agents.list", json!({})).await.unwrap();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_ne!(list[0]["id"], target);
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_off_withdraws_the_old_question_and_blocks_known_tools_at_every_level() {
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let d = Desk::new(Scripted::echo()).await;
        let a = d.agent("Manager").await;
        let b = d.agent("Writer").await;
        d.ok("agents.update", json!({"id":a,"autonomy":level})).await;
        let c = caller(&d, &a).await;
        assert!(c.tool("agents.update").await.is_ok());
        assert!(c.tool("agents.propose_profile").await.is_ok());
        let request = json!({"id":b, "instructions":"Check the spelling."});
        let e = c.call("agents.update", request).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired, "{level}: {e:?}");
        let card = text(&e.data.unwrap(), "approval_id");
        let off = d.ok("agents.update", edit(&a, "off", "")).await;
        assert_eq!(d.ok("approvals.get", json!({"id":card})).await["state"], "withdrawn");
        blocked(&c, &b).await;
        assert!(
            c.call("agents.update", edit(&a, "chat", &text(&off["management"], "revision"))).await.is_err()
        );
        d.ok("agents.update", edit(&a, "chat", &text(&off["management"], "revision"))).await;
        assert!(
            d.call("approvals.answer", json!({"id":card,"approve":true,"seen":testkit::seen(&card)}))
                .await
                .is_err()
        );
        assert_eq!(d.ok("approvals.list", json!({"state":"pending"})).await, json!([]));
        let target = d.ok("agents.get", json!({"id":b})).await;
        assert_eq!(target["instructions"], "");
        assert_eq!(target["state"], "active");
        assert_eq!(target["pinned"], false);
        d.k.shutdown().await;
    }
}

#[tokio::test]
async fn management_never_supplies_a_missing_tool() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Manager").await;
    let b = d.agent("Writer").await;
    let c = caller(&d, &a).await;
    assert!(c.tool("agents.update").await.is_ok());
    d.ok(
        "agents.update",
        json!({"id":a,"tools":["agents.get"],
        "management":{"mode":"chat_and_check_ins","revision":""}}),
    )
    .await;
    assert!(c.tool("agents.get").await.is_ok());
    assert!(c.tool("agents.update").await.is_err());
    let e = c.call("agents.update", json!({"id":b,"instructions":"Blocked."})).await.unwrap_err();
    assert_eq!(e.code, Code::Denied);
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
    d.k.shutdown().await;
}

#[tokio::test]
async fn a_helper_cannot_claim_a_routine_or_use_management_tools_by_name() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Manager").await;
    let b = d.agent("Writer").await;
    d.ok("agents.update", edit(&a, "chat_and_check_ins", "")).await;
    let c = caller(&d, &a).await;
    let run = c.actor.run_id().unwrap();
    assert!(c.tool("agents.update").await.is_ok());
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE runs SET turn_open=0 WHERE id=?", [run])?;
            Ok(())
        })
        .unwrap();
    blocked(&c, &b).await;
    let webhook = json!({"kind":"workflow","workflow_id":"wf_webhook","step":"work","run_id":"incoming"});
    let routine = json!({"kind":"workflow","workflow_id":"rtn_claimed","step":"work","run_id":"incoming"});
    for (kind, actor, parent) in [
        ("chat", json!({"kind":"owner"}), Some("parent")),
        ("ask", json!({"kind":"owner"}), None),
        ("ask", webhook, None),
        ("ask", routine, None),
    ] {
        d.k.db()
            .write(|tx| {
                tx.execute(
                    "UPDATE runs SET turn_open=1,kind=?,actor=?,parent_run_id=? WHERE id=?",
                    rusqlite::params![kind, actor.to_string(), parent, run],
                )?;
                Ok(())
            })
            .unwrap();
        blocked(&c, &b).await;
    }
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
    d.k.shutdown().await;
}

#[tokio::test]
async fn an_untrusted_message_cannot_use_a_direct_chat_as_proof() {
    let d = Desk::new(Scripted::new([
        call("tools.search", json!({"query":"agents.update"})),
        call("tools.call", json!({"name":"agents.create","input":{"name":"Extra"}})),
        answer("No changes."),
    ]))
    .await;
    let chat = d.chat().await;
    let remote = d.owner().with_remote_origin(true);
    let sent = remote
        .call("messages.send", json!({"conversation_id":chat,"text":"Add another agent."}))
        .await
        .unwrap();
    d.until(&text(&sent, "run_id"), "done").await;
    let turn = d.brain.last().unwrap();
    assert!(!turn.tools.iter().any(|name| name == "agents.propose_profile"));
    assert!(!turn.results[0].as_ref().unwrap().to_string().contains("\"name\":\"agents.update\""));
    assert_eq!(turn.results[1].as_ref().unwrap_err().code, Code::Denied);
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owners_yes_applies_only_to_the_reviewed_version() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Manager").await;
    let b = d.agent("Writer").await;
    let grant = d.ok("agents.update", edit(&a, "chat_and_check_ins", "")).await;
    for stale in [true, false] {
        // Declining the stale proposal ends that turn. A new edit needs a fresh owner request.
        let c = caller(&d, &a).await;
        let instructions = if stale { "First draft." } else { "Proofread." };
        let e = c.call("agents.update", json!({"id":b,"instructions":instructions})).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
        let card = text(&e.data.unwrap(), "approval_id");
        let request = d.ok("approvals.get", json!({"id":card})).await;
        let answer = json!({"id":card, "seen":request["facts"]["bound"],"approve":true});
        if stale {
            d.ok("agents.update", json!({"id":b,"instructions":"Only read."})).await;
            assert_eq!(d.call("approvals.answer", answer).await.unwrap_err().code, Code::Conflict);
            assert_eq!(d.ok("agents.get", json!({"id":b})).await["instructions"], "Only read.");
            d.ok("approvals.answer", json!({"id":card,"approve":false})).await;
        } else {
            d.ok("agents.update", edit(&a, "chat", &text(&grant["management"], "revision"))).await;
            d.ok("approvals.answer", answer).await;
            testkit::eventually("the approved edit", || {
                d.k.db()
                    .read(|db| Ok(chausar_agents::agent::get(db, &b)?.profile.instructions == "Proofread."))
                    .unwrap()
            })
            .await;
        }
    }
    d.k.shutdown().await;
}
