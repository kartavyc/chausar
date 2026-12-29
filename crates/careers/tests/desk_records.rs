//! Resolve a record and its candidate on the same desk before using either.
#[allow(dead_code)]
#[path = "common/apply.rs"]
mod apply;
mod common;

use chausar_kernel::{Actor, Autonomy, Code, Ctx, Role};
use common::{World, world};
use serde_json::{Value, json};

async fn other_desk(w: &World) -> Ctx {
    let desk = w.ok("workspaces.create", json!({"name":"Second desk","kind":"business"})).await;
    w.k.ctx(Actor::Owner, desk["id"].as_str())
}

async fn absent(c: &Ctx, op: &str, input: &Value) {
    let e = c.call(op, input.clone()).await.unwrap_err();
    assert_eq!(e.code, Code::NotFound, "{op}: {e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn dismissal_checks_the_desk_before_advancing_or_clearing_the_flag() {
    let w = world().await;
    let other = other_desk(&w).await;
    w.person("Arun Dev", "+447700900170").await;
    w.calm().await;
    w.hears("+447700900171", "Hello, can you help me find a job?").await;
    let waiting = w.ok("careers.strangers", json!({})).await;
    assert_eq!(waiting.as_array().unwrap().len(), 1);
    let input = json!({"id":waiting[0]["id"]});
    let op = "careers.stranger_dismiss";
    absent(&other, op, &input).await;
    absent(&w.c, op, &json!({"id":"missing"})).await;
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        assert_eq!(w.at("run", level).call(op, input.clone()).await.unwrap_err().code, Code::Denied);
    }
    let flags =
        || w.one::<i64>("SELECT count(*) FROM careers_flags WHERE kind='unknown_sender' AND state='open'");
    assert_eq!(flags(), 1);
    assert_eq!(w.ok("careers.strangers", json!({})).await, waiting);
    let member =
        w.k.ctx(Actor::Person { device_id: "desk".into(), role: Role::Member }, w.c.workspace().ok());
    member.call(op, input).await.unwrap();
    assert_eq!(flags(), 0);
    assert_eq!(w.ok("careers.strangers", json!({})).await, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn interest_and_watches_require_a_local_candidate_role_and_employer() {
    let w = world().await;
    let other = other_desk(&w).await;
    let away = other
        .call("careers.candidate_create", json!({"name":"Ritu Das","phone":"+447700900172"}))
        .await
        .unwrap();
    let p = w.ready("Nila Roy", "+447700900173").await;
    let role = w.role("Product Manager", "Orbit Labs", "Bengaluru", 1).await;
    let company = w.ok("careers.role", json!({"id":role})).await["company_id"].clone();
    let watch = "careers.employer_watch";
    let interest = "careers.role_interested";
    let watching = |id: &Value, tier: i64| json!({"candidate_id":id,"company_id":company,"tier":tier});
    let interested = |id: &Value| json!({"candidate_id":id,"role_id":role});
    for desk in [&w.c, &other] {
        absent(desk, watch, &watching(&away["id"], 1)).await;
        absent(desk, interest, &interested(&away["id"])).await;
    }
    let local = json!(p.id);
    let ws = other.workspace().unwrap();
    // Even a local role cannot bring in another desk's company.
    let move_company = |to: &str| {
        w.c.write(|tx| {
            tx.execute(
                "UPDATE careers_companies SET workspace_id=? WHERE id=?",
                [to, company.as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap()
    };
    move_company(ws);
    absent(&w.c, interest, &interested(&local)).await;
    absent(&w.c, watch, &watching(&local, 1)).await;
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_opportunities"), 0);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_watches"), 0);
    move_company(w.c.workspace().unwrap());
    w.ok("careers.policy_save", json!({"text":"Check the candidate's preferences first."})).await;
    let agent = w.at("run_local", Autonomy::Autonomous);
    assert_eq!(agent.call(interest, interested(&local)).await.unwrap_err().code, Code::NotAllowedNow);
    agent.call("careers.policy", json!({})).await.unwrap();
    agent.call(watch, watching(&local, 1)).await.unwrap();
    let second = w.person("Ravi Sen", "+447700900175").await;
    assert_eq!(agent.call(interest, interested(&json!(second))).await.unwrap_err().code, Code::Denied);
    let o = w.ok(interest, interested(&local)).await;
    assert_eq!(o["tier"], 1);
    assert!(o["interested_at"].is_number());
    w.ok(watch, watching(&local, 2)).await;
    assert_eq!(w.one::<i64>("SELECT tier FROM careers_opportunities"), 2);

    // Neither a stale watch key nor an old opportunity can be updated from here.
    w.c.write(|tx| {
        tx.execute("UPDATE careers_watches SET workspace_id=?", [ws])?;
        tx.execute("UPDATE careers_opportunities SET workspace_id=?, interested_at=NULL", [ws])?;
        Ok(())
    })
    .unwrap();
    absent(&w.c, watch, &watching(&local, 3)).await;
    absent(&w.c, interest, &interested(&local)).await;
    assert_eq!(w.one::<i64>("SELECT tier FROM careers_watches"), 2);
    assert_eq!(w.one::<i64>("SELECT count(interested_at) FROM careers_opportunities"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inaccessible_record_has_the_same_error_as_a_missing_one_even_in_detail() {
    let w = world().await;
    let other = other_desk(&w).await;
    let p = w.ready("Reva Shah", "+447700900174").await;
    let o = w.chosen(&p, "Orbit Labs").await;
    let a = apply::pack(&w, &p, &o).await;
    let d = &a["pack"]["cv"]["document_id"];
    w.ok("careers.application_approve", json!({"id":a["id"],"fingerprint":a["fingerprint"]})).await;
    let slot = apply::slot(&w, 2, 6);
    apply::free(&w, &p, &[&slot]).await;
    let i = apply::booked(&w, &o, &slot, "msg_interview").await;
    w.c.write(|tx| {
        chausar_careers::flags::ask(
            tx,
            w.c.workspace()?,
            &p.id,
            ("preferences", "location"),
            "Where would you like to work?",
            &[],
            json!({}),
        )
    })
    .unwrap();
    let q = w.one::<String>("SELECT id FROM careers_questions WHERE key='location'");
    w.calm().await;
    let calls = [
        ("careers.application", json!({"id":a["id"]})),
        ("careers.application_approve", json!({"id":a["id"],"fingerprint":a["fingerprint"]})),
        ("careers.application_submit", json!({"id":a["id"],"fingerprint":a["fingerprint"]})),
        ("careers.application_report", json!({"id":a["id"]})),
        ("careers.application_settle", json!({"id":a["id"],"arrived":false})),
        ("careers.application_withdraw", json!({"id":a["id"],"why":"Changed plans"})),
        ("careers.document", json!({"id":d})),
        ("careers.document_file", json!({"id":d})),
        ("careers.document_approve", json!({"id":d,"fingerprint":"version"})),
        ("careers.opportunity", json!({"id":o})),
        ("careers.contact_find", json!({"opportunity_id":o})),
        ("careers.reply_read", json!({"opportunity_id":o,"intent":"interested"})),
        (
            "careers.approach_start",
            json!({
                "opportunity_id":o,"email":"ravi@orbitlabs.example",
                "emails":[{"subject":"Role","text":"I would like to discuss this role."}]
            }),
        ),
        (
            "careers.conflict_ask",
            json!({
                "opportunity_id":o,"their_words":"Bengaluru","words":"Pune",
                "their_message":{"thread_id":"employer","message_id":"one"},
                "heard":{"thread_id":"applicant","message_id":"two"}
            }),
        ),
        ("careers.shortlist_answer", json!({"opportunity_id":o,"answer":"accept"})),
        ("careers.application_prepare", json!({"opportunity_id":o,"cv_id":d})),
        ("careers.interview_propose", json!({"opportunity_id":o,"slots":[slot]})),
        ("careers.interview_confirm", json!({"id":i["id"]})),
        ("careers.interview_cancel", json!({"id":i["id"],"why":"Changed plans"})),
        ("careers.interview_prep_get", json!({"id":i["id"]})),
        ("careers.question_answer", json!({"id":q,"answer":"Bengaluru"})),
        ("careers.evidence_settle", json!({"id":p.led,"is_true":false})),
    ];
    // The record and its candidate are both on a different desk.
    same_as_missing(&other, &calls, &p.id).await;

    // Neither desk should see a record whose candidate belongs to the other.
    w.c.write(|tx| {
        tx.execute("UPDATE careers_candidates SET workspace_id=? WHERE id=?", [other.workspace()?, &p.id])?;
        Ok(())
    })
    .unwrap();
    same_as_missing(&other, &calls, &p.id).await;
    same_as_missing(&w.c, &calls, &p.id).await;

    // Leave the records in place without a candidate.
    w.c.write(|tx| {
        tx.execute("DELETE FROM careers_candidates WHERE id=?", [&p.id])?;
        Ok(())
    })
    .unwrap();
    same_as_missing(&w.c, &calls, &p.id).await;
}

async fn same_as_missing(desk: &Ctx, calls: &[(&str, Value)], candidate: &str) {
    for (op, input) in calls {
        let mut missing = input.clone();
        let key = if input.get("id").is_some() { "id" } else { "opportunity_id" };
        missing[key] = json!("missing");
        let e = desk.call(op, input.clone()).await.unwrap_err();
        let expected = desk.call(op, missing).await.unwrap_err();
        assert_eq!(e.code, Code::NotFound, "{op}: {e:?}");
        let error = json!(e).to_string();
        assert!(!error.contains(candidate), "{op}: {e:?}");
        assert_eq!(
            error.replace(input[key].as_str().unwrap(), "missing"),
            json!(expected).to_string(),
            "{op}"
        );
    }
}
