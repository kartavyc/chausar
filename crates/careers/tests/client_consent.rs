//! The desk's email evidence is checked by Careers even when a mutation is called directly.

#[allow(dead_code)]
#[path = "common/apply.rs"]
mod apply;
mod common;

use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Role};
use common::post::Post;
use common::{Make, World};
use serde_json::{Value, json};

const CLIENT: &str = "obj_desk_client";
const EMAIL: &str = "asha@mail.example";
const PROFILE: &str = "careers.profile_answer";
const APPROVE: &str = "careers.application_approve";

fn member(w: &World) -> Ctx {
    w.k.ctx(Actor::Person { device_id: "deskmate".into(), role: Role::Member }, w.c.workspace().ok())
}

fn desk_file(w: &World, candidate: &str) {
    let fields = json!({"candidate":candidate, "email":EMAIL, "asked":"nothing"});
    w.c.write(|tx| {
        tx.execute(
            "INSERT INTO objects(id, workspace_id, type, title, fields, version, lineage, created_at, updated_at)
             VALUES(?1,?2,'js_client','Asha',?3,1,'{}',?4,?4)",
            params![CLIENT, w.c.workspace()?, fields.to_string(), tx.now],
        )?;
        Ok(())
    }).unwrap();
}

/// File a sent question and its reply using a synthetic inbox. The provider's attestation is
/// separate, so tests can test the same delivery both with and without authenticating its sender.
fn question(w: &World, key: &str, kind: &str, id: &str, version: &str, words: &str) -> Value {
    let q = format!("caq_{key}");
    let sequence = format!("seq_{key}");
    let step = format!("step_{key}");
    let original = format!("msg_{q}");
    let receipt = format!("rcp_{key}");
    let fingerprint = format!("print_{key}");
    let heard = Post::direct_reply(
        &w.c,
        &json!({"id": q, "subject":"Please review this version", "text":"Is this exact version right?"}),
        EMAIL,
        words,
    );
    let rules = json!([
        {"id":CLIENT, "field":"asked", "is":kind},
        {"id":CLIENT, "field":"asked_about", "is":id},
        {"id":CLIENT, "field":"asked_version", "is":version}
    ])
    .to_string();
    w.c.write(|tx| {
        let ws = w.c.workspace()?;
        tx.execute(
            "UPDATE objects SET fields=json_set(fields,'$.asked',?1,'$.asked_about',?2,
               '$.asked_version',?3,'$.asked_sequence',?4,'$.asked_message_version',?5)
             WHERE id=?6",
            params![kind, id, version, sequence, fingerprint, CLIENT],
        )?;
        tx.execute(
            "INSERT INTO outreach_sequences(id,workspace_id,state,address,match_key,channel,connection_id,
               about_type,about_id,first_key,purpose,unasked,intents,approval,stop_on,evidence,plan,rev,
               created_by,created_at,updated_at)
             VALUES(?1,?2,'finished',?3,?3,'email','con_desk','js_client',?4,?1,'service',0,'[]',
               'each','[]','[]',1,1,'owner',?5,?5)",
            params![sequence, ws, EMAIL, CLIENT, tx.now],
        )?;
        tx.execute(
            "INSERT INTO outreach_steps(id,workspace_id,sequence_id,n,state,text,approved_fingerprint,
                attempt,tries,message_id,receipt_id,only_while,created_at,updated_at,revised_at)
             VALUES(?1,?2,?3,1,'sent','Is this exact version right?',?4,0,1,?5,?6,?7,?8,?8,?8)",
            params![step, ws, sequence, fingerprint, original, receipt, rules, tx.now],
        )?;
        tx.execute("UPDATE inbox_outbox SET receipt_id=?1 WHERE id=?2", [&receipt, &original])?;
        Ok(())
    })
    .unwrap();
    heard
}

