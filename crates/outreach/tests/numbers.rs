//! A number is one person however it is written. Someone forgotten, or who said stop, is never
//! reached by another spelling of it, with or without the country code, at any autonomy level,
//! and not from a sequence approved before. Where the country cannot be known, a number saved
//! without one holds every full number that ends in it.

mod common;
use chausar_kernel::{Actor, Autonomy, Code, Reach};
use common::Desk;
use serde_json::{Value, json};

const NAME: &str = "Meher Quartermaine";
const MAIL: &str = "meher.q@studio.example";
/// Written at home, and every way the same number reaches us.
const AT_HOME: &str = "98000 00001";
const SPELLINGS: &[&str] = &[
    "+91 98000 00001",
    "+919800000001",
    "0091-9800000001",
    "098000 00001",
    "98000 00001",
    "9800000001",
    "919800000001",
    "tel:+91-98000-00001",
    "+९१ ९८००० ००००१",
];
/// Other numbers that share some of the digits.
const OTHERS: &[&str] =
    &["+91 98000 00002", "+91 98001 00001", "+91 88000 00001", "+91 98000 0001", "+91 99800 00001"];
const CHANNELS: &[&str] = &["whatsapp", "sms"];

fn spellings() -> Vec<&'static str> {
    SPELLINGS.to_vec()
}
fn codes(v: &Value) -> Vec<String> {
    v["blocks"].as_array().unwrap().iter().map(|b| b["code"].as_str().unwrap().to_string()).collect()
}
async fn person(d: &Desk, phone: &str) -> String {
    let p = d
        .ok(
            "objects.create",
            json!({ "type": "person", "fields": { "name": NAME, "phone": phone, "email": MAIL } }),
        )
        .await;
    p["id"].as_str().unwrap().to_string()
}
async fn in_country(d: &Desk, tz: &str) {
    d.ok("workspaces.update", json!({ "id": d.ws, "timezone": tz })).await;
}
fn plan(to: &str, channel: &str, about: &str) -> Value {
    json!({
        "recipient": { "name": NAME, "address": to, "channel": channel }, "purpose": "outreach",
        "about": { "type": "person", "id": about }, "from": { "connection_id": "con_wa" },
        "steps": [{ "text": "Hello Meher, your garden plans are ready." }]
    })
}
/// They said yes to a first message, so a sequence to them can be started.
async fn agree(d: &Desk, to: &str) {
    d.ok("consent.record", json!({ "address": to, "channel": "whatsapp", "purpose": "outreach", "granted": true, "evidence": { "source": "form:footer", "text": "Yes please", "given_by": "person" } })).await;
}
/// No way of writing the number reaches them: asked, started, and sent by anyone at any level.
async fn nobody_reaches(d: &Desk, numbers: &[&str], when: &str) {
    d.ok("permissions.save", json!({ "policy": { "title": "Let anyone send", "rule": "allow", "scope": { "effects": ["send"] } } })).await;
    let mut who = vec![("owner".to_string(), d.owner.clone())];
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let reach = Reach { autonomy: level, agents: vec![], tools: None, author: None };
        let actor = Actor::Workflow {
            workflow_id: "wfl_1".into(),
            run_id: "run_1".into(),
            step: None,
            reach: Some(reach),
        };
        who.push((format!("{level:?}"), d.k.ctx(actor, Some(&d.ws))));
    }
    for channel in CHANNELS {
        for to in numbers {
            for purpose in ["reply", "outreach", "newsletter", "payment_reminder", "direct"] {
                let ask = json!({ "channel": channel, "to": to, "text": "Hello, your order is ready.", "purpose": purpose });
                let v = d.ok("outreach.preflight", ask).await;
                assert_eq!(v["ok"], false, "{when}: {channel} {to} for {purpose}: {v:#}");
                assert!(codes(&v).contains(&"suppressed".to_string()), "{when}: {channel} {to}: {v:#}");
            }
            let c = d.ok("suppression.check", json!({ "addresses": [to], "channel": channel })).await;
            assert_eq!(c[0]["suppressed"], true, "{when}: {channel} {to}");
            for (level, ctx) in &who {
                let e = ctx.call("outreach.start", plan(to, channel, "per_other")).await;
                assert!(e.is_err(), "{when}: {level} started a sequence to {to}");
                let sent = ctx
                    .call("inbox.send", json!({ "to": to, "channel": channel, "text": "Hello.", "purpose": "reply", "key": format!("{when}:{level}:{channel}:{to}") }))
                    .await;
                assert!(sent.is_err(), "{when}: {level} sent to {channel} {to}");
            }
        }
    }
    assert!(d.inbox.left().is_empty(), "{when}: something went out: {:?}", d.inbox.left().len());
}
/// Numbers that only share some digits are still reachable.
async fn others_reachable(d: &Desk, numbers: &[&str]) {
    for to in numbers {
        let v = d.ok("suppression.check", json!({ "addresses": [to] })).await;
        assert_eq!(v[0]["suppressed"], false, "{to} is somebody else: {v:#}");
        let v = d
            .ok("outreach.preflight", json!({ "channel": "whatsapp", "to": to, "text": "Hello, your order is ready.", "purpose": "outreach" }))
            .await;
        assert!(!codes(&v).contains(&"suppressed".to_string()), "{to}: {v:#}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forgotten_number_saved_without_its_country_is_covered_in_the_workspace_country() {
    let d = Desk::new().await;
    assert!(d.ok("outreach.limits_save", json!({})).await["calling_code"].is_null(), "no override is set");
    let id = person(&d, AT_HOME).await;
    // A sequence approved while they could still be written to.
    agree(&d, "+91 98000 00001").await;
    let s = d.ok("outreach.start", plan("+91 98000 00001", "whatsapp", "per_other")).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    d.approve(&s, 1).await;
    d.ok("privacy.forget", json!({ "subject": id })).await;
    let all = spellings();
    nobody_reaches(&d, &all, "forgotten").await;
    others_reachable(&d, OTHERS).await;
    assert_eq!(d.err("outreach.get", json!({ "id": s })).await.code, Code::NotFound, "it goes with them");
    d.settle_down().await;
    assert!(d.inbox.left().is_empty(), "the sequence approved before does not go");
    // A year on, and after a restart.
    d.k.clock().advance(400 * chausar_kernel::DAY);
    let d = d.restart().await;
    nobody_reaches(&d, &all, "after a restart").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forgotten_number_saved_with_its_country_is_covered_when_written_without_it() {
    let d = Desk::new().await;
    let id = person(&d, "+919800000001").await;
    d.ok("privacy.forget", json!({ "subject": id })).await;
    nobody_reaches(&d, &spellings(), "forgotten with the code").await;
    others_reachable(&d, OTHERS).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_number_that_said_stop_is_covered_whichever_way_round() {
    for (saved, tried) in [(AT_HOME, spellings()), ("+919800000001", spellings())] {
        let d = Desk::new().await;
        agree(&d, "+91 98000 00001").await;
        let s = d.ok("outreach.start", plan("+91 98000 00001", "whatsapp", "per_other")).await["id"]
            .as_str()
            .unwrap()
            .to_string();
        d.approve(&s, 1).await;
        let r = d.ok("suppression.add", json!({ "value": saved, "reason": "Said stop" })).await;
        assert_eq!(r["stopped"], 1, "the approved sequence stops: {r:#}");
        nobody_reaches(&d, &tried, &format!("stop saved as {saved}")).await;
        others_reachable(&d, OTHERS).await;
        d.to_next(&s).await;
        d.settle_down().await;
        assert!(d.inbox.left().is_empty());
        // The owner can take them off again; that is allowed for a stop, never for a forgotten person.
        d.ok(
            "suppression.remove",
            json!({ "value": "098000 00001", "reason": "They asked us to write again" }),
        )
        .await;
        let v = d.ok("suppression.check", json!({ "addresses": ["+919800000001"] })).await;
        assert_eq!(v[0]["suppressed"], false);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn where_the_country_is_unknown_a_bare_number_holds_every_full_number_that_ends_in_it() {
    let d = Desk::new().await;
    in_country(&d, "UTC").await;
    let id = person(&d, AT_HOME).await;
    // Approved while nobody had asked: it is to a full number that ends in the same digits.
    agree(&d, "+44 98000 00001").await;
    let s = d.ok("outreach.start", plan("+44 98000 00001", "whatsapp", "per_other")).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    d.approve(&s, 1).await;
    d.ok("privacy.forget", json!({ "subject": id })).await;
    let full = ["+91 98000 00001", "+919800000001", "0091-9800000001", "+44 98000 00001", "+1 98000 00001"];
    nobody_reaches(&d, &full, "country unknown").await;
    others_reachable(&d, OTHERS).await;
    d.to_next(&s).await;
    d.settle_down().await;
    assert!(d.inbox.left().is_empty(), "held, not sent");
    // It is held with the reason showing, and no yes can be given to it.
    let held = d.get(&s).await;
    assert_ne!(held["steps"][0]["state"], "sent");
    assert_eq!(held["steps"][0]["checks"]["blocks"][0]["code"], "suppressed", "{held:#}");
    let fp = held["steps"][0]["fingerprint"].clone();
    let no = d.err("outreach.approve", json!({ "id": s, "step": "1", "fingerprint": fp })).await;
    assert_eq!(no.code, Code::Denied);
    let d = d.restart().await;
    nobody_reaches(&d, &full, "country unknown, after a restart").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn where_the_country_is_unknown_a_bare_number_that_said_stop_holds_the_same() {
    let d = Desk::new().await;
    in_country(&d, "UTC").await;
    agree(&d, "+44 98000 00001").await;
    let s = d.ok("outreach.start", plan("+44 98000 00001", "whatsapp", "per_other")).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    d.approve(&s, 1).await;
    let r = d.ok("suppression.add", json!({ "value": "098000 00001", "reason": "Said stop" })).await;
    assert_eq!(r["stopped"], 1, "{r:#}");
    nobody_reaches(&d, &["+91 98000 00001", "+44 98000 00001", "0091-9800000001"], "stop, country unknown")
        .await;
    others_reachable(&d, OTHERS).await;
    // A bare number is still refused as somewhere to send, since nobody knows whose it is.
    let e = d.err("outreach.start", plan(AT_HOME, "whatsapp", "per_other")).await;
    assert_eq!(e.code, Code::InvalidInput);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owners_own_country_overrides_the_workspace() {
    let d = Desk::new().await; // India by its time zone
    d.ok("outreach.limits_save", json!({ "calling_code": "44" })).await;
    let id = person(&d, "07912 345678").await;
    d.ok("privacy.forget", json!({ "subject": id })).await;
    let v = d
        .ok("suppression.check", json!({ "addresses": ["+447912345678", "07912 345678", "+917912345678"] }))
        .await;
    let on: Vec<bool> = v.as_array().unwrap().iter().map(|x| x["suppressed"].as_bool().unwrap()).collect();
    assert_eq!(on, [true, true, false], "{v:#}");
}

#[tokio::test]
async fn linked_replies_respect_both_phone_and_earlier_linked_device_stops() {
    let d = Desk::new().await;
    let to = "+12025550102";
    d.ok("suppression.add", json!({"value":to,"reason":"Asked us to stop"})).await;
    let input = json!({"channel":"whatsapp_device","to":to,"purpose":"reply","text":"Your order is ready."});
    assert!(codes(&d.ok("outreach.preflight", input.clone()).await).contains(&"suppressed".to_owned()));
    d.k.db().write(|tx| {
        tx.execute("UPDATE outreach_suppressions SET match_key='whatsapp_device:+12025550102' WHERE workspace_id=? AND match_key=?", [d.ws.as_str(), to])?;
        Ok(())
    }).unwrap();
    assert!(codes(&d.ok("outreach.preflight", input).await).contains(&"suppressed".to_owned()));
    d.k.shutdown().await;
}
