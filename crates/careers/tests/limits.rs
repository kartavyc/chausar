//! Limits set by others and by us: the night, WhatsApp's day and its cap, a search service out of
//! credit, samples too small to tell, and rules that changed. Everybody here is invented.

mod common;
use chausar_kernel::{Actor, Autonomy, Code, DAY, Error, MINUTE, Ms};
use common::phone::{Phone, window};
use common::{HOUR, Make, Ready, START, World, world};
use serde_json::{Value, json};
use std::sync::Arc;

const HER: &str = "+447700900156";
const TEMPLATE: &str = "Hello {{1}}, there is news about your job search.";

/// A world with a WhatsApp number that keeps WhatsApp's own rule, and somebody ready for roles.
async fn phone() -> (World, Phone, Ready) {
    let p = Phone::default();
    let w = Make { phone: Some(p.clone()), ..Default::default() }.go().await;
    let (o, k) = (Arc::downgrade(&w.o), w.k.clone());
    w.o.sends(move |i| window(&o.upgrade().unwrap(), &k, i));
    w.ok("careers.access_save", json!({"agent_id": "agt_helper", "everyone": true})).await;
    let her = w.ready("Leela Iyer", HER).await;
    w.ok(
        "careers.text_save",
        json!({"kind": "shortlist_ready", "text": "Hello {name}, {count} role for you."}),
    )
    .await;
    (w, p, her)
}
async fn shortlist(w: &World, p: &Ready, company: &str) {
    w.role("Product Manager", company, "Bengaluru", 1).await;
    w.grades("strong", &p.led);
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    w.ok("careers.shortlist_build", json!({"candidate_id": p.id})).await;
    w.calm().await;
}
fn sends(w: &World) -> Vec<Value> {
    w.o.called("inbox.send")
}
/// An hour and a minute of some day after the first, in her time zone. The world starts at ten.
fn at(day: i64, hour: i64, minute: i64) -> Ms {
    START + day * DAY + (hour - 10) * HOUR + minute * MINUTE
}
async fn until(w: &World, t: Ms) {
    w.later(t - w.now()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_056_a_night_time_shortlist_waits_and_goes_as_one_template() {
    let (w, p, her) = phone().await;
    p.template("news_ready", "UTILITY", TEMPLATE, Some("Show me"));
    p.template("news_plain", "UTILITY", TEMPLATE, None);
    let e = w.no("careers.template_save", json!({"which": "notice", "name": "news_plain"})).await;
    assert!(e.message.contains("button"), "{e:?}");
    w.ok("careers.template_save", json!({"which": "notice", "name": "news_ready"})).await;
    w.hears(HER, "Thanks, talk soon").await;
    until(&w, at(3, 23, 10)).await;
    w.o.forget();
    shortlist(&w, &her, "Orbit Labs").await;
    assert!(sends(&w).is_empty(), "nobody is written to at night");
    let wait = w.ok("careers.notices", json!({})).await;
    assert_eq!(
        (wait[0]["state"].as_str(), wait[0]["send_at"].as_i64()),
        (Some("waiting"), Some(at(4, 8, 30))),
        "{wait}"
    );
    // Something else comes up in the night.
    w.ok("careers.text_save", json!({"kind": "news", "text": "Hello {name}, there is news for you."})).await;
    until(&w, at(4, 2, 0)).await;
    w.k.db()
        .write(|tx| {
            chausar_careers::messages::tell(
                tx,
                w.c.workspace().unwrap(),
                &her.id,
                "news",
                json!({}),
                "news:test",
                &chausar_kernel::Actor::system("careers"),
            )
        })
        .unwrap();
    until(&w, at(4, 8, 29)).await;
    assert!(sends(&w).is_empty());
    until(&w, at(4, 8, 31)).await;
    let one = sends(&w);
    assert_eq!(one.len(), 1, "one message for both: {one:?}");
    assert_eq!(
        (one[0]["template"]["name"].as_str(), &one[0]["template"]["params"]),
        (Some("news_ready"), &json!(["Leela"]))
    );
    assert!(one[0]["text"].is_null(), "only the approved words");
    // She has not answered, so nothing more goes, today or tomorrow.
    until(&w, at(4, 20, 0)).await;
    until(&w, at(5, 9, 0)).await;
    assert_eq!(sends(&w).len(), 1);
    // She taps the button. Then she gets both in one message.
    w.hears(HER, "Show me").await;
    let all = sends(&w);
    assert_eq!(all.len(), 2, "{all:?}");
    assert_eq!(all[1]["text"], "Hello Leela, 1 role for you.\n\nThere is news for you.");
    assert_eq!(w.ok("careers.notices", json!({})).await, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_056_a_reply_after_acceptance_and_restart_gets_the_announced_digest_once() {
    let (w, p, her) = phone().await;
    p.template("news_ready", "UTILITY", TEMPLATE, Some("Show me"));
    w.ok("careers.template_save", json!({"which":"notice","name":"news_ready"})).await;
    w.hears(HER, "Thanks").await;
    until(&w, at(3, 23, 10)).await;
    w.o.forget();
    shortlist(&w, &her, "Orbit Labs").await;
    until(&w, at(4, 8, 31)).await;
    assert_eq!(sends(&w).len(), 1);
    let list = w.ok("careers.shortlist", json!({"candidate_id":her.id})).await;
    w.ok("careers.shortlist_answer", json!({"opportunity_id":list[0]["id"],"answer":"accept"})).await;
    w.calm().await;
    let w = w.restart().await;
    w.o.sends(|_| Ok(json!({"state":"sent","message":{"id":"msg_after"}})));
    w.hears(HER, "Show me").await;
    w.hears(HER, "Show me").await;
    let all = sends(&w);
    assert_eq!(all.len(), 2, "{all:?}");
    assert_eq!(all[1]["text"], "Hello Leela, 1 role for you.");
    assert_eq!(w.ok("careers.notices", json!({})).await, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_058_candidate_settings_and_notices_stay_in_their_business() {
    let (w, _, her) = phone().await;
    until(&w, at(1, 23, 10)).await;
    shortlist(&w, &her, "Orbit Labs").await;
    let wait = w.ok("careers.notices", json!({})).await;
    let other = w.ok("workspaces.create", json!({"name":"Another desk","kind":"business"})).await;
    let elsewhere = w.k.ctx(Actor::Owner, other["id"].as_str());
    let change = json!({"id":her.id,"level":"sequence"});
    assert_eq!(w.as_(&elsewhere, "careers.notices", json!({})).await.unwrap(), json!([]));
    for (op, i) in [
        ("careers.candidate", json!({"id":her.id})),
        ("careers.candidate_contact_set", json!({"id":her.id,"timezone":"Europe/London"})),
        ("careers.candidate_reopen", json!({"id":her.id,"why":"Asked again"})),
        ("careers.candidate_approvals", change.clone()),
        ("careers.notice_drop", json!({"id":wait[0]["id"]})),
        ("careers.notice_retry", json!({"id":wait[0]["id"]})),
    ] {
        assert_eq!(w.as_(&elsewhere, op, i).await.unwrap_err().code, Code::NotFound, "{op}");
    }
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let agent = w.at("run_settings", level);
        assert_eq!(
            w.as_(&agent, "careers.candidate_approvals", change.clone()).await.unwrap_err().code,
            Code::Denied
        );
    }
    let w = w.restart().await;
    assert_eq!(w.ok("careers.notices", json!({})).await, wait);
    let record = w.ok("careers.candidate", json!({"id":her.id})).await;
    assert_eq!(record["candidate"]["approval_level"], "each");
    assert_eq!(record["candidate"]["timezone"], "Asia/Kolkata");
    assert_eq!(w.ok("careers.candidate_approvals", change).await["approval_level"], "sequence");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_message_a_day_that_nobody_asked_for_and_answers_at_once() {
    let (w, _, her) = phone().await;
    w.o.sends(|i| Ok(json!({"state": "sent", "message": {"id": format!("msg_{}", i["key"])}})));
    w.hours(1).await;
    w.o.forget();
    shortlist(&w, &her, "Orbit Labs").await;
    assert_eq!(sends(&w).len(), 1, "it is morning and the first today");
    w.later(HOUR).await;
    w.ok("careers.text_save", json!({"kind": "news", "text": "Hello {name}, there is news for you."})).await;
    let tell = |key: &'static str| {
        w.k.db()
            .write(|tx| {
                chausar_careers::messages::tell(
                    tx,
                    w.c.workspace().unwrap(),
                    &her.id,
                    "news",
                    json!({}),
                    key,
                    &chausar_kernel::Actor::system("careers"),
                )
            })
            .unwrap()
    };
    tell("news:a");
    w.later(HOUR).await;
    assert_eq!(sends(&w).len(), 1, "the second waits for tomorrow");
    // She writes, and gets it now. What is told while she is there goes at once too.
    w.hears(HER, "Any news?").await;
    assert_eq!(sends(&w).len(), 2);
    tell("news:b");
    w.calm().await;
    assert_eq!(sends(&w).len(), 3);
    until(&w, at(1, 9, 0)).await;
    assert_eq!(sends(&w).len(), 3, "nothing twice");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_054_what_whatsapp_holds_back_is_kept_and_never_tried_in_a_loop() {
    for later in [false, true] {
        let (w, p, her) = phone().await;
        p.template("news_ready", "UTILITY", TEMPLATE, Some("Show me"));
        w.ok("careers.template_save", json!({"which": "notice", "name": "news_ready"})).await;
        // WhatsApp moved it to another category since, and caps those.
        p.template("news_ready", "MARKETING", TEMPLATE, Some("Show me"));
        if !later {
            w.o.sends(|_| Err(Error::invalid("WhatsApp did not accept that: This message was not delivered to maintain healthy ecosystem engagement.").detail("HTTP 400 {\"error\":{\"code\":131049}}")));
        }
        w.hears(HER, "Thanks, talk soon").await;
        until(&w, at(3, 11, 0)).await;
        w.o.forget();
        shortlist(&w, &her, "Orbit Labs").await;
        assert_eq!(sends(&w).len(), 1);
        if later {
            // It was accepted, and the news that it was held back comes afterwards.
            let id: String = w.one("SELECT message_id FROM careers_notices WHERE state='announced'");
            w.event("inbox", "delivery", "thr_x", json!({"message_id": id, "thread_id": "thr_x", "status": "failed", "delivery_failure": true, "error": {"code": 131049, "title": "This message was not delivered to maintain healthy ecosystem engagement"}})).await;
        }
        let held = w.ok("careers.notices", json!({})).await;
        assert_eq!(
            (held[0]["state"].as_str(), held[0]["template"].as_str()),
            (Some("held"), Some("news_ready")),
            "{later}: {held}"
        );
        let f = w.flags("ops").await;
        assert_eq!(f.len(), 1, "{f:?}");
        let words = f[0]["summary"].as_str().unwrap();
        assert!(
            words.contains("news_ready")
                && words.contains("marketing")
                && words.contains("utility when you chose it"),
            "{words}"
        );
        // Days pass: not one more try, and not one more flag.
        for d in 4..8 {
            until(&w, at(d, 9, 0)).await;
        }
        assert_eq!((sends(&w).len(), w.flags("ops").await.len()), (1, 1));
        // She writes by herself: now it can go, as ordinary text.
        let (o, k) = (Arc::downgrade(&w.o), w.k.clone());
        w.o.sends(move |i| window(&o.upgrade().unwrap(), &k, i));
        w.hears(HER, "Hello, anything new?").await;
        assert_eq!(sends(&w).last().unwrap()["text"], "Hello Leela, 1 role for you.");
        assert_eq!(sends(&w).len(), 2);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_053_out_of_credit_is_an_outage_and_never_nobody() {
    let (w, p, her) = phone().await;
    let o = w.chosen(&her, "Orbit Labs").await;
    let broke =
        || Err(Error::new(Code::BudgetExceeded, "The account has no credit left.").detail("HTTP 402"));
    let page = |t: &str| {
        Ok(json!({"results": [{"title": "Team", "url": "https://orbitlabs.example/team", "text": t}]}))
    };
    p.says("exa.search", broke());
    p.says("firecrawl.search", broke());
    p.says("web.fetch", Err(Error::not_found("page", "x")));
    let a = w.at("run_scout", Autonomy::Autonomous);
    let find = || async { w.as_(&a, "careers.contact_find", json!({"opportunity_id": o})).await.unwrap() };

    let r = find().await;
    let says = r["says"].as_str().unwrap().to_lowercase();
    assert_eq!(r["contacts"], json!([]));
    assert_eq!(r["not_asked"].as_array().unwrap().len(), 2, "{r}");
    assert!(says.contains("no verified contact yet") && says.contains("no credit left"), "{says}");
    assert!(!says.contains("no contact exists") && !says.contains("nobody works"), "{says}");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_lookups WHERE outcome='outage'"), 2);
    assert_eq!(w.flags("ops").await.len(), 2, "one for each service");
    find().await;
    assert_eq!(w.flags("ops").await.len(), 2, "said once");
    assert_eq!(p.asked("exa.search"), 2, "an outage is never kept as an answer");

    // The next service answers. The address has the page it stands on, and others' are left out.
    p.says("firecrawl.search", page("Hiring: Ravi Menon, ravi@orbitlabs.example. Agency: cv@agency.example"));
    let r = find().await;
    assert_eq!(r["contacts"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(
        (r["contacts"][0]["email"].as_str(), r["contacts"][0]["url"].as_str()),
        (Some("ravi@orbitlabs.example"), Some("https://orbitlabs.example/team"))
    );
    assert_eq!(w.flags("ops").await.len(), 1, "that one answers again");
    // It was paid for, so it is not bought again.
    let before = (p.asked("exa.search"), p.asked("firecrawl.search"));
    let again = find().await;
    assert_eq!((again["kept"].as_bool(), &again["contacts"]), (Some(true), &r["contacts"]));
    assert_eq!((p.asked("exa.search"), p.asked("firecrawl.search")), before);
    // Nothing about her was in what they were asked.
    let asked = format!("{:?}", p.0.lock().unwrap().asked);
    assert!(!asked.contains("Leela") && !asked.contains(HER), "{asked}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_055_two_openers_are_counted_and_thirty_each_may_not_be_enough() {
    let w = common::Make { business: true, ..Default::default() }.go().await;
    w.ok("careers.access_save", json!({"agent_id": "agt_helper", "everyone": true})).await;
    let p = w.ready("Leela Iyer", HER).await;
    let o = w.chosen(&p, "Orbit Labs").await;
    let a = w.at("run_writer", Autonomy::Autonomous);
    let two = json!({"openers": [{"name": "question", "how": "Open with one question about their product."}, {"name": "result", "how": "Open with her best confirmed result."}]});
    let e = w.as_(&a, "careers.openers_save", two.clone()).await;
    assert_eq!(e.unwrap_err().code, Code::Denied, "an assistant never changes the ways");
    w.ok("careers.openers_save", two).await;
    let start = |style: &str| json!({"opportunity_id": o, "name": "Ravi Menon", "email": "ravi@orbitlabs.example", "connection_id": "con_one", "style": style, "emails": [{"subject": "Product Manager role", "text": "Hello Ravi, may I ask about the Product Manager role?"}]});
    let e = w.no("careers.approach_start", start("joke")).await;
    assert_eq!(e.code, Code::NotAllowedNow, "a way nobody approved is not used: {e:?}");
    w.bind_mailbox(&o, "con_one");
    w.ok("careers.approach_start", start("question")).await;
    assert_eq!(w.one::<String>("SELECT style FROM careers_outreach"), "question");

    // Thirty of each have gone out, and people answered.
    let ws = w.c.workspace().unwrap().to_string();
    let fill = |answered: [i64; 2]| {
        w.k.db().write(|tx| {
            tx.execute_batch("DELETE FROM careers_outreach; DELETE FROM careers_sends; DELETE FROM careers_replies;")?;
            for (style, replied) in ["question", "result"].into_iter().zip(answered) {
                for n in 0..30 {
                    let s = format!("seq_{style}_{n}");
                    tx.execute("INSERT INTO careers_outreach(sequence_id,workspace_id,candidate_id,opportunity_id,recipient,steps,style,created_at) VALUES(?1,?2,?3,?4,'x@orbitlabs.example',3,?5,?6)", chausar_kernel::rusqlite::params![s, ws, p.id, o, style, tx.now])?;
                    tx.execute("INSERT INTO careers_sends(id,workspace_id,candidate_id,opportunity_id,sequence_id,step,kind,origin,recipient,sent_at,provider_id) VALUES(?1,?2,?3,?4,?1,1,'first','chausar','x@orbitlabs.example',?5,'ext_'||?1)", chausar_kernel::rusqlite::params![s, ws, p.id, o, tx.now])?;
                    if n < replied {
                        tx.execute("INSERT INTO careers_replies(id,workspace_id,candidate_id,opportunity_id,origin,provider_id,kind,sender,received_at) VALUES('rep_'||?1,?2,?3,?4,'chausar','outreach:'||?1,'reply','x@orbitlabs.example',?5)", chausar_kernel::rusqlite::params![s, ws, p.id, o, tx.now])?;
                    }
                }
            }
            Ok(())
        }).unwrap();
    };
    fill([6, 4]);
    let r = w.ok("careers.owner_report", json!({"in_week_of": w.now()})).await;
    let says = r["openers"]["says"].as_str().unwrap();
    assert!(
        says.contains("\"question\": 6 of 30 answered (20%)")
            && says.contains("\"result\": 4 of 30 answered (13%)"),
        "{says}"
    );
    assert_eq!(r["openers"]["sure"], false);
    assert!(says.contains("does not show that one is better"), "{says}");
    assert!(r["text"].as_str().unwrap().contains(says), "{r}");
    // A difference chance does not explain is said, and still nothing changes by itself.
    fill([16, 4]);
    let before = w.ok("careers.openers", json!({})).await["openers"].clone();
    let r = w.ok("careers.owner_report", json!({"in_week_of": w.now()})).await;
    assert_eq!(r["openers"]["sure"], true);
    assert!(r["openers"]["says"].as_str().unwrap().contains("you decide"));
    w.later(8 * DAY).await;
    let after = w.ok("careers.openers", json!({})).await;
    assert_eq!(after["openers"], before, "both stay until the owner says otherwise");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_060_only_a_fresh_run_can_work_under_changed_rules() {
    let w = world().await;
    w.ok("careers.access_save", json!({"agent_id": "agt_helper", "everyone": true})).await;
    let p = w.ready("Leela Iyer", HER).await;
    w.calm().await;
    w.o.forget();
    let a = w.at("run_old", Autonomy::Autonomous);
    let write =
        |key: &str| json!({"candidate_id": p.id, "text": "Hello Leela, how did the week go?", "key": key});
    let go = async |key: &str| w.as_(&a, "careers.write", write(key)).await;
    w.ok("careers.policy_save", json!({"text": "Answer within the day."})).await;
    assert_eq!(go("a").await.unwrap_err().code, Code::NotAllowedNow, "it never read them");
    assert_eq!(w.as_(&a, "careers.policy", json!({})).await.unwrap()["version"], 1);
    go("b").await.unwrap();
    assert_eq!(w.o.called("inbox.send").len(), 1);

    let e = w.as_(&a, "careers.policy_save", json!({"text": "Do as you like."})).await;
    assert_eq!(e.unwrap_err().code, Code::Denied, "an agent does not write its own rules");
    w.ok("careers.policy_save", json!({"text": "Answer within the day. Never write on a Sunday."})).await;
    let e = go("c").await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow);
    assert!(e.message.contains("version 1") && e.message.contains("version 2"), "{e:?}");
    let s = w.as_(&a, "careers.shortlist_build", json!({"candidate_id": p.id})).await;
    assert_eq!(s.unwrap_err().code, Code::NotAllowedNow, "every tool that does something for her");
    assert_eq!(w.o.called("inbox.send").len(), 1, "nothing went out");
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM careers_refusals WHERE what='careers.write'"),
        2,
        "both were written down"
    );
    // Reading is allowed, and so is what she asks for herself.
    w.as_(&a, "careers.candidate", json!({"id": p.id})).await.unwrap();
    // Another run reading the rules does not help this one.
    w.as_(&w.at("run_new", Autonomy::Autonomous), "careers.policy", json!({})).await.unwrap();
    assert!(go("d").await.is_err());
    assert_eq!(w.as_(&a, "careers.policy", json!({})).await.unwrap()["version"], 2);
    assert_eq!(go("e").await.unwrap_err().code, Code::NotAllowedNow);
    let w = w.restart().await;
    let old = w.at("run_old", Autonomy::Autonomous);
    let fresh = w.at("run_new", Autonomy::Autonomous);
    assert_eq!(w.as_(&old, "careers.write", write("e")).await.unwrap_err().code, Code::NotAllowedNow);
    w.as_(&fresh, "careers.write", write("e")).await.unwrap();
    assert_eq!(sends(&w).len(), 2);
    // Imported or restored content must still match the version the run reviewed.
    w.k.db()
        .write(|tx| {
            tx.execute("UPDATE careers_policies SET text='Different terms' WHERE version=2", [])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(w.as_(&fresh, "careers.write", write("f")).await.unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(sends(&w).len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_needed_a_yes_goes_once_or_not_at_all() {
    for yes in [true, false] {
        let w = world().await;
        let p = w.ready("Leela Iyer", HER).await;
        // An employer's name is in it, so the owner sees it first.
        w.ok(
            "careers.text_save",
            json!({"kind": "role_closed", "text": "Hello {name}, {company} has filled the role."}),
        )
        .await;
        w.calm().await;
        w.o.forget();
        let tell = || {
            let ws = w.c.workspace().unwrap().to_string();
            w.k.db()
                .write(|tx| {
                    chausar_careers::messages::tell(
                        tx,
                        &ws,
                        &p.id,
                        "role_closed",
                        json!({"company": "Orbit Labs", "title": "Product Manager"}),
                        "role_closed:x",
                        &chausar_kernel::Actor::system("careers"),
                    )
                })
                .unwrap()
        };
        tell();
        w.calm().await;
        assert!(sends(&w).is_empty());
        assert_eq!(w.ok("careers.notices", json!({})).await[0]["state"], "asked");
        assert_eq!(w.answer("inbox.send", yes).await, 1);
        assert_eq!(sends(&w).len(), usize::from(yes));
        assert_eq!(
            w.one::<String>("SELECT state FROM careers_notices"),
            if yes { "sent" } else { "dropped" }
        );
        // The same thing due again, and days later, changes nothing.
        tell();
        w.hours(48).await;
        assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_notices WHERE kind='role_closed'"), 1);
        assert_eq!(
            sends(&w).iter().filter(|m| m["text"].as_str().is_some_and(|t| t.contains("Orbit Labs"))).count(),
            usize::from(yes)
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_that_waits_is_sent_after_they_stop_or_pause_or_are_erased() {
    for how in ["careers.candidate_opt_out", "careers.candidate_pause", "careers.candidate_erase"] {
        let (w, _, her) = phone().await;
        until(&w, at(1, 23, 10)).await;
        w.o.forget();
        shortlist(&w, &her, "Orbit Labs").await;
        assert_eq!(w.ok("careers.notices", json!({})).await[0]["state"], "waiting");
        let i = match how {
            "careers.candidate_opt_out" => json!({"id": her.id, "why": "STOP"}),
            "careers.candidate_pause" => json!({"id": her.id, "why": "exams"}),
            _ => json!({"id": her.id, "why": "she asked"}),
        };
        w.ok(how, i).await;
        w.calm().await;
        until(&w, at(2, 9, 0)).await;
        until(&w, at(3, 9, 0)).await;
        assert!(sends(&w).is_empty(), "{how}: {:?}", sends(&w));
        assert_eq!(w.ok("careers.notices", json!({})).await, json!([]), "{how}");
        if how.ends_with("erase") {
            assert!(w.holding("Leela").is_empty(), "{:?}", w.holding("Leela"));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_acknowledgement_never_waits_for_approval_of_other_news() {
    use chausar_careers::{messages::Tell, notices};
    let (w, _, her) = phone().await;
    w.hears(HER, "Thanks").await;
    w.ok("careers.text_save", json!({"kind":"news","text":"There is news from {company}."})).await;
    let line = "Thank you for telling us, a person from the team will read this.";
    w.ok("careers.text_save", json!({"kind":"holding","text":line})).await;
    until(&w, at(0, 23, 0)).await;
    w.o.forget();
    // Recreate both messages waiting for the same opportunity to reach the candidate.
    w.k.db()
        .write(|tx| {
            for (kind, vars) in [("news", json!({"company":"Orbit Labs"})), ("holding", json!({}))] {
                let tell = Tell {
                    candidate_id: her.id.clone(),
                    kind: kind.into(),
                    vars,
                    key: format!("{kind}:test"),
                    by: chausar_kernel::Actor::system("careers"),
                };
                notices::add(tx, w.c.workspace().unwrap(), &tell)?;
            }
            Ok(())
        })
        .unwrap();
    assert!(sends(&w).is_empty());
    w.hears(HER, "Hello?").await;
    let sent = sends(&w);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["text"], line);
    assert_eq!(w.waiting()[0].2, "There is news from Orbit Labs.");
    assert_eq!(w.answer("inbox.send", false).await, 1);
    assert_eq!(sends(&w).len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_prompt_never_repeats_or_buries_the_unsent_news() {
    let (w, p, her) = phone().await;
    p.template("news_ready", "UTILITY", TEMPLATE, Some("Show me"));
    w.ok("careers.template_save", json!({"which": "notice", "name": "news_ready"})).await;
    w.hears(HER, "Thanks").await;
    until(&w, at(3, 11, 0)).await;
    w.o.forget();
    w.o.sends(|_| Err(Error::new(Code::Uncertain, "We can't tell whether this message was sent.")));
    shortlist(&w, &her, "Orbit Labs").await;
    let pending = w.ok("careers.notices", json!({})).await;
    assert_eq!(pending[0]["problem"], "We can't tell whether this message was sent.");
    w.no("careers.notice_retry", json!({"id": pending[0]["id"]})).await;
    until(&w, at(4, 9, 0)).await;
    assert_eq!(sends(&w).len(), 1);
    let (o, k) = (Arc::downgrade(&w.o), w.k.clone());
    w.o.sends(move |i| window(&o.upgrade().unwrap(), &k, i));
    w.hears(HER, "Any news?").await;
    w.hears(HER, "Hello?").await;
    let attempts = sends(&w);
    assert_eq!(attempts.len(), 2, "{attempts:?}");
    assert_eq!(attempts[0]["template"]["name"], "news_ready");
    assert_eq!(attempts[1]["text"], "Hello Leela, 1 role for you.");
    assert_eq!(w.ok("careers.notices", json!({})).await, json!([]));
}
