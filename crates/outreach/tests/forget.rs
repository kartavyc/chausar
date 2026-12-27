//! Someone asks to be forgotten. They are never written to again, however the address is written and
//! whatever the message is for; nothing of them is left here; and nobody else is affected.

mod common;
use chausar_kernel::rusqlite::types::ValueRef;
use chausar_kernel::{Code, testkit};
use common::{Desk, Mode};
use serde_json::{Value, json};

const NAME: &str = "Riya Quartermaine";
const PHONE: &str = "+919812398123";
const MAIL: &str = "riya.q@gmail.com";
/// Ways people write the same number and the same mailbox.
const WAYS: &[(&str, &str)] = &[
    ("whatsapp", "+919812398123"),
    ("whatsapp", "+91 98123 98123"),
    ("whatsapp", "0091 98123-98123"),
    ("whatsapp", "919812398123"),
    ("whatsapp", "98123 98123"),
    ("whatsapp", "09812398123"),
    ("whatsapp", "+९१ ९८१२३ ९८१२३"),
    ("sms", "tel:+91-98123-98123"),
    ("gmail", "riya.q@gmail.com"),
    ("gmail", "RIYAQ@GMail.com"),
    ("gmail", "r.i.y.a.q+news@googlemail.com"),
    ("gmail", "Riya Quartermaine <riya.q@gmail.com>"),
];
const PURPOSES: &[&str] = &[
    "reply",
    "follow_up",
    "service",
    "payment_reminder",
    "delivery",
    "appointment",
    "support",
    "direct",
    "outreach",
    "sales",
    "partnership",
    "marketing",
    "newsletter",
    "something_new",
];

