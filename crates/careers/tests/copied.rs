//! A copy of the data put back in the middle of the move: who is served is never concluded from it.
//!
//! The kernel notices a put back and records it (`engine.put_back.last`); here that record is
//! written as the kernel would, so the move's side is tested on its own. The engine walk
//! `tests/engine/restore.py` puts real copies back.

mod common;

use chausar_careers::out::shut;
use chausar_kernel::{DAY, MINUTE};
use common::World;
use common::moves::desk;
use common::post::Post;
use common::switch::{live, see};
use serde_json::{Value, json};

fn who(w: &World, r: &str) -> String {
    w.one(&format!("SELECT id FROM careers_candidates WHERE ref='{r}'"))
}
fn role(w: &World, r: &str) -> String {
    w.one(&format!("SELECT o.id FROM careers_opportunities o JOIN careers_candidates c ON c.id=o.candidate_id WHERE c.ref='{r}' AND o.state IN ('accepted','working') ORDER BY o.created_at LIMIT 1"))
}
fn left(p: &Post) -> usize {
    p.0.lock().unwrap().left.len()
}
async fn pass(w: &World, ms: i64) {
    w.later(ms).await;
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    w.calm().await;
}
async fn approve(w: &World, r: &str, to: &str) -> String {
    let s = w
        .ok("careers.approach_start", json!({"opportunity_id": role(w, r), "email": to, "connection_id": "con_one", "emails": [{"subject": "Product Manager role", "text": "Hello, I would like to talk about the Product Manager role."}]}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let v = w.ok("outreach.get", json!({"id": s})).await;
    w.ok(
        "careers.approach_approve",
        json!({"sequence_id": s, "step": 1, "fingerprint": v["steps"][0]["fingerprint"]}),
    )
    .await;
    s
}
/// What the kernel writes when it notices a copy put back.
fn put_back(w: &World, why: &str) {
    let now = w.now();
    let v = json!({"why": why, "data_from": now - DAY, "had_come_to": now, "noticed_at": now, "carried": {}})
        .to_string();
    w.k.db()
        .write(move |tx| Ok(tx.execute("INSERT INTO settings(key,value,updated_at) VALUES('engine.put_back.last',?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", chausar_kernel::rusqlite::params![v, now])?))
        .unwrap();
}
fn shut_for(w: &World, id: &str) -> Option<&'static str> {
    let ws = w.c.workspace().unwrap().to_string();
    w.k.db().read(|c| shut(c, &ws, id)).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_copy_is_put_back_nobody_is_served_until_the_owner_says_who_is_at_work() {
    let (w, post) = desk().await;
    let (h, cut) = live(&w).await;
    let asha = who(&w, "m_asha");
    // One email approved and gone, one approved and waiting when the copy was taken.
    approve(&w, "m_asha", "new@orbitlabs.example").await;
    pass(&w, 12 * MINUTE).await;
    assert_eq!(left(&post), 1);
    let waiting = approve(&w, "m_asha", "second@orbitlabs.example").await;
    assert!(shut_for(&w, &asha).is_none(), "live, so the door is open");

    put_back(&w, "behind");
    // The owner's waking list can be read: sequences careers starts have no name of their own.
    let ws = w.c.workspace().unwrap().to_string();
    let wake = w.k.db().read(|c| chausar_outreach::waking::waking(c, &ws)).unwrap();
    assert!(wake.iter().any(|x| x.id.ends_with(&waiting) && x.title.starts_with("To ")), "{wake:?}");
    // The owner wakes it without keeping the earlier yes: outreach takes it back, as after a real restore.
    w.k.db()
        .write(|tx| chausar_outreach::waking::wake(tx, &ws, &chausar_kernel::hold::Keep::default()))
        .unwrap();
    // Nothing leaves, nothing new is started, the move takes no step and says why.
    let why = shut_for(&w, &asha).expect("shut after a copy was put back");
    assert!(why.contains("put back from a copy"), "{why}");
    pass(&w, 12 * MINUTE).await;
    assert_eq!(left(&post), 1, "the approved email waiting in the copy did not leave");
    let e = w.no("careers.approach_start", json!({"opportunity_id": role(&w, "m_asha"), "email": "people@orbitlabs.example", "connection_id": "con_one", "emails": [{"subject": "Product Manager role", "text": "Hello, I would like to talk about the Product Manager role."}]})).await;
    assert!(e.message.contains("put back"), "nor is a new one begun: {e:?}");
    let m = w.ok("careers.moving", json!({})).await;
    assert_eq!(m["copy_put_back"], true, "{m}");
    let x = see(&w, &cut).await;
    assert!(
        x["next"]["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["ok"] == false && c["detail"].as_str().is_some_and(|d| d.contains("put back"))),
        "{x:#}"
    );
    let before = x["state"].clone();
    let _ = w
        .as_(
            &w.c,
            "careers.cutover_decide",
            json!({"id": cut, "step": before, "approve": true, "confirmed": ["archive"]}),
        )
        .await;
    assert_eq!(see(&w, &cut).await["state"], before, "no step on a copy");

    // What Chausar knows of both, beside the question. The old service is asked from fresh copies:
    // it still has Asha, and has paused Gita.
    let fresh = h.copy();
    fresh.run("case", "UPDATE members SET paused=1 WHERE ref='m_gita'");
    let a = w.ok("careers.after_copy", json!({"folder": fresh.folder()})).await;
    assert_eq!(a["question_open"], true, "{a:#}");
    assert_eq!(a["old"]["asked"], true, "{a:#}");
    let person = |r: &str| {
        a["people"].as_array().unwrap().iter().find(|p| p["candidate_id"] == who(&w, r)).cloned().unwrap()
    };
    assert_eq!(person("m_asha")["old_paused"], false);
    assert_eq!(person("m_gita")["old_paused"], true);
    assert!(person("m_asha")["last_from_here"].is_i64(), "{a:#}");
    let maybe: Vec<&Value> = a["may_have_been_sent"].as_array().unwrap().iter().collect();
    assert!(maybe.iter().any(|m| m["id"] == waiting && m["kind"] == "email"), "{a:#}");
    // Without a fresh copy the old service cannot be asked, and that is said.
    let blind = w.ok("careers.after_copy", json!({})).await;
    assert_eq!(blind["old"]["asked"], false);
    assert!(blind["old"]["why_not"].as_str().is_some());

    // Only the owner answers.
    assert!(
        w.as_(&w.agent("run_x"), "careers.service_at_work", json!({"service": "chausar"})).await.is_err()
    );
    let s = w.ok("careers.service_at_work", json!({"service": "chausar", "folder": fresh.folder()})).await;
    assert_eq!(s["asked_old"], true, "{s:#}");
    assert!(s["kept_shut"].as_array().unwrap().contains(&json!(asha)), "{s:#}");
    assert!(!s["kept_shut"].as_array().unwrap().contains(&json!(who(&w, "m_gita"))), "{s:#}");
    // What may have left is stopped, listed, and never sent again from here.
    for id in [&waiting] {
        assert_eq!(w.ok("outreach.get", json!({"id": id})).await["state"], "stopped", "{id}");
    }
    let _ = w.as_(&w.c, "outreach.switch_on", json!({})).await;
    pass(&w, DAY).await;
    assert_eq!(left(&post), 1, "never repeated");
    // Asha stays with the old service; Gita is served from here.
    assert!(shut_for(&w, &asha).is_some_and(|y| y.contains("old service still looks after")));
    assert!(shut_for(&w, &who(&w, "m_gita")).is_none());
    assert_eq!(w.ok("careers.moving", json!({})).await["copy_put_back"], false);
    w.no("careers.service_at_work", json!({"service": "old"})).await;

    // The next put back asks again. "On my word" is recorded as such.
    pass(&w, MINUTE).await;
    put_back(&w, "no_mark");
    assert!(shut_for(&w, &who(&w, "m_gita")).is_some());
    let s = w.ok("careers.service_at_work", json!({"service": "chausar"})).await;
    assert_eq!(s["asked_old"], false);
    assert!(s["receipt"].as_str().unwrap().contains("on their word"), "{s:#}");
    assert!(shut_for(&w, &asha).is_none());

    // And the old service at work: nobody here, and whoever it has paused is shown as served by nobody.
    pass(&w, MINUTE).await;
    put_back(&w, "other");
    w.ok("careers.service_at_work", json!({"service": "old", "folder": fresh.folder()})).await;
    assert!(shut_for(&w, &who(&w, "m_gita")).is_some_and(|y| y.contains("old service is at work")));
    let nobody: i64 = w.one(&format!("SELECT count(*) FROM careers_flags WHERE kind='served_by_nobody' AND state='open' AND candidate_id='{}'", who(&w, "m_gita")));
    assert_eq!(nobody, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_put_back_where_the_old_service_never_was_asks_nothing() {
    let w = common::world().await;
    let me = w.person("Nila Roy", "+447700900144").await;
    put_back(&w, "no_mark");
    assert!(shut_for(&w, &me).is_none());
    w.no("careers.service_at_work", json!({"service": "chausar"})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_of_a_put_back_that_cannot_be_read_still_shuts_the_door() {
    let (w, _post) = desk().await;
    let (_h, _cut) = live(&w).await;
    let asha = who(&w, "m_asha");
    let now = w.now();
    w.k.db()
        .write(move |tx| Ok(tx.execute("INSERT INTO settings(key,value,updated_at) VALUES('engine.put_back.last','{\"why\":\"someday\",\"noticed_at\":null}',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [now])?))
        .unwrap();
    assert!(shut_for(&w, &asha).is_some());
    w.ok("careers.service_at_work", json!({"service": "chausar"})).await;
    assert!(shut_for(&w, &asha).is_none());
}
