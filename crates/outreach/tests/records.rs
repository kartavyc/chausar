//! Consent, the do-not-contact list, and the copies among the business records.

mod common;
use chausar_kernel::machine::describe;
use chausar_kernel::testkit;
use chausar_kernel::{Code, DAY};
use chausar_outreach::limits::BreakerMachine;
use chausar_outreach::reply::ReplyMachine;
use chausar_outreach::sequence::{SequenceMachine, StepMachine};
use common::Desk;
use serde_json::{Value, json};

fn yes(address: &str, by: &str) -> Value {
    json!({ "address": address, "purpose": "newsletter", "granted": true, "evidence": { "source": "form:footer", "text": "Yes, send me the monthly letter.", "version": "2", "given_by": by } })
}

#[test]
fn lifecycles_are_sound() {
    for m in [
        describe::<SequenceMachine>(),
        describe::<StepMachine>(),
        describe::<BreakerMachine>(),
        describe::<ReplyMachine>(),
    ] {
        assert!(m.audit().is_empty(), "{}: {:?}", m.name, m.audit());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn agreement_is_for_one_thing_and_a_stop_outlasts_it() {
    let d = Desk::new().await;
    d.ok("consent.record", yes("asha@example.com", "person")).await;
    let ask = |address: &str, purpose: &str| json!({ "address": address, "purpose": purpose });
    assert_eq!(d.ok("consent.check", ask("Asha@example.com", "newsletter")).await["allowed"], true);
    assert_eq!(d.ok("consent.check", ask("asha@example.com", "marketing")).await["allowed"], false);
    d.k.clock().advance(DAY);
    d.ok("consent.record", json!({ "address": "asha+x@example.com", "purpose": "all", "granted": false, "evidence": { "source": "inbox:msg_1", "text": "stop" } })).await;
    assert_eq!(d.ok("consent.check", ask("asha@example.com", "newsletter")).await["allowed"], false);
    d.k.clock().advance(DAY);
    d.ok("consent.record", yes("asha@example.com", "other")).await;
    assert_eq!(
        d.ok("consent.check", ask("asha@example.com", "newsletter")).await["allowed"],
        false,
        "somebody else cannot undo it"
    );
    d.k.clock().advance(DAY);
    d.ok("consent.record", yes("asha@example.com", "person")).await;
    assert_eq!(d.ok("consent.check", ask("asha@example.com", "newsletter")).await["allowed"], true);
    let h = d.ok("consent.history", json!({ "address": "asha@example.com" })).await;
    assert_eq!(h.as_array().unwrap().len(), 4);
    // The same refusal in the same words is a new one, unless it is the very same message.
    let no = |source: &str| json!({ "address": "asha@example.com", "purpose": "newsletter", "granted": false, "evidence": { "source": source, "text": "no more" } });
    for (source, rows, allowed) in [("call", 5, false), ("inbox:msg_7", 7, false), ("inbox:msg_7", 8, true)] {
        d.k.clock().advance(DAY);
        d.ok("consent.record", no(source)).await;
        let h = d.ok("consent.history", json!({ "address": "asha@example.com" })).await;
        assert_eq!(h.as_array().unwrap().len(), rows, "{source}");
        assert_eq!(
            d.ok("consent.check", ask("asha@example.com", "newsletter")).await["allowed"],
            allowed,
            "{source}"
        );
        d.k.clock().advance(DAY);
        d.ok("consent.record", yes("asha@example.com", "person")).await;
        assert_eq!(d.ok("consent.check", ask("asha@example.com", "newsletter")).await["allowed"], true);
    }
    assert!(
        d.k.db().write(|tx| Ok(tx.execute("DELETE FROM consent_records", [])?)).is_err(),
        "never removed"
    );
    assert!(
        d.k.db().write(|tx| Ok(tx.execute("UPDATE consent_records SET granted=1", [])?)).is_err(),
        "never changed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn agreement_is_never_recorded_without_words_or_by_an_agent_alone() {
    let d = Desk::new().await;
    let mut i = yes("asha@example.com", "person");
    i["evidence"]["text"] = json!(" ");
    assert_eq!(d.err("consent.record", i).await.code, Code::InvalidInput);
    let mut i = yes("asha@example.com", "person");
    i["purpose"] = json!("all");
    assert_eq!(d.err("consent.record", i).await.code, Code::InvalidInput);
    let agent = testkit::agent(&d.k, "agt_1");
    assert_eq!(
        agent.call("consent.record", yes("asha@example.com", "person")).await.unwrap_err().code,
        Code::ApprovalRequired
    );
    agent
        .call("consent.record", json!({ "address": "asha@example.com", "purpose": "newsletter", "granted": false, "evidence": { "source": "call" } }))
        .await
        .expect("a stop is taken from anyone, at once");
}

#[tokio::test(flavor = "multi_thread")]
async fn do_not_contact_covers_what_it_says_and_survives_a_round_trip() {
    let d = Desk::new().await;
    let csv = "email,reason\nasha@example.com,Asked\n@quiet.example,Whole company\nplain.example\n+44 20 7946 0958\nnot an address\n=cmd|' /C calc'!A0\n";
    let r = d.ok("suppression.import", json!({ "text": csv })).await;
    assert_eq!((r["added"].as_u64(), r["unreadable"].as_array().unwrap().len()), (Some(4), 2), "{r:#}");
    let hit = |v: &Value| {
        v.as_array().unwrap().iter().map(|x| x["suppressed"].as_bool().unwrap()).collect::<Vec<_>>()
    };
    let all = [
        "ASHA+1@example.com",
        "x@eu.quiet.example",
        "x@plain.example",
        "x@mail.plain.example",
        "0044 20 79460958",
        "ravi@example.com",
        "nonsense",
    ];
    let v = d.ok("suppression.check", json!({ "addresses": all })).await;
    assert_eq!(
        hit(&v),
        [true, true, true, false, true, false, true],
        "an address nobody can read counts as listed"
    );
    let out = d.ok("suppression.export", json!({})).await;
    let other = Desk::new().await;
    let r = other.ok("suppression.import", json!({ "text": out["csv"] })).await;
    assert_eq!(
        (r["added"].as_u64(), r["unreadable"].as_array().unwrap().len()),
        (Some(4), 0),
        "{out:#} {r:#}"
    );
    assert_eq!(hit(&other.ok("suppression.check", json!({ "addresses": all })).await), hit(&v));
    d.ok("suppression.remove", json!({ "value": "asha@example.com", "reason": "She wrote to us" })).await;
    assert_eq!(hit(&d.ok("suppression.check", json!({ "addresses": ["asha@example.com"] })).await), [false]);
    assert_eq!(
        d.ok("suppression.list", json!({ "removed": true })).await["total"],
        4,
        "the entry stays on record"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sequences_and_consent_appear_on_the_customer_and_outlive_it() {
    let d = Desk::new().await;
    let customer =
        d.ok("objects.create", json!({ "type": "customer", "fields": { "name": "Asha Rao" } })).await["id"]
            .clone();
    let about = json!({ "type": "customer", "id": customer });
    let mut plan = d.plan("asha@example.com");
    plan["about"] = about.clone();
    plan["from"] = json!({ "connection_id": "con_mail" });
    let id = d.ok("outreach.start", plan).await["id"].as_str().unwrap().to_string();
    let mut i = yes("asha@example.com", "person");
    i["about"] = about.clone();
    d.ok("consent.record", i).await;
    let count =
        |t: &str, more: &str| d.sql::<i64>(&format!("SELECT count(*) FROM objects WHERE type='{t}' {more}"));
    testkit::eventually("both copies", || {
        count("sequence", "AND state='needs_approval'") == 1 && count("consent", "") == 1
    })
    .await;
    d.ok("outreach.stop", json!({ "id": id })).await;
    testkit::eventually("the copy to follow", || count("sequence", "AND state='stopped'") == 1).await;
    assert_eq!(
        d.sql::<i64>("SELECT count(*) FROM jobs WHERE kind LIKE 'outreach.project%' AND state='failed'"),
        0
    );
    let h = d.ok("consent.history", json!({ "about": about })).await;
    assert_eq!(h.as_array().unwrap().len(), 1);
}
