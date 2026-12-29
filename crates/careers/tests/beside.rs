//! Running beside the old service: nothing can leave, and a difference is found.

mod common;
use chausar_kernel::{Autonomy, Code};
use common::hermes::{n, stamp, t};
use common::moves::{bring, desk};
use common::steady::{compare, line, start, week, work};
use common::{HOUR, START};
use serde_json::{Value, json};

const LEVELS: [Autonomy; 4] =
    [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous];

#[tokio::test(flavor = "multi_thread")]
async fn a_week_side_by_side_agrees_and_nothing_leaves() {
    let (w, post) = desk().await;
    let (_, s) = week(&w).await;
    let v = w.ok("careers.shadow", json!({"id": s})).await;
    assert_eq!((v["clean_in_a_row"].as_i64(), v["state"].as_str()), (Some(7), Some("running")), "{v:#}");
    // What nobody compared is named, every day.
    assert_eq!(v["days"][0]["not_compared"], json!(["who gets the morning message"]));
    let looked: Vec<_> = v["days"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|d| d["lines"].as_array().unwrap())
        .filter(|l| l["looked_at"] != 0)
        .map(|l| l["what"].as_str().unwrap())
        .collect();
    for what in [
        "stage of every person",
        "deadlines",
        "follow-up emails due",
        "whose reply it is",
        "what kind of reply it is",
        "which emails are stopped",
        "when questions have to be answered",
    ] {
        assert!(looked.contains(&what), "{what} was never really compared");
    }
    assert!(!v.to_string().contains("Asha") && !v.to_string().contains('@'), "references only");
    assert!(post.0.lock().unwrap().left.is_empty());
    assert_eq!(w.one::<i64>("SELECT count(*) FROM receipts"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_starts_compares_and_stops() {
    let (w, _) = desk().await;
    let (_, s) = start(&w).await;
    for level in LEVELS {
        let a = w.at("run_1", level);
        for (op, i) in [
            ("careers.shadow_start", json!({})),
            ("careers.shadow_compare", json!({"id": s, "import_id": "x"})),
            ("careers.shadow_stop", json!({"id": s, "why": "done"})),
        ] {
            assert_eq!(w.as_(&a, op, i).await.unwrap_err().code, Code::Denied, "{op} {level:?}");
        }
    }
    assert!(w.no("careers.shadow_start", json!({})).await.message.contains("already"));
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_can_be_sent_whatever_is_switched_on() {
    let (w, post) = desk().await;
    let p = w.ready("Karan Joshi", "+447700900040").await;
    let (h, s) = start(&w).await;
    // Every way out of this module, asked for by the owner.
    let o: String =
        w.one("SELECT id FROM careers_opportunities WHERE company='Orbit Labs' AND state='accepted' LIMIT 1");
    let ws = w.c.workspace().unwrap().to_string();
    let say = |key: &str| {
        w.k.db()
            .write(|tx| {
                chausar_careers::messages::tell(
                    tx,
                    &ws,
                    &p.id,
                    "contact_declined",
                    json!({"company": "Orbit Labs"}),
                    key,
                    &chausar_kernel::Actor::Owner,
                )
            })
            .unwrap()
    };
    say("one");
    w.calm().await;
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_held"), 1);
    // Reach the side-by-side sending guard with an otherwise valid account.
    w.bind_mailbox(&o, "con_1");
    let e = w.no("careers.approach_start", json!({"opportunity_id": o, "email": "new@orbitlabs.example", "connection_id": "con_1", "emails": [{"subject": "Hello", "text": "I would like to work with you."}]})).await;
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
    assert!(e.message.contains("beside the old service"), "{e:?}");
    // The owner switches sending on anyway. It is held again, and the day does not count.
    let held = async || w.ok("outreach.health", json!({})).await["breaker"]["state"].clone();
    w.ok("outreach.switch_on", json!({})).await;
    w.calm().await;
    assert_eq!(held().await, "open");
    for level in LEVELS {
        let a = w.at("run_1", level);
        let e = w.as_(&a, "inbox.send", json!({"to": "ravi@orbitlabs.example", "channel": "gmail", "text": "Hello.", "purpose": "job_application", "key": format!("{level:?}")})).await;
        assert!(e.is_err(), "{level:?}");
    }
    for (id, ..) in w.waiting() {
        let _ = w
            .as_(
                &w.c,
                "approvals.answer",
                json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true}),
            )
            .await;
    }
    say("two");
    w.later(24 * HOUR).await;
    assert!(post.0.lock().unwrap().left.is_empty());
    work(&h, 1);
    assert_eq!(compare(&w, &h, &s).await["clean"], true);
    // Found by itself as well, should the door ever fail: something left.
    let now = w.now();
    w.k.db().write(|tx| Ok(tx.execute("INSERT INTO careers_sends(id,workspace_id,candidate_id,recipient,kind,step,origin,sent_at) VALUES('send_x',?,?,'a@b.example','first',1,'chausar',?)", chausar_kernel::rusqlite::params![ws, p.id, now])?)).unwrap();
    w.later(24 * HOUR).await;
    work(&h, 2);
    let d = compare(&w, &h, &s).await;
    assert_eq!(
        (d["clean"].clone(), line(&d, "nothing left Chausar")["verdict"].clone()),
        (json!(false), json!("different"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_difference_is_found() {
    let (w, _) = desk().await;
    let (h, s) = start(&w).await;
    w.later(24 * HOUR).await;
    work(&h, 1);
    let ten = START + 24 * HOUR;
    let found = |d: &Value, what: &str| {
        let l = line(d, what).clone();
        assert_eq!(l["verdict"], "different", "{what}: {l:#}");
        l["differences"].to_string()
    };
    // A step that does not exist here, a deadline a day off, a question with the wrong hour, a
    // second email three days early, a reply filed under somebody else, one read as a plain answer
    // when they asked to be left alone, and an email that went to her own employer.
    common::steady::moved(
        &h,
        7,
        "m_gita",
        "awaiting_approval",
        "interview",
        "typed by hand",
        ten - HOUR,
        Some(ten + 335 * HOUR),
    );
    h.run(
        "case",
        &format!("UPDATE members SET stage_deadline='{}' WHERE ref='m_vik'", stamp(ten + 40 * HOUR)),
    );
    h.put(
        "case.flags",
        &[
            ("id", n(9)),
            ("ref", t("m_gita")),
            ("kind", t("money")),
            ("created_at", t(stamp(ten - HOUR))),
            ("deadline", t(stamp(ten + 9 * HOUR))),
            ("status", t("open")),
        ],
    );
    h.put(
        "case.tasks",
        &[
            ("id", n(9)),
            ("ref", t("m_asha")),
            ("kind", t("follow_up")),
            ("detail", t("target 1: email 2 of 3")),
            ("created_at", t(stamp(ten - HOUR))),
        ],
    );
    h.run("outbox", "UPDATE replies SET member_ref='m_gita' WHERE gmail_id='r1'");
    std::fs::write(
        h.path().join("inbound.jsonl"),
        json!({"gmail_id": "r1", "from": "meera@plain.example", "text": "Please stop emailing me."})
            .to_string(),
    )
    .unwrap();
    h.run("outbox", &format!("INSERT INTO drafts(id,member_ref,to_email,kind,status,sent_at,updated_at,gmail_id) VALUES(60,'m_asha','boss@zenith.example','initial','sent','{0}','{0}','g60')", stamp(ten - HOUR)));
    h.run("jobs", "INSERT INTO companies(id,name,domain) VALUES(1,'Orbit Labs','orbitlabs.example'); INSERT INTO roles(id,company_id,title,city,fingerprint,status) VALUES(1,1,'Product Lead','Pune','something else','open')");
    let d = compare(&w, &h, &s).await;
    assert_eq!(d["clean"], false);
    assert!(found(&d, "stage of every person").contains("no such step"));
    assert!(found(&d, "deadlines").contains("m_vik"));
    assert!(found(&d, "when questions have to be answered").contains("question 9"));
    assert!(found(&d, "follow-up emails due").contains("due there, not due here"));
    assert!(found(&d, "whose reply it is").contains("another person"));
    assert!(found(&d, "what kind of reply it is").contains("reply there, stop here"));
    assert!(found(&d, "which emails are stopped").contains("sent there, employer here"));
    assert!(found(&d, "the same job is recognised").contains("job 1"));
    // Put right in the afternoon, the day has still gone wrong.
    let i: String = w.one("SELECT id FROM careers_imports ORDER BY created_at DESC, id DESC LIMIT 1");
    let again = w.ok("careers.shadow_compare", json!({"id": s, "import_id": i})).await;
    assert_eq!(again["clean"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn yesterdays_copies_and_touched_ones_do_not_count() {
    let (w, _) = desk().await;
    let (h, s) = start(&w).await;
    w.later(24 * HOUR).await;
    work(&h, 1);
    assert_eq!(compare(&w, &h, &s).await["clean"], true);
    w.later(24 * HOUR).await;
    let same = compare(&w, &h, &s).await;
    assert_eq!(same["clean"], false, "the same copies agree with themselves for ever");
    let old: String = w.one("SELECT id FROM careers_imports ORDER BY created_at, id LIMIT 1");
    assert!(
        w.no("careers.shadow_compare", json!({"id": s, "import_id": old})).await.message.contains("newer")
    );
    w.later(24 * HOUR).await;
    work(&h, 3);
    let i = bring(&w, &h).await["id"].clone();
    h.run("outbox", "INSERT INTO seen_inbox VALUES('late','x','y')");
    assert!(
        w.no("careers.shadow_compare", json!({"id": s, "import_id": i})).await.message.contains("changed")
    );
    // Stopping ends it, and opens nothing.
    w.ok("careers.shadow_stop", json!({"id": s, "why": "enough"})).await;
    w.no("careers.shadow_compare", json!({"id": s, "import_id": i})).await;
    let (ws, who) = (w.c.workspace().unwrap().to_string(), w.person("Karan Joshi", "+447700900040").await);
    let shut = w.k.db().read(|c| chausar_careers::out::shut(c, &ws, &who)).unwrap();
    assert!(shut.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_jobs_open_and_the_shortlists_are_compared_too() {
    use common::hermes::ago;
    let (w, _) = desk().await;
    let (h, s) = start(&w).await;
    // Both know Kite Works, its open job, and that it was put to Asha.
    h.put(
        "jobs.companies",
        &[("id", n(2)), ("name", t("Kite Works")), ("domain", t("kite.example")), ("created_at", t(ago(40)))],
    );
    h.put(
        "jobs.roles",
        &[
            ("id", n(1)),
            ("company_id", n(2)),
            ("title", t("Product Manager")),
            ("city", t("Bengaluru")),
            ("url", t("https://kite.example/jobs/1")),
            ("source", t("ats")),
            (
                "fingerprint",
                t(chausar_careers::text::fingerprint("kite.example", "Product Manager", "Bengaluru")),
            ),
            ("posted_at", t(ago(3))),
            ("first_seen_at", t(ago(3))),
            ("last_seen_at", t(ago(0))),
            ("status", t("open")),
        ],
    );
    h.put(
        "case.targets",
        &[
            ("id", n(30)),
            ("ref", t("m_asha")),
            ("company", t("Kite Works")),
            ("role_id", n(1)),
            ("status", t("proposed")),
            ("created_at", t(ago(1))),
        ],
    );
    w.later(24 * HOUR).await;
    work(&h, 1);
    let d = compare(&w, &h, &s).await;
    for what in ["jobs found", "shortlists"] {
        let l = line(&d, what);
        assert_eq!((l["verdict"].as_str(), l["looked_at"].as_u64()), (Some("same"), Some(1)), "{what}: {l}");
    }
    // Here, a job the old service never saw, and Asha says no to hers.
    w.ok("careers.role_add", json!({"company": "Kite Works", "company_domain": "kite.example", "title": "Product Lead", "city": "Bengaluru", "url": "https://kite.example/jobs/9", "posted_on": chausar_careers::time::day(w.now(), "Asia/Kolkata"), "text": "Lead the product."})).await;
    let asha: String = w.one("SELECT id FROM careers_candidates WHERE ref='m_asha'");
    let o: String = w.one(&format!("SELECT id FROM careers_opportunities WHERE candidate_id='{asha}' AND state='shown' AND company='Kite Works'"));
    w.ok(
        "careers.shortlist_answer",
        json!({"opportunity_id": o, "answer": "decline", "reason": "wrong_work"}),
    )
    .await;
    w.later(24 * HOUR).await;
    work(&h, 2);
    let d = compare(&w, &h, &s).await;
    let jobs = line(&d, "jobs found");
    assert_eq!(jobs["differences"], json!(["kite.example: 0 only there, 1 only here"]), "{jobs}");
    let lists = line(&d, "shortlists");
    assert_eq!(lists["differences"], json!(["m_asha: 1 only there, 0 only here"]), "{lists}");
    assert_eq!(d["clean"], true, "named, but no reason to hold the move");
}
