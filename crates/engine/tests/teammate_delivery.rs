//! Local workspace files and real runs. Only the model turns are scripted.
use chausar_kernel::{
    Actor, Code, Ctx, Result,
    rusqlite::params,
    testkit::{self, eventually},
};
use chausar_providers::{
    runtime::Input,
    testkit::{Scripted, Step, answer, call},
};
use serde_json::{Value, json};
use std::sync::Arc;

const SEND: &str = "agents.message";

async fn ok(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn id(v: &Value) -> &str {
    v["id"].as_str().unwrap()
}

fn revision(f: &Value) -> Value {
    json!({"id":f["id"],"version":f["version"],"sha256":f["sha256"]})
}

struct Pair {
    owner: Ctx,
    brain: Arc<Scripted>,
    parent: String,
    child: Ctx,
    helper: Value,
    request: Value,
    other_message: Value,
    docs: Value,
    image: Value,
}

async fn desk(wait: bool, hold_parent: bool, send_files: bool) -> Pair {
    let brain = Scripted::replying(|_| vec![answer("Reviewed the result.")]);
    let mut modules = chausar_engine::modules();
    modules.retain(|m| m.name() != "providers");
    modules.push(Box::new(chausar_providers::testkit::module(brain.clone())));
    let k = testkit::kernel(modules).await;
    let c = testkit::owner(&k);
    let docs = ok(&c, "files.write", json!({"path":"schedule.txt","text":"Nine sharp."})).await;
    let image = ok(&c, "files.write", json!({"path":"map.png",
        "base64":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jR1sAAAAASUVORK5CYII="})).await;
    let helper =
        ok(&c, "agents.create", json!({"name":"Ira","role":"Planner","instructions":"Check schedules."}))
            .await;
    let chat = ok(&c, "conversations.create", json!({})).await;
    let mut outgoing = json!({"to":helper["id"],"text":"Check the schedule.", "wait":wait});
    if send_files {
        outgoing["files"] = json!([revision(&docs)]);
        outgoing["images"] = json!([revision(&image)]);
    }
    let mut first = vec![call(SEND, outgoing)];
    if hold_parent {
        first.push(Step::AwaitSteer);
    }
    first.push(answer("I asked Ira."));
    brain.then(first).then([
        call("messages.ask", json!({"question":"Which shop?","person_only":true})),
        answer("Waiting for the shop."),
    ]);
    let sent = ok(&c, "messages.send", json!({"conversation_id":chat["id"],"text":"When do we open?"})).await;
    let parent = sent["run_id"].as_str().unwrap().to_string();
    eventually("Ira waiting", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE parent_run_id=? AND state='waiting')",
                [&parent],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap()
    })
    .await;
    let (child, message): (String, String) = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT r.id,i.ref FROM runs r JOIN run_inputs i ON i.run_id=r.id
             WHERE r.parent_run_id=? AND i.kind='message'",
                [&parent],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    let request = ok(&c, "messages.get", json!({"id":message})).await;
    let child = c.k.ctx(Actor::Agent { agent_id: id(&helper).into(), run_id: child }, c.workspace().ok());
    Pair {
        owner: c,
        brain,
        parent,
        child,
        helper,
        request,
        other_message: sent["message_id"].clone(),
        docs,
        image,
    }
}

fn reply(p: &Pair) -> Value {
    json!({"to":"Chausar","reply_to":p.request["id"],"text":"The schedule is ready.",
        "files":[revision(&p.docs)],"images":[revision(&p.image)]})
}

fn has_media(inputs: &[Input]) -> bool {
    inputs.iter().any(|i| matches!(i, Input::File { .. } | Input::Image { .. }))
}

fn resumed(p: &Pair) -> Option<chausar_providers::testkit::Seen> {
    p.brain.seen().into_iter().filter(|s| s.run_id == p.parent).nth(1)
}

fn counts(p: &Pair) -> (i64, i64) {
    p.owner
        .read(|db| {
            let runs = db.query_row("SELECT count(*) FROM runs", [], |r| r.get(0))?;
            let news = db.query_row(
                "SELECT count(*) FROM run_inputs WHERE run_id=? AND kind='news'",
                [&p.parent],
                |r| r.get(0),
            )?;
            Ok((runs, news))
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn approval_covers_the_waiting_reply_reaction_and_exact_attachment_revisions() {
    let p = desk(true, false, false).await;
    ok(&p.owner, "permissions.save", json!({"policy":{
        "title":"Review Ira’s messages", "rule":"ask", "scope":{"tools":[SEND],"agent_ids":[p.helper["id"]]}
    }})).await;
    let mut input = reply(&p);
    input["text"] = json!("  The schedule is ready.  ");
    input["reaction"] = json!("👍");
    let ask = p.child.call(SEND, input.clone()).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired);
    let ask = ask.data.unwrap();
    let approval_id = &ask["approval_id"];
    let approval = ok(&p.owner, "approvals.get", json!({"id":approval_id})).await;
    let facts = &approval["facts"];
    let lines = facts["shown"].as_array().unwrap();
    let line = |label: &str| lines.iter().find(|line| line["label"] == label).unwrap();
    let sender = p.request["sender"]["agent_id"].as_str().unwrap();
    assert_eq!(facts["recipient"], sender);
    assert_eq!(line("Teammate recipient")["text"], format!("Chausar ({sender})").as_str());
    assert_eq!(line("Teammate message")["text"], "The schedule is ready.");
    assert_eq!(line("Reaction")["text"], "👍");
    assert_eq!(line("Reply to teammate message")["text"], p.request["id"]);
    assert_eq!(line("Note")["text"], "Send the reply and let the teammate continue their waiting work.");
    assert!(line("File")["text"].as_str().unwrap().contains("schedule.txt"));
    assert_eq!(line("File")["digest"], p.docs["sha256"]);
    assert_eq!(line("Inline image attachment")["digest"], p.image["sha256"]);
    assert!(!approval.to_string().contains("Nine sharp."));
    assert_eq!(counts(&p), (2, 0));

    let updated = ok(&p.owner, "files.write", json!({"path":"schedule.txt","text":"Ten sharp."})).await;
    let err = p
        .owner
        .call("approvals.answer", json!({"id":approval_id,"seen":facts["bound"],"approve":true}))
        .await
        .unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    assert_eq!(counts(&p), (2, 0));
    let request = ok(&p.owner, "messages.get", json!({"id":p.request["id"]})).await;
    assert!(request["reactions"].as_array().is_none_or(Vec::is_empty));

    input["files"] = json!([revision(&updated)]);
    let fresh = p.child.call(SEND, input).await.unwrap_err();
    assert_eq!(fresh.code, Code::ApprovalRequired);
    let fresh = fresh.data.unwrap();
    let new_id = &fresh["approval_id"];
    let current = ok(&p.owner, "approvals.get", json!({"id":new_id})).await;
    assert_ne!(current["facts"]["bound"], facts["bound"]);
    ok(&p.owner, "approvals.answer", json!({"id":new_id,"seen":current["facts"]["bound"],"approve":true}))
        .await;
    eventually("requester gets only the reviewed reply", || resumed(&p).is_some()).await;
    let turn = resumed(&p).unwrap();
    assert!(turn.text().contains("The schedule is ready."));
    assert!(has_media(&turn.input));
    let request = ok(&p.owner, "messages.get", json!({"id":p.request["id"]})).await;
    assert_eq!(request["reactions"], json!([{"emoji":"👍","by":[p.helper["id"]]}]));
    p.owner.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exact_file_and_image_replies_have_a_receipt_and_complete_the_wait_once() {
    let p = desk(true, false, true).await;
    let child = p.brain.seen().into_iter().find(|s| s.run_id != p.parent).unwrap();
    assert!(child.text().contains(id(&p.request)));
    assert!(has_media(&child.input));
    let reaction = json!({"to":"Chausar","reply_to":p.request["id"],"reaction":"👍","wait":true});
    let (_, review) = p.child.facts(SEND, &reaction).await.unwrap();
    assert!(review.unread.is_none());
    assert!(review.shown.iter().any(|line| line.text == "Add a reaction without starting new work."));
    assert!(review.shown.iter().all(|line| line.label != "Teammate message"));
    for _ in 0..2 {
        ok(&p.child, SEND, reaction.clone()).await;
    }
    assert_eq!(counts(&p), (2, 0));
    let request = ok(&p.owner, "messages.get", json!({"id":p.request["id"]})).await;
    assert_eq!(request["reactions"], json!([{"emoji":"👍","by":[p.helper["id"]]}]));

    let receipt = ok(&p.child, SEND, reply(&p)).await;
    let reply_m = ok(&p.owner, "messages.get", json!({"id":receipt["message_id"]})).await;
    assert_eq!(reply_m["reply_to"], p.request["id"]);
    assert_eq!(reply_m["conversation_id"], p.request["conversation_id"]);
    for (part, file) in [(1, &p.docs), (2, &p.image)] {
        assert_eq!(reply_m["parts"][part]["file_id"], file["id"]);
        assert_eq!(reply_m["parts"][part]["version"], file["version"]);
        assert_eq!(reply_m["parts"][part]["sha256"], file["sha256"]);
    }
    assert!(p.child.call(SEND, reply(&p)).await.is_err());
    eventually("requester reads the report", || resumed(&p).is_some()).await;
    let turn = resumed(&p).unwrap();
    assert!(turn.text().contains("The schedule is ready."));
    assert!(turn.input.iter().any(|i| matches!(i, Input::File { name, path, .. }
        if name == "schedule.txt" && std::fs::read_to_string(path).unwrap() == "Nine sharp.")));
    assert!(turn.input.iter().any(|i| matches!(i, Input::Image { mime, .. } if mime == "image/png")));
    assert_eq!(counts(&p), (2, 1));
    assert!(
        p.owner
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM messages m JOIN message_parts p ON p.message_id=m.id
             WHERE m.run_id=? AND p.body->>'$.text'='A teammate shared files for this reply.')",
                    [&p.parent],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
    );
    p.owner.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_nonwaiting_note_can_be_reacted_to_but_never_starts_a_return_turn() {
    let p = desk(false, false, false).await;
    let wrong = json!({"to":"Chausar","reply_to":p.other_message,"reaction":"👍"});
    assert_eq!(p.child.call(SEND, wrong).await.unwrap_err().code, Code::NotFound);
    let direct = json!({"id":p.request["id"],"emoji":"👍"});
    assert!(p.child.call("messages.react", direct).await.is_err());
    let returned =
        ok(&p.child, SEND, json!({"to":"Chausar","reply_to":p.request["id"],"text":"Thanks.","wait":true}))
            .await;
    assert!(returned["message_id"].is_string());
    assert!(p.child.call(SEND, reply(&p)).await.is_err());
    assert_eq!(counts(&p), (2, 0));
    assert!(resumed(&p).is_none());
    p.owner.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unsafe_references_and_a_read_denial_cannot_settle_the_wait() {
    let p = desk(true, false, false).await;
    let changed_file = ok(&p.owner, "files.write", json!({"path":"schedule.txt","text":"Ten sharp."})).await;
    let hidden = ok(&p.owner, "files.write", json!({"path":"draft.txt","text":"Unfinished."})).await;
    ok(&p.owner, "files.mark", json!({"id":hidden["id"],"draft":true})).await;
    let elsewhere =
        ok(&p.owner, "workspaces.create", json!({"name":"Other schedules","kind":"business"})).await;
    let other = p.owner.k.ctx(Actor::Owner, Some(id(&elsewhere)));
    let foreign = ok(&other, "files.write", json!({"path":"elsewhere.txt","text":"Eleven sharp."})).await;
    for files in [
        json!([revision(&p.docs)]),
        json!([revision(&hidden)]),
        json!([revision(&foreign)]),
        json!([{"path":"schedule.txt"}]),
    ] {
        let mut i = reply(&p);
        i["files"] = files;
        assert!(p.child.call(SEND, i).await.is_err());
    }
    let mut i = reply(&p);
    i["files"] = json!([revision(&changed_file)]);
    let requester = &p.request["sender"]["agent_id"];
    ok(&p.owner, "agents.update", json!({"id":requester,"tools":["runs.plan"]})).await;
    assert_eq!(p.child.call(SEND, i.clone()).await.unwrap_err().code, Code::Denied);
    ok(&p.owner, "agents.update", json!({"id":requester,"tools":[]})).await;
    ok(
        &p.owner,
        "permissions.save",
        json!({"policy":{"title":"Keep files with Ira","rule":"deny",
        "scope":{"tools":["files.read"],"agent_ids":[p.request["sender"]["agent_id"]]}}}),
    )
    .await;
    assert_eq!(p.child.call(SEND, i).await.unwrap_err().code, Code::Denied);
    assert_eq!(counts(&p), (2, 0));
    p.owner.k.shutdown().await;
}

enum Revoke {
    Revision,
    Readership,
    ReadPolicy,
}

async fn revoke_before_delivery(revoke: Revoke) -> Result<()> {
    let p = desk(true, true, false).await;
    ok(&p.child, SEND, reply(&p)).await;
    match revoke {
        Revoke::Revision => {
            ok(&p.owner, "files.write", json!({"path":"schedule.txt","text":"Ten sharp."})).await;
        }
        Revoke::Readership => {
            let other = ok(
                &p.owner,
                "agents.create",
                json!({"name":"Leela","role":"Planner",
                "instructions":"Check appointments."}),
            )
            .await;
            p.owner.write(|tx| {
                tx.execute(
                    "UPDATE conversations SET agent_access_history=json_array(?1) WHERE id=?2",
                    params![id(&other), p.request["conversation_id"].as_str()],
                )?;
                Ok(())
            })?;
        }
        Revoke::ReadPolicy => {
            ok(
                &p.owner,
                "permissions.save",
                json!({"policy":{"title":"Keep files with Ira","rule":"deny",
                "scope":{"tools":["files.read"],"agent_ids":[p.request["sender"]["agent_id"]]}}}),
            )
            .await;
        }
    }
    ok(&p.owner, "runs.steer", json!({"id":p.parent,"text":"Please give the result."})).await;
    eventually("requester resumes without unreleased files", || resumed(&p).is_some()).await;
    let turn = resumed(&p).unwrap();
    assert!(!has_media(&turn.input));
    assert!(turn.text().contains("attachments are no longer available"), "{turn:?}");
    assert_eq!(counts(&p), (2, 1));
    p.owner.k.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delivery_rechecks_the_revision_readers_and_policy_while_the_requester_is_busy() {
    for revoke in [Revoke::Revision, Revoke::Readership, Revoke::ReadPolicy] {
        revoke_before_delivery(revoke).await.unwrap();
    }
}