#[tokio::test(flavor = "multi_thread")]
async fn a_desk_profile_answer_requires_the_authenticated_reply_to_the_current_card() {
    let post = Post::with_direct_mail();
    let w = Make { post: Some(post.clone()), ..Default::default() }.go().await;
    let p = w.person("Asha Nair", "+447700900142").await;
    w.opt_in(&p).await;
    w.claim(&p, "I manage the stock", "I manage the stock").await;
    desk_file(&w, &p);
    let card = w.ok("careers.profile_card", json!({"id":p})).await;
    let card = card["id"].as_str().unwrap();
    let input = |h| json!({"candidate_id":p, "card_id":card, "answer":"Yes", "heard":h});
    let assistant = w.at("profile", Autonomy::Autonomous);
    assert_eq!(member(&w).call(PROFILE, input(Value::Null)).await.unwrap_err().code, Code::Denied);
    let detail = w.ok("careers.candidate", json!({"id": p})).await;
    let profile = detail["questions"].as_array().unwrap().iter().find(|q| q["kind"] == "profile").unwrap();
    let answer = |words, heard| json!({"id": profile["id"], "answer": words, "heard": heard});
    assert_eq!(
        member(&w)
            .call("careers.question_answer", answer("Looks right", Value::Null))
            .await
            .unwrap_err()
            .code,
        Code::Denied
    );
    assert_eq!(w.ok("careers.candidate", json!({"id": p})).await["questions"], detail["questions"]);
    assert_eq!(w.ok("careers.evidence", json!({"id": p})).await[0]["state"], "claimed");

    let scheduling = Post::direct_reply(
        &w.c,
        &json!({"id":"caq_schedule", "subject":"Scheduling", "text":"Can you meet Monday?"}),
        EMAIL,
        "Yes",
    );
    post.attest(&w.c, scheduling["message_id"].as_str().unwrap(), EMAIL);
    assert_eq!(
        member(&w).call("careers.question_answer", answer("Yes", scheduling.clone())).await.unwrap_err().code,
        Code::Conflict
    );
    let heard = question(&w, "profile", "profile", card, card, "Yes");
    for wrong in [scheduling, heard.clone()] {
        assert_eq!(assistant.call(PROFILE, input(wrong)).await.unwrap_err().code, Code::Conflict);
    }
    post.attest(&w.c, heard["message_id"].as_str().unwrap(), EMAIL);
    w.c.write(|tx| {
        tx.execute(
            "UPDATE objects SET fields=json_set(fields,'$.asked_message_version','wrong') WHERE id=?",
            [CLIENT],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(assistant.call(PROFILE, input(heard.clone())).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        w.ok("careers.profile_confirmation", json!({"candidate_id":p,"card_id":card})).await["confirmed"],
        false
    );
    w.c.write(|tx| {
        tx.execute(
            "UPDATE objects SET fields=json_set(fields,'$.asked_message_version','print_profile') WHERE id=?",
            [CLIENT],
        )?;
        Ok(())
    })
    .unwrap();
    member(&w).call("careers.question_answer", answer("Yes", heard.clone())).await.unwrap();
    assert_eq!(
        w.ok("careers.profile_confirmation", json!({"candidate_id":p,"card_id":card})).await["confirmed"],
        true
    );

    // An older whole yes still cannot confirm the replacement card.
    w.k.clock().advance(2000);
    w.claim(&p, "I prepare weekly reports", "I prepare weekly reports").await;
    let replacement = w.ok("careers.profile_card", json!({"id":p})).await;
    let mut answer = input(heard);
    answer["card_id"] = replacement["id"].clone();
    assert_eq!(assistant.call(PROFILE, answer).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        w.ok(PROFILE, json!({"candidate_id":p, "card_id":replacement["id"], "answer":"Looks right"})).await["confirmed"],
        true
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_desk_application_uses_the_reply_to_its_own_pack_and_only_the_owner_can_attest() {
    let post = Post::with_direct_mail();
    let w = Make { post: Some(post.clone()), ..Default::default() }.go().await;
    let p = w.ready("Asha Nair", "+447700900142").await;
    let role = w.chosen(&p, "Orbit Labs").await;
    let pack = apply::pack(&w, &p, &role).await;
    let id = pack["id"].as_str().unwrap();
    let version = pack["fingerprint"].as_str().unwrap();
    desk_file(&w, &p.id);

    let workflow = w.c.clone().with_actor(Actor::Workflow {
        workflow_id: "flow_desk".into(),
        run_id: "run_desk".into(),
        step: None,
        reach: None,
    });
    let input =
        |s: &Value, quote: &str| json!({"id":id,"fingerprint":version,"statement_id":s["id"],"quote":quote});
    assert_eq!(
        member(&w).call(APPROVE, json!({"id":id,"fingerprint":version})).await.unwrap_err().code,
        Code::Denied
    );
    let unrelated = question(&w, "unrelated", "profile", "card_elsewhere", "card_elsewhere", "Yes");
    post.attest(&w.c, unrelated["message_id"].as_str().unwrap(), EMAIL);
    let statement = w
        .ok(
            "careers.statement_add",
            json!({"candidate_id":p.id,"kind":"email","text":"Yes","heard":unrelated}),
        )
        .await;
    assert_eq!(workflow.call(APPROVE, input(&statement, "Yes")).await.unwrap_err().code, Code::Conflict);
    w.c.write(|tx| {
        tx.execute(
            "UPDATE objects SET fields=json_set(fields,'$.asked','papers','$.asked_about',?1,
               '$.asked_version',?2) WHERE id=?3",
            [id, version, CLIENT],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(workflow.call(APPROVE, input(&statement, "Yes")).await.unwrap_err().code, Code::Conflict);

    let ambiguous = question(&w, "ambiguous", "papers", id, version, "Yes, but wait");
    post.attest(&w.c, ambiguous["message_id"].as_str().unwrap(), EMAIL);
    let statement = w
        .ok(
            "careers.statement_add",
            json!({"candidate_id":p.id,"kind":"email","text":"Yes","heard":ambiguous}),
        )
        .await;
    assert_eq!(workflow.call(APPROVE, input(&statement, "Yes")).await.unwrap_err().code, Code::Conflict);
    assert!(w.ok("careers.application", json!({"id":id})).await["approved"].is_null());

    let verified = question(&w, "papers", "papers", id, version, "Yes");
    post.attest(&w.c, verified["message_id"].as_str().unwrap(), EMAIL);
    let statement = w
        .ok(
            "careers.statement_add",
            json!({"candidate_id":p.id,"kind":"email","text":"Yes","heard":verified}),
        )
        .await;
    let recorded = workflow.call(APPROVE, input(&statement, "Yes")).await.unwrap();
    assert_eq!(recorded["approved"], version);
    assert_eq!(recorded["approved_by"], "message");

    // A newer version needs consent again even if someone quotes the same statement.
    w.k.clock().advance(2000);
    let revised = w
        .ok(
            "careers.application_prepare",
            json!({
                "opportunity_id":role, "cv_id":pack["pack"]["cv"]["document_id"],
                "letter_id":pack["pack"]["letter"]["document_id"], "checklist":["Revised answers"],
            }),
        )
        .await;
    let updated = |s: &Value| {
        json!({
            "id":id,"fingerprint":revised["fingerprint"],"statement_id":s["id"],"quote":"Yes"
        })
    };
    assert_eq!(workflow.call(APPROVE, updated(&statement)).await.unwrap_err().code, Code::Conflict);
    let direct = w.ok("careers.statement_add", json!({"candidate_id":p.id,"kind":"call","text":"Yes"})).await;
    assert_eq!(member(&w).call(APPROVE, updated(&direct)).await.unwrap_err().code, Code::Denied);
    let approved = w.ok(APPROVE, updated(&direct)).await;
    assert_eq!(approved["approved"], revised["fingerprint"]);
    assert_eq!(approved["approved_by"], "owner");
}
