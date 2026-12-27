//! Moving over and going back, against a local stand-in for the old service. Nobody is written to
//! twice, whichever of the two is at work.

mod common;
use chausar_kernel::{Autonomy, Code, DAY, MINUTE};
use common::hermes::{Hermes, n, stamp, t};
use common::moves::{bring, desk};
use common::post::Post;
use common::steady::week;
use common::switch::{live, moved_in, next, ready, see, yes};
use common::{HOUR, World};
use serde_json::{Value, json};

const LEVELS: [Autonomy; 4] =
    [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous];

fn who(w: &World, r: &str) -> String {
    w.one(&format!("SELECT id FROM careers_candidates WHERE ref='{r}'"))
}
fn role(w: &World, r: &str) -> String {
    w.one(&format!("SELECT o.id FROM careers_opportunities o JOIN careers_candidates c ON c.id=o.candidate_id WHERE c.ref='{r}' AND o.company IN ('Orbit Labs','Plain Co')"))
}
fn mail(o: &str, to: &str) -> Value {
    json!({"opportunity_id": o, "email": to, "connection_id": "con_one", "emails": [{"subject": "Product Manager role", "text": "Hello, I would like to talk about the Product Manager role."}, {"text": "Hello, did you have a moment to look at my note?"}]})
}
async fn pass(w: &World, ms: i64) {
    w.later(ms).await;
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    w.calm().await;
}
/// Write to somebody new and let it go.
async fn send(w: &World, r: &str, to: &str) -> String {
    let s = w.ok("careers.approach_start", mail(&role(w, r), to)).await["id"].as_str().unwrap().to_string();
    let v = w.ok("outreach.get", json!({"id": s})).await;
    w.ok(
        "careers.approach_approve",
        json!({"sequence_id": s, "step": 1, "fingerprint": v["steps"][0]["fingerprint"]}),
    )
    .await;
    pass(w, 11 * MINUTE).await;
    pass(w, MINUTE).await;
    s
}
fn left(p: &Post) -> usize {
    p.0.lock().unwrap().left.len()
}
fn count(h: &Hermes, file: &str, sql: &str) -> i64 {
    rusqlite::Connection::open(h.db(file))
        .unwrap()
        .query_row(sql, [], |r| r.get(0))
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}
fn load(h: &Hermes, files: &Value) {
    for f in files.as_array().unwrap() {
        let f = std::path::Path::new(f.as_str().unwrap());
        h.run(f.file_stem().unwrap().to_str().unwrap(), &std::fs::read_to_string(f).unwrap());
    }
}
fn empty() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("careers-back-{}", chausar_kernel::new_id("x")));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_moves_anything() {
    let (w, _) = desk().await;
    for level in LEVELS {
        let a = w.at("run_1", level);
        for (op, i) in [
            ("careers.cutover_start", json!({})),
            ("careers.cutover_decide", json!({"id": "x", "step": "planned", "approve": true})),
            ("careers.cutover_enable", json!({"id": "x", "candidate_ids": ["y"]})),
            ("careers.cutover_test_alert", json!({"id": "x"})),
            ("careers.cutover_roll_back", json!({"id": "x", "reason": "r"})),
            ("careers.cutover_export", json!({"id": "x", "folder": "/tmp"})),
        ] {
            assert_eq!(w.as_(&a, op, i.clone()).await.unwrap_err().code, Code::Denied, "{op} {level:?}");
            // Nor somebody who helps out, or Chausar by itself.
            let ws = w.c.workspace().unwrap();
            for other in [
                chausar_kernel::Actor::system("careers"),
                chausar_kernel::Actor::Person {
                    device_id: "dev_1".into(),
                    role: chausar_kernel::Role::Member,
                },
            ] {
                let c = w.k.ctx(other, Some(ws));
                assert_eq!(w.as_(&c, op, i.clone()).await.unwrap_err().code, Code::Denied, "{op}");
            }
        }
    }
    assert!(w.no("careers.cutover_start", json!({})).await.message.contains("not running beside"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_old_service_has_to_be_stopped_copied_and_brought_in_whole() {
    let (w, post) = desk().await;
    let (h, s) = week(&w).await;
    // It did a little more after the last comparison, before it was stopped.
    h.run("outbox", &format!("INSERT INTO seen_inbox VALUES('late','{}','nothing')", stamp(w.now())));
    let cut = w.ok("careers.cutover_start", json!({})).await["id"].clone();
    w.no("careers.cutover_start", json!({})).await;
    // Every sentence has to be confirmed, and looking away once starts nothing.
    let x = see(&w, &cut).await;
    let full = yes(&x, json!({}));
    for skip in 0..full["confirmed"].as_array().unwrap().len() {
        let mut i = full.clone();
        i["confirmed"].as_array_mut().unwrap().remove(skip);
        assert!(w.no("careers.cutover_decide", i).await.message.contains("not confirmed"));
    }
    assert!(full["confirmed"].to_string().contains("accept:who gets the morning message"));
    let mut no = full.clone();
    no["approve"] = json!(false);
    assert_eq!(w.ok("careers.cutover_decide", no).await["state"], "planned");
    w.ok("careers.cutover_decide", full.clone()).await;
    // Pressed twice, it is taken once.
    assert!(w.no("careers.cutover_decide", full).await.message.contains("another step"));
    assert_eq!(w.ok("careers.shadow", json!({"id": s})).await["state"], "stopped");
    w.later(HOUR).await;

    // The old sender was still running after all.
    let busy = h.copy();
    busy.run(
        "outbox",
        &format!(
            "UPDATE drafts SET status='sent', sent_at='{0}', updated_at='{0}' WHERE id=50",
            stamp(w.now())
        ),
    );
    let x = see(&w, &cut).await;
    let e = w.no("careers.cutover_decide", yes(&x, json!({"folder": busy.folder()}))).await;
    assert!(e.message.contains("did nothing after it was stopped"), "{e:?}");
    next(&w, &cut, json!({"folder": h.folder()})).await;

    // Other copies than the ones made then do not count, nor does an import of yesterday's.
    let x = see(&w, &cut).await;
    assert!(
        w.no("careers.cutover_decide", yes(&x, json!({}))).await.message.contains("exactly these copies")
    );
    let id = common::moves::check(&w, &h).await["id"].clone();
    assert!(
        w.no("careers.cutover_decide", yes(&x, json!({"import_id": id})))
            .await
            .message
            .contains("exactly these copies")
    );
    let other = h.copy();
    other.run("outbox", "DELETE FROM seen_inbox");
    bring(&w, &other).await;
    assert!(
        w.no("careers.cutover_decide", yes(&x, json!({}))).await.message.contains("exactly these copies")
    );

    // One email was approved when it stopped. It may have left without being written down.
    bring(&w, &h).await;
    let e = w.no("careers.cutover_decide", yes(&x, json!({}))).await;
    assert!(
        e.message.contains("Sent folder") && e.message.contains("50") && e.message.contains("none of them"),
        "{e:?}"
    );
    let code = e.data.unwrap()["next"]["confirm"][0]["code"].clone();
    // It had. Brought in again with that, it counts, and the earlier answer no longer fits.
    let id = w
        .ok("careers.import_check", json!({"folder": h.folder(), "options": {"found_sent": ["50"]}}))
        .await["id"]
        .clone();
    w.ok("careers.import_apply", json!({"id": id})).await;
    w.calm().await;
    assert_eq!(
        w.one::<i64>(&format!(
            "SELECT count(*) FROM careers_sends WHERE candidate_id='{}'",
            who(&w, "m_gita")
        )),
        1
    );
    let e = w.no("careers.cutover_decide", yes(&x, json!({"confirmed": [code]}))).await;
    assert!(e.message.contains("only 50"), "{e:?}");
    // An email that is missing from the counts here would be written as if for the first time.
    let lose = |from: &str, to: &str| {
        let sql = format!(
            "UPDATE careers_sends SET recipient='{to}' WHERE recipient='{from}' AND candidate_id='{}'",
            who(&w, "m_asha")
        );
        assert_eq!(w.k.db().write(|tx| Ok(tx.execute(&sql, [])?)).unwrap(), 1);
    };
    lose("ravi@orbitlabs.example", "x");
    let e = w.no("careers.cutover_decide", yes(&x, json!({}))).await;
    assert!(e.message.contains("is counted here"), "{e:?}");
    lose("x", "ravi@orbitlabs.example");
    assert_eq!(next(&w, &cut, json!({})).await["state"], "imported");
    // Called off here: the old service hears that it had gone, or it would send it again. And that
    // Asha was set aside meanwhile, though nobody was turned on yet.
    w.ok("careers.candidate_pause", json!({"id": who(&w, "m_asha"), "why": "On holiday."})).await;
    w.ok("careers.cutover_roll_back", json!({"id": cut, "reason": "Not now."})).await;
    let dir = empty();
    let out = w.ok("careers.cutover_export", json!({"id": cut, "folder": dir})).await;
    load(&h, &out["files"]);
    assert_eq!(
        count(
            &h,
            "outbox",
            "select count(*) from drafts where id=50 and status='sent' and sent_at is not null"
        ),
        1
    );
    assert_eq!(count(&h, "case", "select count(*) from members where ref='m_asha' and paused=1"), 1);
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(left(&post), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn people_are_turned_on_by_name_and_only_when_the_old_service_stood_still() {
    let (w, post) = desk().await;
    let (h, cut, me) = moved_in(&w).await;
    let shut = |id: &str| {
        let ws = w.c.workspace().unwrap().to_string();
        w.k.db().read(|c| chausar_careers::out::shut(c, &ws, id)).unwrap().is_some()
    };
    let (asha, gita, vik) = (who(&w, "m_asha"), who(&w, "m_gita"), who(&w, "m_vik"));
    for _ in 0..3 {
        assert!(shut(&me) && shut(&asha));
        next(&w, &cut, json!({})).await;
    }
    // A test question nobody answered is no test, nor is one an assistant answered.
    let x = see(&w, &cut).await;
    assert!(w.no("careers.cutover_decide", yes(&x, json!({}))).await.message.contains("test question"));
    let f = w.ok("careers.cutover_test_alert", json!({"id": cut})).await;
    for level in LEVELS {
        w.as_(&w.at("run_1", level), "careers.flag_decide", json!({"id": f["id"], "decision": "seen"}))
            .await
            .unwrap_err();
    }
    w.ok("careers.flag_decide", json!({"id": f["id"], "decision": "seen"})).await;
    next(&w, &cut, json!({})).await;
    // The terms are confirmed as shown. They change, and the yes is for something else.
    let x = see(&w, &cut).await;
    assert!(
        x["next"]["confirm"][0]["text"].as_str().unwrap().contains("not decided, so it is never stated"),
        "{x:#}"
    );
    w.ok(
        "careers.terms_set",
        json!({"term": "price", "value": {"minor": 10000, "currency": "GBP"}, "sentence": "It costs 100 pounds."}),
    )
    .await;
    assert!(w.no("careers.cutover_decide", yes(&x, json!({}))).await.message.contains("It costs 100"));
    next(&w, &cut, json!({})).await;

    // The last look: the same folder again, or an old service that did something in between.
    let x = see(&w, &cut).await;
    let mut ok = yes(&x, json!({"folder": h.folder(), "confirmed": ["copied_now"]}));
    assert!(w.no("careers.cutover_decide", ok.clone()).await.message.contains("second set"));
    let woke = h.copy();
    woke.run("wa", "INSERT INTO messages(id,direction,phone,body,at) VALUES(1,'out','+447700900101','Hello','2026-01-13T00:00:00Z')");
    ok["folder"] = json!(woke.folder());
    let e = w.no("careers.cutover_decide", ok.clone()).await;
    assert!(e.message.contains("done nothing since it was copied"), "{e:?}");
    // Enabled in an earlier try, which must not open the door now.
    let ws = w.c.workspace().unwrap().to_string();
    w.k.db().write(|tx| Ok(tx.execute("INSERT INTO careers_enabled VALUES(?,?,1)", [&ws, &vik])?)).unwrap();
    assert!(shut(&vik));
    let fresh = h.copy();
    ok["folder"] = json!(fresh.folder());
    // Old records are on their way in at this moment.
    let running = |sql: &str| w.k.db().write(|tx| Ok(tx.execute(sql, [&ws])?)).unwrap();
    running(
        "INSERT INTO careers_imports(id,workspace_id,state,folder,files,options,created_at,updated_at) VALUES('imp_z',?,'running','x','[]','{}',9e15,1)",
    );
    assert!(w.no("careers.cutover_decide", ok.clone()).await.message.contains("brought in since"));
    running("DELETE FROM careers_imports WHERE id='imp_z' AND workspace_id=?");
    w.ok("careers.cutover_decide", ok).await;
    assert!(shut(&vik) && shut(&me), "nobody is on until they are named");
    let late = common::moves::check(&w, &h).await["id"].clone();
    assert_eq!(w.no("careers.import_apply", json!({"id": late})).await.code, Code::NotAllowedNow);

    let on = |ids: Value, tested: bool| json!({"id": cut, "candidate_ids": ids, "tested": tested});
    assert!(w.no("careers.cutover_enable", on(json!([asha]), true)).await.message.contains("test person"));
    assert!(
        w.no("careers.cutover_enable", on(json!([me, asha]), true)).await.message.contains("test person")
    );
    w.ok("careers.cutover_enable", on(json!([me]), false)).await;
    assert!(!shut(&me) && shut(&asha));
    assert!(w.no("careers.cutover_enable", on(json!([asha]), false)).await.message.contains("test person"));
    assert!(w.no("careers.cutover_enable", on(json!([asha]), true)).await.message.contains("switched off"));
    w.ok("outreach.switch_on", json!({})).await;
    w.calm().await;
    assert!(
        w.no("careers.cutover_enable", on(json!(["a", "b", "c", "d", "e", "f"]), true))
            .await
            .message
            .contains("at a time")
    );
    w.ok("careers.cutover_enable", on(json!([asha]), true)).await;
    assert!(!shut(&asha) && shut(&gita) && shut(&vik));

    // Asha may be written for, but never to somebody the old service wrote to.
    let e = w.no("careers.approach_start", mail(&role(&w, "m_asha"), "ravi@orbitlabs.example")).await;
    assert!(e.message.contains("already written"), "{e:?}");
    let e = w.no("careers.approach_start", mail(&role(&w, "m_gita"), "new@orbitlabs.example")).await;
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
    send(&w, "m_asha", "new@orbitlabs.example").await;
    assert_eq!((left(&post), post.left("new@orbitlabs.example").len()), (1, 1));
    let x = see(&w, &cut).await;
    assert!(w.no("careers.cutover_decide", yes(&x, json!({}))).await.message.contains("everybody"));
    // The same import, or a stray copy, cannot undo any of it.
    for i in [
        "SELECT id FROM careers_imports ORDER BY created_at LIMIT 1",
        "SELECT id FROM careers_imports ORDER BY created_at DESC LIMIT 1",
    ] {
        assert_eq!(
            w.no("careers.import_apply", json!({"id": w.one::<String>(i)})).await.code,
            Code::NotAllowedNow
        );
    }
    // Gita's time ran out while everything stood still. She is not chased the moment she is on.
    w.k.db()
        .write(|tx| Ok(tx.execute("UPDATE careers_candidates SET deadline_at=1 WHERE ref='m_gita'", [])?))
        .unwrap();
    w.ok("careers.cutover_enable", on(json!([gita]), true)).await;
    assert_eq!(w.one::<i64>("SELECT deadline_at FROM careers_candidates WHERE ref='m_gita'"), w.now() + DAY);
}

/// Sending is on for Asha, and the old service may still be the one writing to the others. Nobody
/// gets round that by not asking this module: no assistant at any level, no yes from the owner to
/// its request, and not the owner writing by hand.
#[tokio::test(flavor = "multi_thread")]
async fn no_message_reaches_anybody_who_is_not_turned_on_yet() {
    let (w, post) = desk().await;
    let (_, cut, me) = ready(&w).await;
    w.ok("careers.cutover_enable", json!({"id": cut, "candidate_ids": [me]})).await;
    w.ok("outreach.switch_on", json!({})).await;
    let asha = who(&w, "m_asha");
    w.ok("careers.cutover_enable", json!({"id": cut, "candidate_ids": [asha], "tested": true})).await;
    w.calm().await;
    let (gita, roles) = (who(&w, "m_gita"), role(&w, "m_gita"));
    let cases = [
        ("her own number", json!({"channel": "whatsapp", "to": "+44 7700 900107"})),
        (
            "for her",
            json!({"channel": "gmail", "to": "new@orbitlabs.example", "about": {"type": "candidate", "id": gita}}),
        ),
        (
            "for her role",
            json!({"channel": "gmail", "to": "new@orbitlabs.example", "about": {"type": "opportunity", "id": roles}}),
        ),
        ("a person the old service wrote to", json!({"channel": "gmail", "to": "meera@plain.example"})),
        ("the same one, spelled differently", json!({"channel": "gmail", "to": "Meera+jobs@Plain.example"})),
    ];
    let codes = async |m: &Value| {
        let mut i = m.clone();
        (i["text"], i["from"]) = (json!("Hello"), from(m));
        let v = w.ok("outreach.preflight", i).await;
        v["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["code"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    fn from(m: &Value) -> Value {
        json!({"connection_id": if m["channel"] == "gmail" { "con_one" } else { "con_wa" }})
    }
    let before = left(&post);
    let mut n = 0;
    for (what, m) in &cases {
        assert!(codes(m).await.contains(&"not_now".to_string()), "{what}");
        let by = LEVELS.map(|l| w.at(&format!("run_{l:?}"), l)).into_iter().chain([w.c.clone()]);
        for c in by {
            n += 1;
            let mut i = m.clone();
            (i["text"], i["key"], i["from"]) =
                (json!(format!("Hello, number {n}.")), json!(format!("by_hand_{n}")), from(m));
            let e = w.as_(&c, "inbox.send", i).await.expect_err(what);
            if matches!(c.actor, chausar_kernel::Actor::Owner) {
                let said = e.data.unwrap()["blocks"].to_string();
                assert!(said.contains("not_now"), "{what}: {said}");
            }
            let s = json!({
                "recipient": {"channel": m["channel"], "address": m["to"]}, "from": from(m),
                "about": m["about"], "purpose": "job_application", "steps": [{"subject": "Hello", "text": "Hello there."}],
            });
            let e = w.as_(&c, "outreach.start", s).await.expect_err(what);
            assert!(matches!(e.code, Code::NotAllowedNow | Code::ApprovalRequired), "{what}: {e:?}");
        }
    }
    // The owner says yes to everything that asked.
    for tool in ["inbox.send", "outreach.start"] {
        w.answer(tool, true).await;
    }
    pass(&w, 11 * MINUTE).await;
    assert_eq!(left(&post), before);
    // Nothing else would have stopped them: with everybody turned on, this is no longer a reason.
    assert!(!codes(&json!({"channel": "gmail", "to": "new@orbitlabs.example", "about": {"type": "candidate", "id": asha}})).await.contains(&"not_now".to_string()));
    let all = see(&w, &cut).await["still_to_enable"].clone();
    w.ok("careers.cutover_enable", json!({"id": cut, "candidate_ids": all, "tested": true})).await;
    for (what, m) in &cases {
        assert!(!codes(m).await.contains(&"not_now".to_string()), "{what}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn answers_to_the_old_services_emails_are_noticed() {
    let (w, post) = desk().await;
    let (_, cut, me) = ready(&w).await;
    w.ok("careers.cutover_enable", json!({"id": cut, "candidate_ids": [me]})).await;
    w.ok("outreach.switch_on", json!({})).await;
    w.ok("careers.cutover_enable", json!({"id": cut, "candidate_ids": [who(&w, "m_asha")], "tested": true}))
        .await;
    w.calm().await;
    let heard = |r: &str| {
        w.one::<i64>(&format!(
            "SELECT count(*) FROM careers_replies WHERE origin='chausar' AND candidate_id='{}'",
            who(&w, r)
        ))
    };
    post.receive(&w.k, "ravi@orbitlabs.example", None, "I am away until Monday.", true);
    w.calm().await;
    assert_eq!(heard("m_asha"), 0, "a machine answered");
    post.receive(&w.k, "ravi@orbitlabs.example", None, "Happy to talk on Thursday.", false);
    post.receive(&w.k, "meera@plain.example", None, "Any news?", false);
    w.calm().await;
    assert_eq!((heard("m_asha"), heard("m_vik")), (1, 0), "Vik is not looked after from here yet");
    assert_eq!(
        w.one::<String>(&format!("SELECT state FROM careers_candidates WHERE id='{}'", who(&w, "m_asha"))),
        "replied"
    );
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_todos WHERE kind='reply' AND state='open'"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn going_back_repeats_nothing() {
    let (w, post) = desk().await;
    let (h, cut) = live(&w).await;
    // A day at work here: an email that arrived and was answered, one that got lost on the way, one
    // that is only approved. Gita has been reminded, Vik asked to stop, and a company complained.
    let first = send(&w, "m_asha", "new@orbitlabs.example").await;
    post.loses(true);
    send(&w, "m_asha", "lost@orbitlabs.example").await;
    post.loses(false);
    assert_eq!(left(&post), 2);
    let third =
        w.ok("careers.approach_start", mail(&role(&w, "m_asha"), "third@orbitlabs.example")).await["id"]
            .clone();
    let v = w.ok("outreach.get", json!({"id": third})).await;
    w.ok(
        "careers.approach_approve",
        json!({"sequence_id": third, "step": 1, "fingerprint": v["steps"][0]["fingerprint"]}),
    )
    .await;
    let t1 = w.ok("outreach.get", json!({"id": first})).await["thread_id"].as_str().unwrap().to_string();
    post.receive(&w.k, "new@orbitlabs.example", Some(&t1), "Happy to talk.", false);
    w.calm().await;
    w.ok("careers.candidate_opt_out", json!({"id": who(&w, "m_vik"), "why": "Please stop"})).await;
    w.ok("suppression.add", json!({"value": "angry@else.example", "reason": "Complained."})).await;
    let ws = w.c.workspace().unwrap().to_string();
    w.k.db()
        .write(|tx| Ok(tx.execute("UPDATE careers_candidates SET nudges=3 WHERE ref='m_gita'", [])?))
        .unwrap();
    // An application for Gita went out, and whether it arrived is not known.
    let (gita, job) = (who(&w, "m_gita"), role(&w, "m_gita"));
    let apply = || {
        let (gita, job) = (gita.clone(), job.clone());
        w.k.db().write(move |tx| {
            tx.execute("UPDATE careers_opportunities SET state='working' WHERE id=?", [&job])?;
            Ok(tx.execute("INSERT INTO careers_applications(id,workspace_id,candidate_id,opportunity_id,route,state,pack,fingerprint,created_at,updated_at) SELECT 'app_'||abs(random()),workspace_id,?,?,'board','uncertain','{}','x',1,1 FROM careers_candidates LIMIT 1", [&gita, &job])?)
        })
    };
    apply().unwrap();
    let joined = w.person("Nila Roy", "+447700900144").await;

    // Back. The approved one never leaves, whatever is pressed.
    w.no("careers.cutover_roll_back", json!({"id": cut, "reason": " "})).await;
    w.ok("careers.cutover_roll_back", json!({"id": cut, "reason": "An email went out twice."})).await;
    w.no("careers.cutover_roll_back", json!({"id": cut, "reason": "again"})).await;
    assert_eq!(w.ok("outreach.get", json!({"id": third})).await["state"], "stopped");
    let _ = w.as_(&w.c, "outreach.switch_on", json!({})).await;
    w.calm().await;
    pass(&w, 2 * DAY).await;
    assert_eq!(left(&post), 2);
    for r in ["m_asha", "m_gita"] {
        let id = who(&w, r);
        assert!(w.k.db().read(|c| chausar_careers::out::shut(c, &ws, &id)).unwrap().is_some());
    }

    // A message is being handed over at this very moment: its result has to be known first.
    let set = |s: &str| {
        w.k.db()
            .write(|tx| {
                Ok(tx.execute(
                    "UPDATE outreach_steps SET state=?1 WHERE sequence_id=?2 AND n=1",
                    [s, &first],
                )?)
            })
            .unwrap()
    };
    let dir = empty();
    set("sending");
    let e = w.no("careers.cutover_export", json!({"id": cut, "folder": dir})).await;
    assert!(e.message.contains("still being sent"), "{e:?}");
    set("sent");
    let x = w.ok("careers.cutover_export", json!({"id": cut, "folder": dir})).await;
    w.no("careers.cutover_export", json!({"id": cut, "folder": dir})).await;
    #[cfg(unix)]
    for f in x["files"].as_array().unwrap() {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(f.as_str().unwrap()).unwrap().permissions().mode() & 0o077, 0);
    }

    // Not loaded, or only half: the move is not undone.
    let s = see(&w, &cut).await;
    let e = w.no("careers.cutover_decide", yes(&s, json!({"folder": h.folder()}))).await;
    assert!(e.message.contains("knows everything"), "{e:?}");
    let back = h.copy();
    load(&back, &x["files"]);
    let sizes = |h: &Hermes| {
        [
            ("outbox", "drafts"),
            ("outbox", "replies"),
            ("case", "targets"),
            ("case", "members"),
            ("case", "stage_events"),
            ("resources", "do_not_contact"),
            ("wa", "contacts"),
        ]
        .map(|(f, t)| count(h, f, &format!("SELECT count(*) FROM {t}")))
    };
    let once = sizes(&back);
    load(&back, &x["files"]);
    assert_eq!(sizes(&back), once, "loading twice adds nothing");
    for (file, sql) in [
        ("outbox", "DELETE FROM drafts WHERE lower(to_email)='lost@orbitlabs.example'"),
        ("outbox", "UPDATE drafts SET status='approved' WHERE id=50"),
        ("resources", "DELETE FROM do_not_contact WHERE value='angry@else.example'"),
        ("case", "UPDATE members SET nudges_this_stage=2 WHERE ref='m_gita'"),
        ("wa", "UPDATE contacts SET state='opted_in' WHERE member_ref='m_vik'"),
    ] {
        let half = back.copy();
        half.run(file, sql);
        let e = w
            .no(
                "careers.cutover_decide",
                yes(&s, json!({"folder": half.folder(), "confirmed": ["not_started", "receivers_back"]})),
            )
            .await;
        assert!(e.message.contains("knows everything"), "{sql}: {e:?}");
    }

    // What the old service looks at before it writes to anybody, in its own words.
    let dup = |r: &str, to: &str| {
        count(
            &back,
            "outbox",
            &format!(
                "select count(*) from drafts where member_ref='{r}' and lower(to_email)='{to}' and kind='initial' and status='sent'"
            ),
        )
    };
    for to in ["new@orbitlabs.example", "lost@orbitlabs.example", "ravi@orbitlabs.example"] {
        assert_eq!(dup("m_asha", to), 1, "{to}");
    }
    assert_eq!(
        count(
            &back,
            "outbox",
            "select count(*) from drafts where subject='Product Manager role' and body like 'Hello, I would%' and gmail_id like 'ext_%' and thread_id like 'out_%'"
        ),
        1,
        "so the next one lands in the same conversation"
    );
    assert_eq!(dup("m_asha", "third@orbitlabs.example"), 0, "never left, so it may still be written");
    assert_eq!(count(&back, "outbox", "select count(*) from drafts where status='approved'"), 0);
    assert_eq!(
        count(
            &back,
            "outbox",
            "select count(*) from replies where gmail_id like 'ext_%' and status not in ('new','no_email','failed') and draft_id is not null"
        ),
        1
    );
    let due = |to: &str| {
        count(
            &back,
            "case",
            &format!(
                "select count(*) from targets where ref='m_asha' and lower(email)='{to}' and seq_step=1 and last_sent_at>='2026-01-12'"
            ),
        )
    };
    assert_eq!(
        (due("new@orbitlabs.example"), due("lost@orbitlabs.example")),
        (1, 1),
        "the second email is counted from ours"
    );
    assert_eq!(
        count(&back, "case", "select count(*) from members where ref='m_gita' and nudges_this_stage=3"),
        1
    );
    assert_eq!(
        count(
            &back,
            "case",
            "select count(*) from members where ref='m_vik' and stage='closed' and opted_out_at is not null"
        ),
        1
    );
    assert_eq!(
        count(&back, "wa", "select count(*) from contacts where phone='+447700900109' and state='opted_out'"),
        1
    );
    assert_eq!(
        count(&back, "resources", "select count(*) from do_not_contact where value='angry@else.example'"),
        1
    );
    assert_eq!(
        count(&back, "case", "select count(*) from members where phone='+447700900144' and paused=1"),
        1,
        "{joined}"
    );

    assert_eq!(
        count(
            &back,
            "case",
            "select count(*) from targets where ref='m_gita' and status='sent' and deal_stage='applied'"
        ),
        1,
        "applied for, as far as anybody knows"
    );
    let early = count(&back, "case", "select count(*) from targets where created_at<'2000'");
    assert_eq!(early, 0, "no date from before there were any");

    let done = next(&w, &cut, json!({"folder": back.folder()})).await;
    assert_eq!(done["state"], "rolled_back");
    // Trying again later: what went back does not come in a second time.
    let sends = || w.one::<i64>("SELECT count(*) FROM careers_sends");
    let before = sends();
    bring(&w, &back).await;
    assert_eq!(sends(), before);
    assert!(apply().is_err(), "nor is she applied for a second time");
    assert_eq!(left(&post), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_erased_here_is_left_alone_there() {
    let (w, post) = desk().await;
    let (h, cut) = live(&w).await;
    // An old approval waits over there, and the line had dropped on another email.
    h.put(
        "wa.queue",
        &[("id", n(1)), ("phone", t("+447700900101")), ("status", t("ok")), ("body", t("Hello"))],
    );
    h.put(
        "wa.contacts",
        &[("phone", t("+447700900101")), ("member_ref", t("m_asha")), ("state", t("opted_in"))],
    );
    h.put("case.digest", &[("id", n(1)), ("ref", t("m_gita")), ("kind", t("targets")), ("text", t("{}"))]);
    // Gita's role over there has no address yet. She is written for from here, and an interview for a
    // role the old service never heard of is agreed.
    send(&w, "m_gita", "new@orbitlabs.example").await;
    let gita = who(&w, "m_gita");
    w.k.db().write(|tx| Ok(tx.execute_batch(&format!("CREATE TEMP TABLE o AS SELECT * FROM careers_opportunities WHERE candidate_id='{gita}' LIMIT 1; UPDATE o SET id='opp_later', role_id=NULL, posting_key='later', company='Later Ltd', title='Product Lead', state='interview'; INSERT INTO careers_opportunities SELECT * FROM o; DROP TABLE o;"))?)).unwrap();
    let id = who(&w, "m_asha");
    w.ok("careers.candidate_erase", json!({"id": id, "why": "She asked us to."})).await;
    w.ok("careers.cutover_roll_back", json!({"id": cut, "reason": "Not now."})).await;
    let dir = empty();
    let x = w.ok("careers.cutover_export", json!({"id": cut, "folder": dir})).await;
    let files: String = x["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| std::fs::read_to_string(f.as_str().unwrap()).unwrap())
        .collect();
    assert!(!files.contains("Asha") && !files.contains("+447700900101"), "nothing of hers is written out");
    load(&h, &x["files"]);
    assert_eq!(
        count(
            &h,
            "case",
            "select count(*) from members where ref='m_asha' and stage='closed' and paused=1 and opted_out_at is not null"
        ),
        1
    );
    assert_eq!(
        count(&h, "wa", "select count(*) from contacts where member_ref='m_asha' and state='opted_out'"),
        1
    );
    assert_eq!(count(&h, "wa", "select count(*) from queue where status='ok'"), 0);
    assert_eq!(count(&h, "case", "select count(*) from digest where sent_at is null"), 0);
    assert_eq!(next(&w, &cut, json!({"folder": h.folder()})).await["state"], "rolled_back");
    assert_eq!(
        count(
            &h,
            "case",
            "select count(*) from targets where ref='m_gita' and company='Orbit Labs' and status in ('proposed','approved','drafted')"
        ),
        0,
        "or it would begin with that role again"
    );
    assert_eq!(
        count(
            &h,
            "case",
            "select count(*) from targets where ref='m_gita' and company='Later Ltd' and status='replied' and created_at>'2026-01-10'"
        ),
        1
    );
    assert_eq!(left(&post), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn any_screen_finds_the_comparison_and_the_move_without_their_ids() {
    let (w, _post) = desk().await;
    let none = w.ok("careers.moving", json!({})).await;
    assert!(none["shadow"].is_null() && none["cutover"].is_null(), "{none}");
    let (_h, s) = week(&w).await;
    let v = w.ok("careers.moving", json!({})).await;
    assert_eq!(v["shadow"]["id"], s, "{v}");
    assert_eq!(v["shadow"]["clean_in_a_row"], 7);
    assert!(v["cutover"].is_null());
    let cut = w.ok("careers.cutover_start", json!({})).await["id"].clone();
    let v = w.ok("careers.moving", json!({})).await;
    assert_eq!(v["cutover"]["id"], cut);
    // The same next step, with every sentence to confirm, as the move itself shows.
    assert_eq!(v["cutover"]["next"], see(&w, &cut).await["next"]);
    assert!(!v["cutover"]["next"]["confirm"].as_array().unwrap().is_empty());
    // What the owner looked at is kept, so the next look, on any device, can say what changed.
    assert!(v["cutover"]["seen"].is_null());
    let seen = w.ok("careers.cutover_seen", json!({"id": cut})).await;
    let x = see(&w, &cut).await;
    assert_eq!(x["seen"], seen);
    assert_eq!(
        (x["seen"]["step"].clone(), x["seen"]["checks"].clone()),
        (x["state"].clone(), x["next"]["checks"].clone())
    );
    assert!(
        w.as_(&w.agent("r"), "careers.cutover_seen", json!({"id": cut})).await.is_err(),
        "only the owner"
    );
}
