//! Switchkar, scenario E. Real receipt, application, permission and restart paths. Only the
//! operator's private Unix socket is used, with fictional people and no third-party connection.
#![cfg(unix)]
mod common;

use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_careers::applications::Bridge;
use chausar_kernel::{Autonomy, Code, Home};
use common::{Make, World};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;

const JOB: &str = "https://job-boards.greenhouse.io/cedarplain/jobs/4001";
const SUBMIT: &str = "careers.application_submit";
const SETTLE: &str = "careers.application_settle";
const APPROVE: &str = "careers.application_approve";

async fn reopen(w: World) -> World {
    let ws = w.c.workspace().unwrap();
    let bridge = Bridge::parse(&json!({"board":"cedarplain","workspace":ws}).to_string()).unwrap();
    let next = Make {
        bridge: Some(bridge),
        home: Some(w.k.home().clone()),
        others: Some(w.o.clone()),
        at: Some(w.now()),
        ..Default::default()
    };
    w.k.shutdown().await;
    drop(w);
    next.go().await
}

async fn draft(url: &str, allow: bool) -> (World, Value, UnixListener) {
    // A short temporary path fits Darwin's sockaddr_un.
    let home = Home::new(
        std::env::temp_dir().join(format!("job-{}", &uuid::Uuid::new_v4().simple().to_string()[..14])),
    );
    let w = reopen(Make { home: Some(home), ..Default::default() }.go().await).await;
    let listener = UnixListener::bind(w.k.home().root().join("applications.sock")).unwrap();
    let p = w.ready("Mira Example", "+447700900081").await;
    w.ok("careers.role_add", json!({
        "company":"Cedar Plain", "company_domain":"cedarplain.example", "title":"Product Manager",
        "city":"Bengaluru", "url":url, "posted_on":"2026-01-03", "text":"You will own billing and payments."
    })).await;
    w.grades("strong", &p.led);
    let who = json!({"candidate_id":p.id});
    w.ok("careers.match", who.clone()).await;
    let list = w.ok("careers.shortlist_build", who).await;
    let job = list["roles"][0]["id"].as_str().unwrap();
    w.ok("careers.shortlist_answer", json!({"opportunity_id":job,"answer":"accept"})).await;
    if allow {
        let site =
            w.ok("careers.site_allow", json!({"url":url,"allowed":true,"note":"Synthetic adapter"})).await;
        assert_eq!(site["supported"], url == JOB);
    }
    let cv = w.cv(&p, job).await;
    w.ok("careers.document_file", json!({"id":cv["id"]})).await;
    let a = w
        .ok(
            "careers.application_prepare",
            json!({
                "opportunity_id":job, "cv_id":cv["id"],
                "answers":[{"question":"Office?","answer":"Bengaluru"}], "checklist":["Private note"]
            }),
        )
        .await;
    (w, a, listener)
}
fn exact(a: &Value) -> Value {
    json!({"id":a["id"],"fingerprint":a["fingerprint"]})
}
async fn approval(w: &World, a: &Value) -> Value {
    let mut yes = exact(a);
    yes["quote"] = json!("Yes");
    yes["statement_id"] = json!(w.says(a["candidate_id"].as_str().unwrap(), "Yes").await);
    yes
}
async fn ready() -> (World, Value, UnixListener) {
    let (w, a, board) = draft(JOB, true).await;
    let approved = w.ok(APPROVE, approval(&w, &a).await).await;
    assert_eq!(approved["state"], "approved");
    assert_eq!(approved["route"], "bridge");
    (w, approved, board)
}
fn accepted(req: &Value) -> Value {
    json!({"binding":req["binding"],"status":"accepted","reference":"CEDAR-41"})
}
async fn receive(board: &UnixListener) -> (Value, tokio::net::UnixStream) {
    let (mut sock, _) = board.accept().await.unwrap();
    let mut bytes = vec![];
    sock.read_to_end(&mut bytes).await.unwrap();
    (serde_json::from_slice(&bytes).unwrap(), sock)
}
async fn exchange(
    w: &World,
    board: &UnixListener,
    op: &str,
    input: Value,
    reply: impl FnOnce(&Value) -> Value,
) -> (chausar_kernel::Result<Value>, Value) {
    let respond = async {
        let (request, mut sock) = receive(board).await;
        sock.write_all(reply(&request).to_string().as_bytes()).await.unwrap();
        sock.shutdown().await.unwrap();
        request
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(w.as_(&w.c, op, input), respond)
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_owner_can_send_the_one_pack_this_candidate_approved() {
    let (w, a, board) = draft(JOB, true).await;
    assert_eq!(a["route"], "bridge");
    let call = exact(&a);
    w.no(SUBMIT, call.clone()).await;
    w.no(APPROVE, call.clone()).await;
    let other = w.person("Asha Example", "+447700900082").await;
    for (id, words) in [(&other[..], "Yes"), (a["candidate_id"].as_str().unwrap(), "Yes, but wait")] {
        let mut bad = call.clone();
        bad["statement_id"] = json!(w.says(id, words).await);
        bad["quote"] = json!("Yes");
        w.no(APPROVE, bad).await;
    }
    let yes = approval(&w, &a).await;
    w.ok(APPROVE, yes.clone()).await;
    let updated = w
        .ok(
            "careers.application_prepare",
            json!({"opportunity_id":a["opportunity_id"],
        "cv_id":a["pack"]["cv"]["document_id"],"checklist":["Private note"]}),
        )
        .await;
    assert_ne!(updated["fingerprint"], a["fingerprint"]);
    let mut stale = yes;
    stale["fingerprint"] = updated["fingerprint"].clone();
    w.no(APPROVE, stale).await;
    w.ok(APPROVE, approval(&w, &updated).await).await;
    w.no(SUBMIT, call).await;
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let helper = w.at("run", level);
        assert_eq!(w.as_(&helper, SUBMIT, exact(&updated)).await.unwrap_err().code, Code::Denied);
    }
    assert!(w.waiting().is_empty());
    assert_eq!(w.one::<i64>("SELECT count(*) FROM receipts WHERE tool='careers.application_submit'"), 0);
    let (sent, request) = exchange(&w, &board, SUBMIT, exact(&updated), accepted).await;
    let sent = sent.unwrap();
    assert_eq!(sent["state"], "submitted");
    assert_eq!(sent["reference"], "CEDAR-41");
    assert!(sent["reported_at"].is_null());
    assert_eq!(request["operation"], "submit");
    assert_eq!(request["binding"]["posting"], JOB);
    assert_eq!(request["binding"]["candidate"], a["candidate_id"]);
    assert_eq!(request["binding"]["fingerprint"], updated["fingerprint"]);
    let cv = &request["payload"]["files"]["cv"];
    assert_eq!(cv["sha256"], a["pack"]["cv"]["file_sha"]);
    let bytes = STANDARD.decode(cv["base64"].as_str().unwrap()).unwrap();
    assert!(String::from_utf8(bytes).unwrap().contains("Mira Example"));
    assert!(!request.to_string().contains("Private note"));
    let w = reopen(w).await;
    w.no(SUBMIT, exact(&updated)).await;
    let receipt = w.ok("receipts.get", json!({"id":sent["receipt_id"]})).await;
    assert_eq!(receipt["state"], "confirmed");
    assert_eq!(receipt["response"], accepted(&request));
    assert_eq!(receipt["attempts"], 1);
    assert!(receipt["request"]["payload"].is_null());
    assert_eq!(w.ok("careers.numbers", json!({})).await["applications_confirmed"], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interrupted_delivery_recovers_only_with_the_same_applicant_job_and_version() {
    let (w, a, board) = ready().await;
    let call = exact(&a);
    let approved = w.todos("submit").await;
    assert_eq!(approved.len(), 1);
    assert_eq!(approved[0]["data"]["application_id"], a["id"]);
    // Stop listening while the operator still has the request. Even the application write
    // after external() is lost. On restart only a status lookup may leave the engine.
    let (request, stream) = tokio::select! {
        r=w.as_(&w.c,SUBMIT,call.clone())=>panic!("returned before receipt {r:?}"),
        got=receive(&board)=>got,
    };
    assert_eq!(request["payload"]["answers"], json!([{"question":"Office?","answer":"Bengaluru"}]));
    assert!(w.todos("submit").await.is_empty(), "already in flight");
    drop(stream);
    let w = reopen(w).await;
    let get = json!({"id":a["id"]});
    let lost = w.ok("careers.application", get.clone()).await;
    assert_eq!(lost["state"], "uncertain");
    assert!(lost["receipt_id"].is_string());
    assert!(w.todos("submit").await.is_empty());
    let checks = w.todos("check_application").await;
    assert_eq!(checks.len(), 1);
    let task = &checks[0];
    assert_eq!(task["id"], approved[0]["id"]);
    assert_eq!(task["candidate_id"], a["candidate_id"]);
    assert_eq!(task["data"]["application_id"], a["id"]);
    assert_eq!(task["data"]["bridge"], true);
    assert_eq!(task["data"]["flag_id"], w.flags("ops").await[0]["id"]);
    assert!(
        task["detail"]
            .as_str()
            .unwrap()
            .starts_with("We cannot tell whether the application to Cedar Plain arrived.")
    );
    assert!(task["data"]["fingerprint"].is_null());
    w.no(SUBMIT, call.clone()).await;
    w.no(SETTLE, json!({"id":a["id"],"arrived":true,"reference":"invented"})).await;
    w.no(SETTLE, json!({"id":a["id"],"arrived":false})).await;
    let status = json!({"id":a["id"],"arrived":true});
    for wrong in ["candidate", "posting", "fingerprint", "key", "application", "reference", "status"] {
        let (result, check) = exchange(&w, &board, SETTLE, status.clone(), |q| {
            let mut answer = accepted(q);
            match wrong {
                "reference" => answer["reference"] = json!(" "),
                "status" => answer["status"] = json!("pending"),
                other => answer["binding"][other] = json!("somebody-else"),
            }
            answer
        })
        .await;
        assert_eq!(check, json!({"operation":"status","binding":request["binding"]}));
        assert_eq!(result.unwrap_err().code, Code::Uncertain);
        assert_eq!(w.ok("careers.application", get.clone()).await, lost);
    }
    assert_eq!(w.ok("careers.numbers", json!({})).await["applications_confirmed"], 0);
    assert_eq!(w.todos("check_application").await, checks);
    let (done, check) = exchange(&w, &board, SETTLE, status.clone(), accepted).await;
    assert_eq!(check["operation"], "status");
    assert_eq!(done.unwrap()["reference"], "CEDAR-41");
    let w = reopen(w).await;
    assert!(w.todos("submit").await.is_empty());
    assert!(w.todos("check_application").await.is_empty());
    assert!(w.flags("ops").await.is_empty());
    w.no(SUBMIT, call).await;
    w.no(SETTLE, status).await;
    let receipt = w.ok("receipts.get", json!({"id":lost["receipt_id"]})).await;
    assert_eq!(receipt["attempts"], 1);
    assert_eq!(receipt["state"], "confirmed");
    assert_eq!(receipt["response"], accepted(&request));
    assert_eq!(w.ok("careers.numbers", json!({})).await["applications_confirmed"], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wrong_job_in_the_first_reply_never_becomes_proof_or_a_retry() {
    let (w, a, board) = ready().await;
    let (r, _) = exchange(&w, &board, SUBMIT, exact(&a), |q| {
        let mut reply = accepted(q);
        reply["binding"]["posting"] = json!("https://job-boards.greenhouse.io/cedarplain/jobs/4002");
        reply
    })
    .await;
    assert_eq!(r.unwrap_err().code, Code::Uncertain);
    let w = reopen(w).await;
    w.no(SUBMIT, exact(&a)).await;
    let lost = w.ok("careers.application", json!({"id":a["id"]})).await;
    assert_eq!(lost["state"], "uncertain");
    assert!(lost["reference"].is_null());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn withdrawn_consent_or_site_permission_stops_the_exact_approved_call() {
    let (w, a, _board) = ready().await;
    w.ok("careers.site_allow", json!({"url":JOB,"allowed":false})).await;
    w.no(SUBMIT, exact(&a)).await;
    w.ok("careers.site_allow", json!({"url":JOB,"allowed":true})).await;
    w.ok("careers.candidate_opt_out", json!({"id":a["candidate_id"],"why":"STOP"})).await;
    w.calm().await;
    w.no(SUBMIT, exact(&a)).await;
    assert_eq!(w.one::<i64>("SELECT count(*) FROM receipts WHERE tool='careers.application_submit'"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn permission_for_another_board_or_a_late_allow_keeps_the_handoff_manual() {
    for (url, allow) in [
        (JOB, false),
        ("https://job-boards.greenhouse.io/birch/jobs/4001", true),
        ("https://jobs.lever.co/cedarplain/4001", true),
    ] {
        let (w, a, _board) = draft(url, allow).await;
        assert_eq!(a["route"], "candidate_applies");
        w.ok("careers.site_allow", json!({"url":JOB,"allowed":true})).await;
        let approved = w.ok(APPROVE, exact(&a)).await;
        assert_eq!(approved["state"], "handed_over");
        w.no(SUBMIT, exact(&a)).await;
        let report = w.ok("careers.application_report", json!({"id":a["id"]})).await;
        assert_eq!(report["state"], "reported");
        assert!(report["receipt_id"].is_null() && report["reference"].is_null());
        let n = w.ok("careers.numbers", json!({})).await;
        assert_eq!(n["applications_confirmed"], 0);
        assert_eq!(n["applications_reported"], 1);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_finishes_a_committed_receipt_even_if_the_application_write_was_lost() {
    let (w, a, board) = ready().await;
    // Interrupt only the final application transaction, after the external receipt commits.
    w.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER stop_after_proof BEFORE UPDATE OF reference ON careers_applications
            WHEN NEW.reference IS NOT NULL BEGIN SELECT RAISE(ABORT, 'test interruption'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    let (result, _) = exchange(&w, &board, SUBMIT, exact(&a), accepted).await;
    assert!(result.is_err());
    assert_eq!(w.one::<String>("SELECT state FROM careers_applications"), "submitting");
    w.k.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER stop_after_proof")?;
            Ok(())
        })
        .unwrap();
    let w = reopen(w).await;
    let sent = w.ok("careers.application", json!({"id":a["id"]})).await;
    assert_eq!(sent["state"], "submitted");
    assert_eq!(sent["reference"], "CEDAR-41");
    w.no(SUBMIT, exact(&a)).await;
    assert_eq!(w.one::<i64>("SELECT attempts FROM receipts WHERE tool='careers.application_submit'"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_socket_is_known_to_have_sent_nothing() {
    let (w, a, board) = ready().await;
    drop(board);
    w.no(SUBMIT, exact(&a)).await;
    assert_eq!(w.one::<String>("SELECT state FROM careers_applications"), "approved");
    assert_eq!(
        w.one::<String>("SELECT state FROM receipts WHERE tool='careers.application_submit'"),
        "failed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restored_application_without_a_receipt_needs_the_exact_journal_entry() {
    use chausar_careers::machines::{ApplicationEvent, ApplicationMachine};

    let (w, a, board) = ready().await;
    // The copy stops between the application transition and the local intent. Only
    // the adapter's independent journal can tell whether delivery later happened.
    w.k.db()
        .write(|tx| {
            tx.advance::<ApplicationMachine>(a["id"].as_str().unwrap(), ApplicationEvent::Submit, None)?;
            Ok(())
        })
        .unwrap();
    let w = reopen(w).await;
    let get = json!({"id":a["id"]});
    let lost = w.ok("careers.application", get.clone()).await;
    assert_eq!(lost["state"], "uncertain");
    assert!(lost["receipt_id"].is_null());
    assert_eq!(w.flags("ops").await.len(), 1);
    let status = json!({"id":a["id"],"arrived":true});
    let binding = json!({
        "protocol":"chausar.application/1", "workspace":w.c.workspace().unwrap(),
        "key":format!("verified:application:{}:{}",a["id"].as_str().unwrap(),a["fingerprint"].as_str().unwrap()),
        "application":a["id"], "candidate":a["candidate_id"], "opportunity":a["opportunity_id"],
        "posting":JOB, "fingerprint":a["fingerprint"]
    });
    let lookup = json!({"operation":"status","binding":binding});
    let journal = accepted(&lookup);
    w.no(SUBMIT, exact(&a)).await;
    w.no(SETTLE, json!({"id":a["id"],"arrived":true,"reference":"CEDAR-41"})).await;
    w.no(SETTLE, json!({"id":a["id"],"arrived":false})).await;
    let mut stale = journal.clone();
    stale["binding"]["workspace"] = json!("elsewhere");
    for reply in [json!({"status":"unknown"}), stale] {
        let (result, request) = exchange(&w, &board, SETTLE, status.clone(), |_| reply).await;
        assert_eq!(request, lookup);
        let err = result.unwrap_err();
        assert_eq!(err.code, Code::Uncertain);
        assert!(err.recovery.unwrap().contains("Do not send"));
        assert_eq!(w.ok("careers.application", get.clone()).await, lost);
        assert_eq!(w.one::<i64>("SELECT count(*) FROM receipts WHERE tool='careers.application_submit'"), 0);
        assert_eq!(w.ok("careers.numbers", json!({})).await["applications_confirmed"], 0);
    }

    let (result, request) = exchange(&w, &board, SETTLE, status.clone(), |_| journal.clone()).await;
    assert_eq!(request, lookup);
    let done = result.unwrap();
    assert_eq!(done["state"], "submitted");
    assert_eq!(done["reference"], "CEDAR-41");
    assert!(w.flags("ops").await.is_empty());
    let w = reopen(w).await;
    w.no(SUBMIT, exact(&a)).await;
    w.no(SETTLE, status).await;
    let receipt = w.ok("receipts.get", json!({"id":done["receipt_id"]})).await;
    assert_eq!(receipt["state"], "confirmed");
    assert_eq!(receipt["request"], lookup);
    assert_eq!(receipt["response"], journal);
    assert_eq!(receipt["attempts"], 0);
    assert_eq!(receipt["key"], binding["key"]);
    assert_eq!(w.ok("careers.numbers", json!({})).await["applications_confirmed"], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_receipt_lost_during_the_lookup_cannot_be_silently_replaced() {
    let (w, a, board) = ready().await;
    let (result, request) = exchange(&w, &board, SUBMIT, exact(&a), |_| Value::Null).await;
    let err = result.unwrap_err();
    let id = err.data.unwrap()["receipt_id"].as_str().unwrap().to_string();
    let status = json!({"id":a["id"],"arrived":true});
    let (result, check) = exchange(&w, &board, SETTLE, status.clone(), |_| {
        w.k.db()
            .write(|tx| {
                tx.execute("DELETE FROM receipts WHERE id=?", [&id])?;
                Ok(())
            })
            .unwrap();
        accepted(&request)
    })
    .await;
    assert_eq!(check, json!({"operation":"status","binding":request["binding"]}));
    assert_eq!(result.unwrap_err().code, Code::Conflict);
    let lost = w.ok("careers.application", json!({"id":a["id"]})).await;
    assert_eq!(lost["state"], "uncertain");
    assert_eq!(lost["receipt_id"], id);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM receipts WHERE tool='careers.application_submit'"), 0);

    // The owner can now check the dangling link afresh. No new submission is made.
    let (result, again) = exchange(&w, &board, SETTLE, status, |_| accepted(&request)).await;
    assert_eq!(again, check);
    let recovered = result.unwrap();
    assert_ne!(recovered["receipt_id"], id);
    assert_eq!(recovered["reference"], "CEDAR-41");
    w.no(SUBMIT, exact(&a)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn losing_the_link_does_not_bypass_a_conflicting_receipt() {
    let (w, a, board) = ready().await;
    let (result, request) = exchange(&w, &board, SUBMIT, exact(&a), |_| Value::Null).await;
    let id = result.unwrap_err().data.unwrap()["receipt_id"].clone();
    let receipt = w.ok("receipts.get", json!({"id":id})).await;
    let set_request = |body: &Value| {
        w.k.db()
            .write(|tx| {
                tx.execute("UPDATE careers_applications SET receipt_id=NULL", [])?;
                tx.execute(
                    "UPDATE receipts SET request=? WHERE id=?",
                    [body.to_string(), id.as_str().unwrap().to_string()],
                )?;
                Ok(())
            })
            .unwrap()
    };
    let status = json!({"id":a["id"],"arrived":true});
    set_request(&json!({"binding":{"candidate":"another"}}));
    assert_eq!(w.no(SETTLE, status.clone()).await.code, Code::Uncertain);
    set_request(&receipt["request"]);
    let (result, check) = exchange(&w, &board, SETTLE, status, |_| accepted(&request)).await;
    assert_eq!(check, json!({"operation":"status","binding":request["binding"]}));
    assert_eq!(result.unwrap()["receipt_id"], id);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM receipts WHERE tool='careers.application_submit'"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn today_rechecks_the_candidate_version_and_target_before_offering_an_application() {
    let (w, a, _board) = ready().await;
    let other = w.person("Asha Example", "+447700900082").await;
    let who = a["candidate_id"].as_str().unwrap();
    let key = w.one::<String>("SELECT key FROM careers_todos WHERE kind='submit'");
    // A stale panel target must not redirect the action, even with a valid task key.
    let change = |candidate: &str, key: &str| {
        w.k.db().write(|tx| {
            tx.execute(
                "UPDATE careers_todos SET candidate_id=?, key=?, data='{}', detail='obsolete' WHERE kind='submit'",
                [candidate, key],
            )?;
            Ok(())
        }).unwrap();
    };
    change(&other, &key);
    assert!(w.todos("submit").await.is_empty());
    change(who, &format!("{key}:obsolete"));
    assert!(w.todos("submit").await.is_empty());
    change(who, &key.replace("submit:", "other:"));
    assert!(w.todos("submit").await.is_empty());
    change(who, &key);
    let current = w.todos("submit").await;
    assert_eq!(current.len(), 1);
    assert_eq!(current[0]["data"]["application_id"], a["id"]);
    assert_eq!(current[0]["data"]["fingerprint"], a["fingerprint"]);
    assert_ne!(current[0]["detail"], "obsolete");
    w.ok("careers.application_withdraw", json!({"id":a["id"],"why":"No longer applying"})).await;
    assert!(w.todos("submit").await.is_empty());
    assert!(w.todos("check_application").await.is_empty());
}
