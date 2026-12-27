//! The old service is still at work while Chausar runs beside it. What it does in the meantime is
//! known here, so that nobody is written to, applied for or invited a second time.

mod common;
use chausar_kernel::{Actor, Autonomy, Code};
use common::hermes::{self, Hermes, ago, n, stamp, t};
use common::moves::{bring, desk, table};
use common::{HOUR, World};
use serde_json::json;

fn who(w: &World, r: &str) -> String {
    w.one(&format!("SELECT id FROM careers_candidates WHERE ref='{r}'"))
}
fn sends(w: &World, r: &str, to: &str) -> i64 {
    w.one(&format!("SELECT count(*) FROM careers_sends s JOIN careers_candidates c ON c.id=s.candidate_id WHERE c.ref='{r}' AND s.recipient='{to}'"))
}
fn role(w: &World, r: &str, company: &str) -> String {
    w.one(&format!("SELECT o.state FROM careers_opportunities o JOIN careers_candidates c ON c.id=o.candidate_id WHERE c.ref='{r}' AND o.company='{company}'"))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_email_the_old_service_sends_later_is_counted() {
    let (w, _) = desk().await;
    let h = hermes::service();
    bring(&w, &h).await;
    assert_eq!(sends(&w, "m_gita", "ravi@orbitlabs.example"), 0, "written and approved there, not sent");
    assert_eq!(role(&w, "m_gita", "Orbit Labs"), "accepted");
    // An hour later the old sender lets it go.
    h.run("outbox", &format!("UPDATE drafts SET status='sent', sent_at='{0}', updated_at='{0}', gmail_id='g21', thread_id='th_g', rfc_message_id='<g21@mail.example>' WHERE id=21", stamp(w.now())));
    h.run("case", &format!("UPDATE targets SET status='sent', deal_stage='contacted', seq_step=1, last_sent_at='{0}' WHERE id=9; UPDATE members SET stage='sent', stage_at='{0}', stage_deadline=null WHERE ref='m_gita'", stamp(w.now())));
    let i = bring(&w, &h).await;
    assert_eq!(table(&i, "outbox.drafts")["updated"], 1, "{i}");
    assert_eq!(sends(&w, "m_gita", "ravi@orbitlabs.example"), 1);
    assert_eq!(role(&w, "m_gita", "Orbit Labs"), "working");
    assert_eq!(w.one::<String>("SELECT state FROM careers_candidates WHERE ref='m_gita'"), "sent");
    assert_eq!(w.one::<Option<i64>>("SELECT deadline_at FROM careers_candidates WHERE ref='m_gita'"), None);
    // The same copies again change nothing.
    bring(&w, &h).await;
    assert_eq!(sends(&w, "m_gita", "ravi@orbitlabs.example"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_email_that_may_have_left_counts_as_sent() {
    let (w, _) = desk().await;
    let h = hermes::service();
    // The line dropped while it was being handed over. The old sender would simply try again.
    h.run("outbox", "UPDATE drafts SET error='send failed: TimeoutError' WHERE id=21");
    // This one failed, and was called off before the next try.
    h.run("outbox", "INSERT INTO drafts(id,member_ref,to_email,kind,status,error) VALUES(22,'m_gita','meera@orbitlabs.example','initial','cancelled','member closed'); INSERT INTO events(draft_id,action,detail) VALUES(22,'send_failed','URLError')");
    let i = bring(&w, &h).await;
    assert_eq!(i["report"]["notes"]["may_have_been_sent"], 2, "{i}");
    assert_eq!(sends(&w, "m_gita", "ravi@orbitlabs.example"), 1);
    assert_eq!(sends(&w, "m_gita", "meera@orbitlabs.example"), 1);
    // The owner hears about each, once.
    let told = "SELECT count(*) FROM careers_flags WHERE kind='old_send'";
    assert_eq!(w.one::<i64>(told), 2);
    // The next try went through. It is the same email, now with its receipt.
    h.run(
        "outbox",
        &format!(
            "UPDATE drafts SET status='sent', error=null, sent_at='{}', gmail_id='g21' WHERE id=21",
            stamp(w.now())
        ),
    );
    bring(&w, &h).await;
    assert_eq!(sends(&w, "m_gita", "ravi@orbitlabs.example"), 1);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_sends WHERE provider_id='g21'"), 1);
    assert_eq!(w.one::<i64>(told), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_who_applied_there_is_not_applied_for_here() {
    let (w, _) = desk().await;
    let h = hermes::service();
    bring(&w, &h).await;
    let o: String = w.one(&format!(
        "SELECT id FROM careers_opportunities WHERE candidate_id='{}' AND company='Orbit Labs'",
        who(&w, "m_gita")
    ));
    // Somebody tries things out here, and an application for her is approved and ready to go.
    let another = || {
        let (o, who) = (o.clone(), who(&w, "m_gita"));
        w.k.db().write(move |tx| {
            Ok(tx.execute("INSERT INTO careers_applications(id,workspace_id,candidate_id,opportunity_id,route,state,pack,fingerprint,created_at,updated_at) SELECT 'app_'||abs(random()),workspace_id,?,?,'board','approved','{}','x',1,1 FROM careers_candidates LIMIT 1", [&who, &o])?)
        })
    };
    another().unwrap();
    h.run(
        "case",
        &format!(
            "UPDATE targets SET status='sent', deal_stage='applied', last_sent_at='{}' WHERE id=9",
            ago(0)
        ),
    );
    bring(&w, &h).await;
    let states = || {
        w.one::<String>(&format!("SELECT group_concat(state) FROM (SELECT state FROM careers_applications WHERE opportunity_id='{o}' ORDER BY state)"))
    };
    assert_eq!(states(), "reported,withdrawn");
    assert!(another().is_err(), "one application to one job, whoever made it");
    bring(&w, &h).await;
    assert_eq!(states(), "reported,withdrawn", "once");
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_taken_on_there_cannot_be_invited_again_here() {
    let (w, _) = desk().await;
    let h = hermes::service();
    let options = json!({"folder": h.folder(), "options": {"notice_allows_transfer": true}});
    let go = async || {
        let id = w.ok("careers.import_check", options.clone()).await["id"].clone();
        w.ok("careers.import_apply", json!({"id": id})).await;
        w.calm().await;
        assert_eq!(w.ok("careers.import", json!({"id": id})).await["state"], "done");
    };
    go().await;
    let (lead, phone): (String, String) = (
        w.one("SELECT id FROM careers_leads WHERE state='scored' ORDER BY id LIMIT 1"),
        w.one("SELECT phone FROM careers_leads WHERE state='scored' ORDER BY id LIMIT 1"),
    );
    h.member("m_new", "Nila Roy", &phone, "picked", &[("stage_deadline", t(ago(-2)))]);
    go().await;
    assert_eq!(w.one::<String>(&format!("SELECT state FROM careers_leads WHERE id='{lead}'")), "picked");
    w.no("careers.lead_pick", json!({"id": lead})).await;
    assert_eq!(w.one::<i64>(&format!("SELECT count(*) FROM careers_candidates WHERE phone='{phone}'")), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn people_follow_the_old_service_until_the_move() {
    let (w, _) = desk().await;
    let h = hermes::service();
    bring(&w, &h).await;
    let state = |r: &str| w.one::<String>(&format!("SELECT state FROM careers_candidates WHERE ref='{r}'"));
    let clock = |r: &str| {
        w.one::<String>(&format!(
            "SELECT k.state FROM careers_clocks k JOIN careers_candidates c ON c.id=k.id WHERE c.ref='{r}'"
        ))
    };
    // A reply came and went, somebody carried on after a pause, and somebody new is under age.
    h.run("case", &format!("UPDATE members SET stage='replied', stage_at='{0}', stage_deadline='{1}' WHERE ref='m_asha'; UPDATE targets SET status='replied', deal_stage='replied' WHERE id=1; UPDATE members SET paused=0, pause_reason=null, nudges_this_stage=2, stage_deadline='{1}' WHERE ref='m_farah'", ago(0), stamp(w.now() + 24 * HOUR)));
    h.put(
        "case.flags",
        &[
            ("id", n(90)),
            ("ref", t("m_eli")),
            ("kind", t("distress")),
            ("status", t("open")),
            ("created_at", t(ago(0))),
        ],
    );
    h.run("case", "UPDATE flags SET status='answered', decision='told her' WHERE id=2");
    assert_eq!((clock("m_farah").as_str(), clock("m_eli").as_str()), ("paused", "running"));
    bring(&w, &h).await;
    assert_eq!((state("m_asha").as_str(), role(&w, "m_asha", "Orbit Labs").as_str()), ("replied", "replied"));
    assert_eq!(clock("m_farah"), "running");
    assert_eq!(
        w.one::<i64>("SELECT deadline_at FROM careers_candidates WHERE ref='m_farah'"),
        w.now() + 24 * HOUR
    );
    assert_eq!(
        w.one::<i64>("SELECT nudges FROM careers_candidates WHERE ref='m_farah'"),
        2,
        "so the next reminder is the third, not the first again"
    );
    assert_eq!(clock("m_eli"), "paused", "they are asked before anything else happens");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_flags WHERE kind='money' AND state='open'"), 0);
    // Back from a reply to waiting for the others, which takes more than one step here.
    h.run(
        "case",
        &format!(
            "UPDATE members SET stage='sent', stage_at='{}', stage_deadline=null WHERE ref='m_asha'",
            ago(0)
        ),
    );
    bring(&w, &h).await;
    assert_eq!(state("m_asha"), "sent");
    assert_eq!(clock("m_eli"), "paused", "a pause made here stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_waited_for_a_yes_before_the_import_is_called_off() {
    let (w, post) = desk().await;
    let p = w.ready("Karan Joshi", "+447700900040").await;
    let ask = w.at("run_1", Autonomy::Prepare);
    // His message waits for a yes, with words in it that the owner has to see.
    w.ok(
        "careers.text_save",
        json!({"kind": "contact_declined", "text": "Hello {name}, {company} said no."}),
    )
    .await;
    let ws = w.c.workspace().unwrap().to_string();
    w.k.db()
        .write(|tx| {
            chausar_careers::messages::tell(
                tx,
                &ws,
                &p.id,
                "contact_declined",
                json!({"company": "Orbit Labs"}),
                "contact_declined:x",
                &ask.actor,
            )
        })
        .unwrap();
    w.calm().await;
    let waiting = w.waiting();
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    let h = hermes::service();
    bring(&w, &h).await;
    assert!(w.waiting().is_empty(), "a yes would have sent it past the door");
    w.no(
        "approvals.answer",
        json!({"id": waiting[0].0, "seen": chausar_kernel::testkit::seen(&waiting[0].0), "approve": true}),
    )
    .await;
    // Sending is held for everybody, and cannot be switched on while the old service is at work.
    let held = async || w.ok("outreach.health", json!({})).await["breaker"]["state"].clone();
    assert_eq!(held().await, "open");
    let _ = w.as_(&w.c, "outreach.switch_on", json!({})).await;
    w.calm().await;
    assert_eq!(held().await, "open");
    // So somebody writing without asking this module gets nowhere either.
    let e = w.no("inbox.send", json!({"to": "+447700900101", "channel": "whatsapp", "text": "Hello.", "purpose": "service", "key": "by_hand"})).await;
    assert!(e.message.contains("paused"), "{e:?}");
    assert!(post.0.lock().unwrap().left.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_brings_records_in() {
    let (w, _) = desk().await;
    let h: Hermes = hermes::service();
    let id = common::moves::check(&w, &h).await["id"].clone();
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let a = w.at("run_2", level);
        assert_eq!(
            w.as_(&a, "careers.import_apply", json!({"id": id})).await.unwrap_err().code,
            Code::Denied
        );
    }
    assert!(matches!(w.c.actor, Actor::Owner));
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_candidates"), 0);
}