async fn desk() -> Desk {
    let d = Desk::new().await;
    // Numbers typed without a country are Indian here, as they are when a message is sent.
    d.ok("outreach.limits_save", json!({ "calling_code": "91" })).await;
    d
}
async fn person(d: &Desk, name: &str, phone: &str, mail: &str) -> String {
    let p = d
        .ok(
            "objects.create",
            json!({ "type": "person", "fields": { "name": name, "phone": phone, "email": mail } }),
        )
        .await;
    p["id"].as_str().unwrap().to_string()
}
fn plan(to: &str, channel: &str, about: &str, text: &str) -> Value {
    json!({
        "recipient": { "name": NAME, "address": to, "channel": channel }, "purpose": "outreach", "about": { "type": "person", "id": about },
        "from": { "connection_id": if channel == "gmail" { "con_mail" } else { "con_wa" } },
        "steps": [{ "subject": if channel == "gmail" { json!("Your garden plans") } else { Value::Null }, "text": text }, { "after_days": 2, "text": "Did you have a moment to look at this?" }]
    })
}
fn codes(v: &Value) -> Vec<String> {
    v["blocks"].as_array().unwrap().iter().map(|b| b["code"].as_str().unwrap().to_string()).collect()
}
async fn forget(d: &Desk, subject: &str) -> Value {
    d.ok("privacy.forget", json!({ "subject": subject })).await
}
/// Every text in every table of ours, with where it stands.
fn everything(d: &Desk) -> Vec<(String, String)> {
    d.k.db()
        .read(|c| {
            let mut q = c.prepare("SELECT name FROM sqlite_master WHERE type='table' AND (name LIKE 'outreach_%' OR name='consent_records')")?;
            let tables: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            assert!(tables.len() >= 12, "{tables:?}");
            let mut out = vec![];
            for t in tables {
                let mut q = c.prepare(&format!("SELECT * FROM {t}"))?;
                let names: Vec<String> = q.column_names().map(|n| n.to_string()).collect();
                let mut rows = q.query([])?;
                while let Some(r) = rows.next()? {
                    for (i, n) in names.iter().enumerate() {
                        if let ValueRef::Text(x) = r.get_ref(i)? {
                            out.push((format!("{t}.{n}"), String::from_utf8_lossy(x).into_owned()));
                        }
                    }
                }
            }
            Ok(out)
        })
        .unwrap()
}
fn left(d: &Desk, values: &[&str]) -> Vec<(String, String)> {
    let low: Vec<String> = values.iter().map(|v| v.to_lowercase()).collect();
    everything(d).into_iter().filter(|(_, t)| low.iter().any(|v| t.to_lowercase().contains(v))).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forgotten_person_cannot_be_reached_however_they_are_written() {
    let d = desk().await;
    let id = person(&d, NAME, PHONE, MAIL).await;
    let yes = |address: &str, channel: &str| json!({ "address": address, "channel": channel, "purpose": "newsletter", "granted": true, "evidence": { "source": "form:footer", "text": "Yes please", "given_by": "person" } });
    d.ok("consent.record", yes(PHONE, "whatsapp")).await;
    d.ok("consent.record", yes(MAIL, "email")).await;
    let ask = |channel: &str, to: &str, purpose: &str| json!({ "channel": channel, "to": to, "text": "Hello, your order is ready.", "purpose": purpose });
    let before = d.ok("outreach.preflight", ask("gmail", MAIL, "newsletter")).await;
    assert_eq!(before["ok"], true, "she could be written to until now: {before:#}");
    // She wrote a moment ago, so even an answer would have been fine.
    d.inbox.receive(&d.k, PHONE, None, "Is my order ready?", json!({}));
    d.inbox.receive(&d.k, MAIL, None, "Is my order ready?", json!({}));
    d.settle_down().await;
    for (channel, to) in [("whatsapp", PHONE), ("gmail", MAIL)] {
        assert_eq!(d.ok("outreach.preflight", ask(channel, to, "reply")).await["ok"], true);
    }

    forget(&d, &id).await;

    let check = async |when: &str| {
        for (channel, to) in WAYS {
            for purpose in PURPOSES {
                let v = d.ok("outreach.preflight", ask(channel, to, purpose)).await;
                assert_eq!(v["ok"], false, "{when}: {to} for {purpose}: {v:#}");
                assert!(codes(&v).contains(&"suppressed".to_string()), "{when}: {to} for {purpose}: {v:#}");
            }
            let v = d.ok("suppression.check", json!({ "addresses": [to], "channel": channel })).await;
            assert_eq!((&v[0]["suppressed"], &v[0]["entry"]), (&json!(true), &Value::Null), "{when}: {to}");
        }
        for (channel, to) in [("whatsapp", "+91 98123 98123"), ("gmail", "Riya.Q@gmail.com")] {
            assert_eq!(
                d.err("outreach.start", plan(to, channel, "per_new", "Hello.")).await.code,
                Code::Denied,
                "{when}"
            );
            let sent = d.err("inbox.send", json!({ "to": to, "channel": channel, "text": "Hello.", "purpose": "reply", "key": format!("{when}:{to}") })).await;
            assert_eq!(sent.code, Code::Denied, "{when}");
        }
    };
    check("at once").await;
    // Brought back by hand, from a file, and on somebody else's do-not-contact list.
    let fields = json!({ "name": NAME, "phone": PHONE, "email": MAIL });
    let _ = d.owner.call("objects.create", json!({ "type": "customer", "fields": fields })).await;
    let _ = d
        .owner
        .call(
            "objects.import",
            json!({ "type": "person", "csv": format!("name,phone,email\n{NAME},{PHONE},{MAIL}\n") }),
        )
        .await;
    let r = d
        .ok("suppression.import", json!({ "text": format!("{PHONE}\n{MAIL}\nkabir@studio.example\n") }))
        .await;
    assert_eq!((&r["added"], &r["already"]), (&json!(1), &json!(2)));
    check("after an import").await;
    // She writes again. Her words can be read, and still nobody writes back.
    d.inbox.receive(&d.k, PHONE, None, "Hello, it is me again.", json!({}));
    d.settle_down().await;
    check("after she wrote").await;
    d.k.clock().advance(400 * chausar_kernel::DAY);
    check("a year later").await;
    let d = d.restart().await;
    let v = d.ok("outreach.preflight", ask("whatsapp", PHONE, "reply")).await;
    assert!(codes(&v).contains(&"suppressed".to_string()), "after a restart: {v:#}");
    assert!(d.inbox.left().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_of_them_is_left_and_what_was_under_way_stops() {
    let d = desk().await;
    let id = person(&d, NAME, PHONE, MAIL).await;
    let secret = "My mother is in hospital, so I will pay on Friday.";
    // One sequence sent and answered, one approved and waiting, one about her to an employer.
    let one = d.ok("outreach.start", plan(MAIL, "gmail", &id, "Hello Riya, I saw your garden plans.")).await;
    let one = one["id"].as_str().unwrap().to_string();
    let sent = d.send_next(&one, 1).await;
    d.inbox.receive(
        &d.k,
        MAIL,
        sent["thread_id"].as_str(),
        secret,
        json!({ "subject": "Re: my hospital visit" }),
    );
    d.until("her answer", |v| v["state"] == "replied", &one).await;
    let mut two = plan(PHONE, "whatsapp", &id, "Hello Riya, about your garden.");
    two["purpose"] = json!("follow_up");
    two["basis"] = json!({ "type": "person", "id": id });
    let two = d.ok("outreach.start", two).await["id"].as_str().unwrap().to_string();
    d.approve(&two, 1).await;
    let mut three = plan("jobs@employer.example", "gmail", &id, "I know someone who would suit you.");
    three["recipient"]["name"] = json!("Employer");
    let three = d.ok("outreach.start", three).await["id"].as_str().unwrap().to_string();
    d.ok("consent.record", json!({ "address": PHONE, "about": { "type": "person", "id": id }, "purpose": "newsletter", "granted": true, "evidence": { "source": "call with Riya Quartermaine", "text": "Riya said: yes, send it", "given_by": "person" } })).await;
    d.ok(
        "suppression.add",
        json!({ "value": "other@example.com", "reason": format!("Asked through {NAME}") }),
    )
    .await;
    d.ok(
        "outreach.exclusions_save",
        json!({ "about": { "type": "person", "id": id }, "domains": ["heremployer.example"] }),
    )
    .await;
    d.ok("outreach.hold_all", json!({ "reason": format!("{NAME} complained") })).await;
    d.settle_down().await;
    let copies = "SELECT count(*) FROM objects WHERE type IN ('sequence','consent')";
    assert_eq!(d.sql::<i64>(copies), 4, "three sequences and one consent are shown among the records");

    let preview = d.ok("privacy.forget_preview", json!({ "subject": id })).await;
    assert_eq!(preview["copies"].as_array().unwrap().len(), 4, "{preview:#}");
    // Her answer is not read here: this desk has no agents, so that one job had failed already.
    let stuck = "SELECT count(*) FROM jobs WHERE kind LIKE 'outreach.%' AND state NOT IN ('done','cancelled')
                 AND NOT (kind='outreach.read_reply' AND error LIKE '%agents.ask%')";
    let r = forget(&d, &id).await;
    let words = r["kept"].to_string();
    assert!(words.contains("How many messages you sent") && words.contains("agreed or refused"), "{words}");
    assert!(words.contains("Another address you wrote to about them"), "the employer is not her: {words}");

    let hers =
        [NAME, "Riya", "quartermaine", "98123", "riya.q", "hospital", "heremployer", "garden", id.as_str()];
    assert_eq!(left(&d, &hers), vec![]);
    let log: String = d.sql("SELECT coalesce(group_concat(topic||'.'||kind||' '||data),'') FROM events WHERE topic<>'inbox' AND (data LIKE '%hospital%' OR data LIKE '%iya%' OR data LIKE '%98123%')");
    assert_eq!(log, "", "nor in what was announced");
    assert_eq!(d.sql::<i64>(copies), 0);
    for s in [&one, &two, &three] {
        assert_eq!(d.err("outreach.get", json!({ "id": s })).await.code, Code::NotFound);
    }
    // Timers, copies and readers that were already in line find nothing and do nothing.
    d.ok("outreach.switch_on", json!({ "reason": "Looked at" })).await;
    d.k.clock().advance(10 * chausar_kernel::DAY);
    d.settle_down().await;
    assert_eq!(d.inbox.left().len(), 1, "only what had gone before");
    assert_eq!(d.sql::<i64>(copies), 0, "no copy comes back");
    assert_eq!(left(&d, &hers), vec![]);
    assert_eq!(d.sql::<i64>(stuck), 0, "nothing waits or fails because they are gone");
    let health = d.ok("outreach.health", json!({})).await;
    assert_eq!(health["sequences"], json!({}));
    // The employer may still be written to about somebody else.
    let mut again = plan("jobs@employer.example", "gmail", "per_other", "I know someone else.");
    again["recipient"]["name"] = json!("Employer");
    d.ok("outreach.start", again).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_on_its_way_while_they_are_forgotten_leaves_no_trace() {
    let d = desk().await;
    let id = person(&d, NAME, PHONE, MAIL).await;
    let s =
        d.ok("outreach.start", plan(MAIL, "gmail", &id, "Hello.")).await["id"].as_str().unwrap().to_string();
    d.inbox.mode(Mode::Hangs);
    d.approve(&s, 1).await;
    d.to_next(&s).await;
    for _ in 0..5 {
        d.settle_down().await;
        if d.get(&s).await["steps"][0]["state"] == "sending" {
            break;
        }
        d.to_next(&s).await;
    }
    assert_eq!(d.get(&s).await["steps"][0]["state"], "sending");
    forget(&d, &id).await;
    let d = d.restart().await;
    d.inbox.mode(Mode::Works);
    d.k.clock().advance(10 * chausar_kernel::DAY);
    d.settle_down().await;
    assert_eq!(d.inbox.left().len(), 1, "it is not sent again");
    assert_eq!(left(&d, &[NAME, "riya", "98123"]), vec![]);
}

#[tokio::test(flavor = "multi_thread")]
async fn everybody_else_is_left_alone() {
    let d = desk().await;
    let id = person(&d, NAME, PHONE, MAIL).await;
    let asha = person(&d, "Asha Rao", "+447912345678", "asha@studio.example").await;
    let dev = person(&d, "Dev Patel", "+449812398123", "dev@studio.example").await;
    let to = |name: &str, address: &str, about: &str, text: &str| {
        let mut p = plan(address, "gmail", about, text);
        p["recipient"]["name"] = json!(name);
        p
    };
    let fine = to("Asha Rao", "asha@studio.example", &asha, "Hello Asha, your plans are ready.");
    let fine = d.ok("outreach.start", fine).await;
    let fine = fine["id"].as_str().unwrap().to_string();
    let text = "Hello Dev, Riya Quartermaine gave me your name.";
    let names_her = d.ok("outreach.start", to("Dev Patel", "dev@studio.example", &dev, text)).await;
    let names_her = names_her["id"].as_str().unwrap().to_string();
    d.approve(&fine, 1).await;
    d.approve(&names_her, 1).await;
    for (a, about) in [("+449812398123", &dev), ("asha@studio.example", &asha)] {
        d.ok("consent.record", json!({ "address": a, "about": { "type": "person", "id": about }, "purpose": "newsletter", "granted": false, "evidence": { "source": "call", "text": "No newsletter" } })).await;
    }
    d.ok("suppression.add", json!({ "value": "alice", "channel": "slack", "reason": "Asked" })).await;
    let rule = |name: &str, words: Value, pattern: Value| json!({ "name": name, "action": "block", "code": "house_rule", "words": words, "pattern": pattern, "message": format!("Do not mention {NAME}") });
    d.ok("outreach.rule_save", rule("Names", json!([NAME, "discount code"]), Value::Null)).await;
    d.ok("outreach.rule_save", rule("Only her", json!([]), json!(NAME))).await;
    d.settle_down().await;

    forget(&d, &id).await;

    // The same last ten digits in another country, and other chat accounts, are other people.
    let v = d
        .ok(
            "suppression.check",
            json!({ "addresses": ["+449812398123", "asha@studio.example", "riya@gmail.com"] }),
        )
        .await;
    assert!(v.as_array().unwrap().iter().all(|x| x["suppressed"] == false), "{v:#}");
    let slack = async |who: &str| {
        d.ok("suppression.check", json!({ "addresses": [who], "channel": "slack" })).await[0]["suppressed"]
            .clone()
    };
    assert_eq!((slack("alice").await, slack("bob").await), (json!(true), json!(false)));
    assert_eq!(
        d.ok("consent.history", json!({ "address": "+449812398123" })).await.as_array().unwrap().len(),
        1
    );
    // A rule keeps its other words, and one that was only about her is gone: cleared in place, its
    // pattern would match nearly everything.
    let rules = d.ok("outreach.rules", json!({})).await["rules"].clone();
    assert_eq!(
        (rules.as_array().unwrap().len(), &rules[0]["words"]),
        (1, &json!(["discount code"])),
        "{rules:#}"
    );
    assert!(!rules.to_string().contains("iya"));

    // Asha's message goes as approved. The one that named her waits for new words and a new yes.
    let s = d.get(&names_her).await;
    assert_eq!((&s["state"], &s["steps"][0]["state"]), (&json!("attention"), &json!("draft")), "{s:#}");
    assert_eq!(s["steps"][0]["text"], "Hello Dev, [forgotten] gave me your name.");
    let no = d
        .err(
            "outreach.approve",
            json!({ "id": names_her, "step": "1", "fingerprint": s["steps"][0]["fingerprint"] }),
        )
        .await;
    assert!(no.message.contains("has not been filled in"), "{no:?}");
    d.to_next(&fine).await;
    for _ in 0..4 {
        d.settle_down().await;
        d.to_next(&fine).await;
    }
    d.sent(&fine, 1).await;
    d.ok(
        "outreach.revise",
        json!({ "id": names_her, "step": "1", "text": "Hello Dev, your plans are ready." }),
    )
    .await;
    d.send_next(&names_her, 1).await;
    let to: Vec<String> = d.inbox.left().into_iter().map(|m| m.to).collect();
    assert_eq!(to.len(), 2, "{to:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_firm_links_make_an_address_theirs() {
    let d = desk().await;
    let id = person(&d, NAME, PHONE, MAIL).await;
    let no = |address: &str, channel: Value, about: &str| json!({ "address": address, "channel": channel, "about": { "type": "person", "id": about }, "purpose": "newsletter", "granted": false, "evidence": { "source": "call", "text": "No" } });
    // Her own chat account, an account she shares with a colleague, and her father's address.
    d.ok("consent.record", no("702", json!("telegram"), &id)).await;
    d.ok("consent.record", no("900", json!("telegram"), &id)).await;
    d.ok("consent.record", no("900", json!("telegram"), "per_colleague")).await;
    d.ok("consent.record", no("father@studio.example", Value::Null, &id)).await;
    let found = d.ok("privacy.forget_preview", json!({ "subject": id })).await["addresses"].to_string();
    assert!(found.contains("telegram:702") && !found.contains("900") && !found.contains("father"), "{found}");
    let r = forget(&d, &id).await;
    assert!(r["kept"].to_string().contains("an address that is not on their record"), "{r:#}");
    let on = async |who: &str| {
        d.ok("suppression.check", json!({ "addresses": [who], "channel": "telegram" })).await[0]["suppressed"]
            .clone()
    };
    assert_eq!((on("702").await, on("900").await), (json!(true), json!(false)));
    let h = d.ok("consent.history", json!({ "address": "father@studio.example" })).await;
    assert_eq!(
        (h.as_array().unwrap().len(), &h[0]["about"], &h[0]["granted"]),
        (1, &Value::Null, &json!(false)),
        "his no still counts: {h:#}"
    );
    // Without a record, an address is enough to ask for.
    forget(&d, "father@studio.example").await;
    assert_eq!(left(&d, &["father"]), vec![]);
}

#[tokio::test(flavor = "multi_thread")]
async fn being_forgotten_cannot_be_undone_or_worked_around() {
    let d = desk().await;
    let id = person(&d, NAME, PHONE, MAIL).await;
    d.ok("suppression.add", json!({ "value": PHONE, "reason": "Asked" })).await;
    forget(&d, &id).await;
    let page = d.ok("suppression.list", json!({})).await;
    assert_eq!((&page["total"], &page["forgotten"]), (&json!(0), &json!(2)));
    assert!(!d.ok("suppression.export", json!({})).await["csv"].as_str().unwrap().contains("98123"));
    let off = json!({ "value": "098123 98123", "reason": "She came back" });
    let e = d.err("suppression.remove", off.clone()).await;
    assert!(e.message.contains("asked to be forgotten"), "{e:?}");
    assert!(testkit::agent(&d.k, "agt_1").call("suppression.remove", off).await.is_err());
    let added = d.ok("suppression.add", json!({ "value": PHONE, "reason": "Riya again" })).await;
    assert_eq!((&added["entry"], &added["already"]), (&Value::Null, &json!(true)));
    let say = |granted: bool| json!({ "address": PHONE, "channel": "whatsapp", "purpose": "newsletter", "granted": granted, "evidence": { "source": "call", "text": "Riya said so", "given_by": "person" } });
    assert!(d.owner.call("consent.record", say(true)).await.is_err());
    d.ok("consent.record", say(false)).await;
    d.inbox.receive(&d.k, PHONE, None, "STOP", json!({}));
    d.settle_down().await;
    let kept = left(&d, &["riya", "98123"]);
    assert!(
        kept.iter().all(|(at, _)| at.starts_with("outreach_replies.")),
        "only the new message itself: {kept:?}"
    );

    // A list that cannot be read stops everything, for everyone.
    d.k.db()
        .write(|tx| Ok(tx.execute_batch("ALTER TABLE forgotten_addresses RENAME TO elsewhere")?))
        .unwrap();
    for to in ["asha@studio.example", "not an address"] {
        let v = d
            .owner
            .call(
                "outreach.preflight",
                json!({ "channel": "gmail", "to": to, "text": "Hello.", "purpose": "service" }),
            )
            .await;
        assert!(
            v.as_ref().map_or(true, |v| codes(v).contains(&"suppression_unreadable".to_string())),
            "{v:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn consent_records_change_in_no_other_way() {
    let d = desk().await;
    d.ok("consent.record", json!({ "address": PHONE, "about": { "type": "person", "id": "per_1" }, "purpose": "newsletter", "granted": false, "evidence": { "source": "call", "text": "No" } })).await;
    let gone = "text='[forgotten]', source='[forgotten]'";
    for set in [
        "granted=1",
        "purpose='x'",
        "at=at+1",
        "text='Yes'",
        "source='elsewhere'",
        "address=NULL, exact_key=NULL, match_key=NULL",
        "match_key=NULL",
        "about_id='per_2'",
        "about_id=NULL",
        "address='[forgotten]'",
        "recorded_at=0",
        &format!("{gone}, granted=1"),
        &format!("match_key=NULL, {gone}"),
        &format!("given_by='person', {gone}"),
    ] {
        let r = d.k.db().write(|tx| Ok(tx.execute(&format!("UPDATE consent_records SET {set}"), [])?));
        assert!(r.is_err(), "{set}");
    }
    assert!(d.k.db().write(|tx| Ok(tx.execute("DELETE FROM consent_records", [])?)).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_that_fits_several_sequences_is_settled_by_what_is_left() {
    let d = desk().await;
    let id = person(&d, NAME, PHONE, MAIL).await;
    let other = person(&d, "Asha Rao", "+447912345678", "asha@studio.example").await;
    // Two people put forward to one employer, who answers without saying which.
    let mut both = vec![];
    for about in [&id, &other] {
        let mut p = plan(
            "jobs@employer.example",
            "gmail",
            about,
            &format!("I know someone for you, number {}.", both.len()),
        );
        p["recipient"]["name"] = json!("Employer");
        p["steps"][0]["subject"] = json!(format!("Candidate {}", both.len()));
        let s = d.ok("outreach.start", p).await["id"].as_str().unwrap().to_string();
        d.send_next(&s, 1).await;
        d.k.clock().advance(2 * chausar_kernel::DAY);
        both.push(s);
    }
    d.inbox.receive(
        &d.k,
        "jobs@employer.example",
        None,
        "Please tell me more.",
        json!({ "subject": "Hello" }),
    );
    for s in &both {
        d.until("the question", |v| v["state"] == "attention", s).await;
    }
    forget(&d, &id).await;
    let open = d.ok("outreach.replies", json!({ "state": "unclear" })).await;
    let c = open[0]["candidates"].as_array().unwrap();
    assert_eq!((c.len(), &c[0]["sequence_id"]), (1, &json!(both[1])), "{open:#}");
    d.ok("outreach.match_reply", json!({ "id": open[0]["id"], "sequence_id": both[1] })).await;
    assert_eq!(d.get(&both[1]).await["state"], "replied");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_number_saved_without_its_country_is_covered_where_the_country_is_known() {
    let check = async |d: &Desk| {
        let v = d.ok("suppression.check", json!({ "addresses": ["+919812398123", "+449812398123"] })).await;
        (v[0]["suppressed"].clone(), v[1]["suppressed"].clone())
    };
    // The owner named one.
    let d = desk().await;
    let id = person(&d, NAME, "98123 98123", MAIL).await;
    forget(&d, &id).await;
    assert_eq!(check(&d).await, (json!(true), json!(false)));
    // Nobody named one, and the workspace is in India (its time zone, as every new one is).
    let d = Desk::new().await;
    let id = person(&d, NAME, "98123 98123", MAIL).await;
    forget(&d, &id).await;
    assert_eq!(check(&d).await, (json!(true), json!(false)));
    // The workspace's own country setting decides, not the time zone.
    let d = Desk::new().await;
    d.ok("workspaces.update", json!({ "id": d.ws, "settings": { "country": "GB" } })).await;
    let id = person(&d, NAME, "09812 398123", MAIL).await;
    forget(&d, &id).await;
    assert_eq!(check(&d).await, (json!(false), json!(true)));
    // Nowhere we know of: the full number may be theirs or a stranger's, so it is held, not sent.
    let d = Desk::new().await;
    d.ok("workspaces.update", json!({ "id": d.ws, "timezone": "UTC" })).await;
    let id = person(&d, NAME, "98123 98123", MAIL).await;
    forget(&d, &id).await;
    assert_eq!(check(&d).await, (json!(true), json!(true)));
}
