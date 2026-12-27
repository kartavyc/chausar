//! Exercise the real calendar connector against loopback. No provider account.
#[allow(dead_code)]
#[path = "common/apply.rs"]
mod apply;
mod common;
use apply::{booked, free, slot};
use axum::{Json, Router, extract::State, routing::get};
use chausar_connect::{Hub, adapters::google::GoogleCalendar};
use chausar_kernel::{Actor, Autonomy, Role, Secret, rusqlite::params};
use common::{Make, World};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Remote {
    events: Vec<Value>,
    posts: Vec<Value>,
    removed: Vec<String>,
    reads: usize,
    deny: bool,
    missing_id: bool,
    unavailable: bool,
}
type Fake = Arc<Mutex<Remote>>;
async fn calendars(State(r): State<Fake>) -> Json<Value> {
    let mut r = r.lock().unwrap();
    r.reads += 1;
    Json(json!({"items":[
        {"id":"team","summary":"Team","accessRole":if r.deny{"reader"}else{"writer"},"timeZone":"Asia/Kolkata"},
        {"id":"personal","summary":"Personal","accessRole":"reader"}
    ]}))
}
async fn events(State(r): State<Fake>) -> Json<Value> {
    let mut r = r.lock().unwrap();
    r.reads += 1;
    Json(json!({"items":r.events}))
}
async fn create(State(r): State<Fake>, Json(mut input): Json<Value>) -> Json<Value> {
    let mut r = r.lock().unwrap();
    r.posts.push(input.clone());
    input["id"] = json!(format!("event-{}", r.posts.len()));
    r.events.push(input.clone());
    if r.missing_id { Json(json!({})) } else { Json(input) }
}
async fn lookup(
    State(r): State<Fake>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<Value>, axum::http::StatusCode> {
    let mut r = r.lock().unwrap();
    r.reads += 1;
    if r.unavailable {
        return Err(axum::http::StatusCode::NOT_FOUND);
    }
    let mut event = r.events.iter().find(|e| e["id"] == id).unwrap().clone();
    if event["status"].is_null() {
        event["status"] = json!("confirmed");
    }
    Ok(Json(event))
}
async fn cancel(State(r): State<Fake>, axum::extract::Path(id): axum::extract::Path<String>) -> Json<Value> {
    let mut r = r.lock().unwrap();
    r.events.retain(|e| e["id"] != id);
    r.removed.push(id);
    Json(json!({}))
}
async fn world() -> (World, Fake) {
    world_with_records(false).await
}
async fn world_with_records(business: bool) -> (World, Fake) {
    let remote = Fake::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new()
        .route("/users/me/calendarList", get(calendars))
        .route("/calendars/team/events", get(events).post(create))
        .route("/calendars/team/events/{id}", get(lookup).delete(cancel))
        .route("/calendars/personal/events", get(|| async { Json(json!({"items":[]})) }))
        .with_state(remote.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let hub = Arc::new(Hub::new(vec![Arc::new(GoogleCalendar::new())]));
    hub.set_base("gcal", &base);
    let w = Make { business, calendar: Some(hub), ..Default::default() }.go().await;
    w.c.write(|tx|{
        tx.execute("INSERT INTO connections(id,workspace_id,connector,label,method,state,account,scopes,config,created_at,updated_at)
          VALUES('con_fixture',?,'gcal','Calendar','api_key','ready',?,'[]',?,?,?)",params![
              w.c.workspace()?,json!({"id":"practice","name":"Example","email":"calendar@example.test"}).to_string(),json!({"base_url":base}).to_string(),tx.now,tx.now])?;
        w.k.vault().put(tx,"connection:con_fixture:token",&Secret::new("local-fixture"))
    }).unwrap();
    let calendars = w.ok("calendar.refresh_list", json!({"id":"con_fixture"})).await;
    assert_eq!(calendars.as_array().unwrap().len(), 1);
    assert_eq!(calendars[0]["name"], "Team");
    assert_eq!(remote.lock().unwrap().reads, 1);
    (w, remote)
}
async fn choose(w: &World) -> Value {
    let settings = w.ok("careers.interview_calendar", json!({})).await;
    assert!(settings["selected"].is_null());
    let selected = &settings["calendars"][0];
    let after = w.ok("careers.interview_calendar_save", json!({"choice":selected["fingerprint"]})).await;
    assert_eq!(&after["selected"], selected);
    selected.clone()
}
async fn ready(w: &World) -> Value {
    let p = w.ready("Leela Sen", "+447700900070").await;
    let o = w.chosen(&p, "Orbit Labs").await;
    let s = slot(w, 3, 6);
    free(w, &p, &[&s, &slot(w, 4, 8)]).await;
    booked(w, &o, &s, "email-1").await
}
async fn confirm(w: &World, i: &Value) {
    w.ok("careers.interview_confirm", json!({"id":i["id"]})).await;
    w.calm().await;
}
async fn approval(w: &World, tool: &str, yes: bool) {
    assert_eq!(w.answer(tool, yes).await, 1, "{tool}: {:?}, {:?}", w.waiting(), w.todos("calendar").await);
    w.later(6_000).await;
}
#[tokio::test(flavor = "multi_thread")]
async fn opt_in_is_specific_to_one_workspace_account_and_owner() {
    let (w, r) = world().await;
    let target = choose(&w).await;
    let ws = w.c.workspace().unwrap();
    let op = "careers.interview_calendar_save";
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        assert!(w.at("run", level).call(op, json!({"choice":"local"})).await.is_err());
    }
    let member = w.k.ctx(Actor::Person { device_id: "pair_1".into(), role: Role::Member }, Some(ws));
    assert!(member.call(op, json!({"choice":"local"})).await.is_err());
    let elsewhere = w.k.ctx(Actor::Owner, Some("other"));
    assert!(elsewhere.call(op, json!({"choice":target["fingerprint"]})).await.is_err());
    assert!(elsewhere.call("calendar.refresh_list", json!({"id":"con_fixture"})).await.is_err());
    w.c.write(|tx| {
        tx.execute("UPDATE connections SET orphaned=1", [])?;
        Ok(())
    })
    .unwrap();
    let now = w.ok("careers.interview_calendar", json!({})).await;
    assert_eq!(now["selected"], target);
    assert_eq!(now["calendars"], json!([]));
    assert_eq!(r.lock().unwrap().reads, 1, "nothing was sent");
}
#[tokio::test(flavor = "multi_thread")]
async fn generic_event_only_after_confirmation_and_approval_then_cancel_on_original_account() {
    let (w, r) = world().await;
    choose(&w).await;
    let i = ready(&w).await;
    assert_eq!(r.lock().unwrap().reads, 1);
    confirm(&w, &i).await;
    assert_eq!(r.lock().unwrap().reads, 1, "preview is local");
    let a = w.waiting().into_iter().find(|x| x.1 == "calendar.book").unwrap();
    let detail = w.ok("approvals.get", json!({"id":a.0})).await;
    assert_eq!(detail["effect"], "send");
    assert!(detail["facts"]["shown"].to_string().contains("calendar@example.test"));
    assert!(!detail["input"].to_string().contains("Leela"));
    w.ok("careers.interview_calendar_save", json!({"choice":"local"})).await;
    let w = w.restart().await;
    approval(&w, "calendar.book", true).await;
    let posted = r.lock().unwrap().posts.clone();
    assert_eq!(posted.len(), 1, "{:?}", w.todos("calendar").await);
    assert_eq!(posted[0]["summary"], "Interview");
    assert_eq!(posted[0]["attendees"], json!([]));
    assert!(posted[0]["location"].is_null() && posted[0]["description"].is_null());
    assert!(w.one::<Option<String>>("SELECT calendar_event FROM careers_interviews").is_some());
    let replacement = slot(&w, 4, 8);
    let next=w.ok("careers.interview_reschedule",json!({"id":i["id"],"starts_at":replacement["starts_at"],"ends_at":replacement["ends_at"],"reference":{"source":"email","id":"move1","dated":w.now()}})).await;
    w.calm().await;
    assert!(r.lock().unwrap().removed.is_empty());
    approval(&w, "calendar.cancel", true).await;
    assert_eq!(r.lock().unwrap().removed, ["event-1"]);
    assert_eq!(r.lock().unwrap().posts.len(), 1, "a fresh confirmation is required");
    confirm(&w, &next).await;
    approval(&w, "calendar.book", true).await;
    assert_eq!(r.lock().unwrap().posts.len(), 2);
    w.ok("careers.interview_cancel", json!({"id":next["id"],"why":"role closed"})).await;
    w.calm().await;
    approval(&w, "calendar.cancel", true).await;
    assert_eq!(r.lock().unwrap().removed, ["event-1", "event-2"]);
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM receipts WHERE tool='gcal.delete_event' AND state='confirmed'"),
        2
    );
}
#[tokio::test(flavor = "multi_thread")]
async fn direct_sign_in_does_not_opt_in_and_withdrawal_stops_a_waiting_write() {
    let (w, r) = world().await;
    let i = ready(&w).await;
    confirm(&w, &i).await;
    assert!(w.one::<Option<String>>("SELECT calendar_event FROM careers_interviews").is_some());
    assert!(r.lock().unwrap().posts.is_empty());
    assert_eq!(r.lock().unwrap().reads, 1);
    let (w, r) = world().await;
    choose(&w).await;
    let i = ready(&w).await;
    confirm(&w, &i).await;
    assert!(w.waiting().iter().any(|a| a.1 == "calendar.book"));
    w.ok("careers.interview_cancel", json!({"id":i["id"],"why":"cancelled by employer"})).await;
    w.later(6000).await;
    assert!(!w.waiting().iter().any(|a| a.1 == "calendar.book"));
    assert!(w.todos("calendar").await.is_empty());
    assert_eq!(r.lock().unwrap().reads, 1);
}
#[tokio::test(flavor = "multi_thread")]
async fn a_live_conflict_requires_a_fresh_decision_and_a_changed_event_is_not_removed() {
    let (w, r) = world().await;
    choose(&w).await;
    let i = ready(&w).await;
    confirm(&w, &i).await;
    let stamp =
        |key: &str| chrono::DateTime::from_timestamp_millis(i[key].as_i64().unwrap()).unwrap().to_rfc3339();
    r.lock().unwrap().events.push(json!({"id":"busy","summary":"Busy","start":{"dateTime":stamp("starts_at")},"end":{"dateTime":stamp("ends_at")}}));
    approval(&w, "calendar.book", true).await;
    assert!(r.lock().unwrap().posts.is_empty());
    assert_eq!(w.todos("calendar").await.len(), 1);
    assert!(w.one::<String>("SELECT calendar_error FROM careers_interviews").contains("busy"));
    r.lock().unwrap().events.clear();
    w.ok("careers.interview_calendar_retry", json!({"id":i["id"]})).await;
    w.calm().await;
    assert!(r.lock().unwrap().posts.is_empty());
    approval(&w, "calendar.book", true).await;
    assert_eq!(r.lock().unwrap().posts.len(), 1);
    assert!(w.todos("calendar").await.is_empty());
    w.ok("careers.interview_cancel", json!({"id":i["id"],"why":"role closed"})).await;
    w.calm().await;
    r.lock().unwrap().events[0]["attendees"] = json!([{"email":"person@example.test"}]);
    approval(&w, "calendar.cancel", true).await;
    assert!(r.lock().unwrap().removed.is_empty());
    assert!(w.one::<Option<String>>("SELECT calendar_event FROM careers_interviews").is_some());
    assert_eq!(w.todos("calendar").await.len(), 1);
}
#[tokio::test(flavor = "multi_thread")]
async fn no_write_to_a_read_only_calendar_and_no_local_fallback() {
    let (w, r) = world().await;
    choose(&w).await;
    let i = ready(&w).await;
    confirm(&w, &i).await;
    r.lock().unwrap().deny = true;
    approval(&w, "calendar.book", true).await;
    assert!(r.lock().unwrap().posts.is_empty());
    assert!(w.one::<Option<String>>("SELECT calendar_event FROM careers_interviews").is_none());
    assert_eq!(w.todos("calendar").await.len(), 1);
}
#[tokio::test(flavor = "multi_thread")]
async fn uncertain_response_is_never_posted_twice() {
    let (w, r) = world().await;
    choose(&w).await;
    let i = ready(&w).await;
    confirm(&w, &i).await;
    r.lock().unwrap().missing_id = true;
    approval(&w, "calendar.book", true).await;
    assert_eq!(r.lock().unwrap().posts.len(), 1);
    assert!(w.one::<Option<String>>("SELECT calendar_event FROM careers_interviews").is_none());
    assert_eq!(w.todos("calendar").await.len(), 1);
    r.lock().unwrap().events.clear();
    w.ok("careers.interview_calendar_retry", json!({"id":i["id"]})).await;
    w.calm().await;
    w.answer("calendar.book", true).await;
    w.later(6_000).await;
    assert_eq!(r.lock().unwrap().posts.len(), 1);
    assert!(w.one::<Option<String>>("SELECT calendar_event FROM careers_interviews").is_none());
}
#[tokio::test(flavor = "multi_thread")]
async fn early_confirmation_waits_for_the_old_removal() {
    let (w, r) = world().await;
    choose(&w).await;
    let i = ready(&w).await;
    confirm(&w, &i).await;
    approval(&w, "calendar.book", true).await;
    let replacement = slot(&w, 4, 8);
    let next=w.ok("careers.interview_reschedule",json!({"id":i["id"],"starts_at":replacement["starts_at"],"ends_at":replacement["ends_at"],"reference":{"source":"email","id":"move1","dated":w.now()}})).await;
    confirm(&w, &next).await;
    assert!(!w.waiting().iter().any(|a| a.1 == "calendar.book"));
    assert!(r.lock().unwrap().removed.is_empty());
    approval(&w, "calendar.cancel", true).await;
    assert_eq!(r.lock().unwrap().removed, ["event-1"]);
    approval(&w, "calendar.book", true).await;
    assert_eq!(r.lock().unwrap().posts.len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn direct_checks_keep_comparing_with_the_confirmed_interview_after_sync() {
    let (w, r) = world().await;
    choose(&w).await;
    let i = ready(&w).await;
    confirm(&w, &i).await;
    approval(&w, "calendar.book", true).await;
    let id = w.one::<String>("SELECT calendar_event FROM careers_interviews");
    let original = w.one::<i64>("SELECT starts_at FROM careers_interviews");
    let approvals = w.waiting().len();
    let observations = |w: &World| w.one::<i64>("SELECT COUNT(*) FROM cal_booking_checks");
    for stage in ["matches", "changed", "cancelled"] {
        {
            let mut remote = r.lock().unwrap();
            let entry = &mut remote.events[0];
            match stage {
                "changed" => {
                    entry["start"] = json!({"dateTime":"2027-03-01T09:00:00Z"});
                    entry["end"] = json!({"dateTime":"2027-03-01T09:30:00Z"});
                    entry["attendees"] = json!([{"email":"added@example.test"}]);
                }
                "cancelled" => *entry = json!({"id":"event-1","status":"cancelled"}),
                _ => {}
            }
        }
        for _ in 0..2 {
            w.ok("calendar.sync", json!({})).await;
            let saved = w.ok("calendar.booking_status", json!({"ids":[id]})).await;
            let evidence = w.ok("careers.interviews", json!({"candidate_id":i["candidate_id"]})).await;
            assert_eq!(
                evidence[0]["counts"],
                stage == "matches",
                "sync must flag the conflict before a direct check"
            );
            assert_eq!(evidence[0]["reference"], i["reference"]);
            assert_eq!(evidence[0]["starts_at"], i["starts_at"]);
            assert_eq!(saved[0]["saved_mismatch"], stage != "matches");
            let checked =
                w.ok("calendar.check_booking", json!({"id":id,"version":saved[0]["version"]})).await;
            assert_eq!(checked["last"]["finding"], stage);
            if stage == "changed" {
                assert!(checked["last"]["moved_start"].is_number());
                assert_eq!(checked["last"]["guests_changed"], true);
                assert!(!checked.to_string().contains("added@example.test"));
            }
            assert_eq!(observations(&w), 1);
        }
    }
    assert_eq!(w.one::<i64>("SELECT starts_at FROM careers_interviews"), original);
    assert_eq!(w.one::<String>("SELECT state FROM careers_interviews"), "confirmed");
    assert_eq!(w.waiting().len(), approvals);
    let remote = r.lock().unwrap();
    assert!(remote.removed.is_empty());
    assert_eq!(remote.posts.len(), 1);
}

async fn checked(w: &World, id: &str) -> Value {
    let saved = w.ok("calendar.booking_status", json!({"ids":[id]})).await;
    w.ok("calendar.check_booking", json!({"id":id,"version":saved[0]["version"]})).await
}

async fn totals(w: &World, i: &Value, issue: Option<&str>) {
    let at = i["starts_at"].as_i64().unwrap();
    let args = json!({"candidate_id":i["candidate_id"]});
    let list = w.ok("careers.interviews", args).await;
    let saved = &list[0];
    assert_eq!(saved["reference"], i["reference"]);
    assert_eq!(saved["starts_at"], i["starts_at"]);
    assert_eq!(saved["ends_at"], i["ends_at"]);
    assert_eq!(saved["confirmed_at"], i["confirmed_at"]);
    assert_eq!(saved["calendar_review"], json!(issue), "{saved}");
    assert_eq!(saved["counts"], issue.is_none());
    let n = w.ok("careers.numbers", json!({})).await;
    assert_eq!(n["interviews"], usize::from(issue.is_none()));
    assert_eq!(n["interviews_to_check"], usize::from(issue.is_some()));
    let report = w.ok("careers.report", json!({"candidate_id":i["candidate_id"],"in_week_of":at})).await;
    let owner = w.ok("careers.owner_report", json!({"in_week_of":at})).await;
    for v in [&report, &owner] {
        let sections = v["sections"].as_array().unwrap();
        let section = |title: &str| sections.iter().find(|s| s["title"] == title);
        assert_eq!(section("Interviews").unwrap()["count"], n["interviews"]);
        let check = section("Interviews to check");
        assert_eq!(check.is_some(), issue.is_some());
        if let Some(review) = check {
            assert_eq!(review["count"], 1);
            assert_eq!(review["items"][0]["id"], i["id"]);
            assert_eq!(review["items"][0]["proof"], "email-1");
        }
        assert!(!v["text"].as_str().unwrap().contains("promis"));
    }
    assert_eq!(w.todos("interview_review").await.len(), usize::from(issue.is_some()));
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_terms"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_direct_match_settles_a_conflict_without_changing_the_interview() {
    let (w, r) = world().await;
    choose(&w).await;
    let original = ready(&w).await;
    confirm(&w, &original).await;
    approval(&w, "calendar.book", true).await;
    let i = w.ok("careers.interviews", json!({"candidate_id":original["candidate_id"]})).await[0].clone();
    let event = i["calendar_event"].as_str().unwrap();
    let correct = r.lock().unwrap().events[0].clone();
    totals(&w, &i, None).await;
    let status = w.ok("calendar.booking_status", json!({"ids":[event]})).await;
    let ws = w.c.workspace().unwrap();
    let before = r.lock().unwrap().reads;
    for actor in [Role::Viewer, Role::Member] {
        let c = w.k.ctx(Actor::Person { device_id: "fixture".into(), role: actor }, Some(ws));
        assert!(
            c.call("calendar.check_booking", json!({"id":event,"version":status[0]["version"]}))
                .await
                .is_err()
        );
    }
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        assert!(
            w.at("run", level)
                .call("calendar.check_booking", json!({"id":event,"version":status[0]["version"]}))
                .await
                .is_err()
        );
    }
    assert_eq!(before, r.lock().unwrap().reads);
    r.lock().unwrap().unavailable = true;
    assert_eq!(checked(&w, event).await["last"]["finding"], "unavailable");
    totals(&w, &i, Some("unavailable")).await;
    assert!(w.todos("interview_prep").await.is_empty());
    let task = w.todos("interview_review").await.remove(0);
    w.no("careers.todo_finish", json!({"id":task["id"]})).await;
    w.no("careers.interview_prep", json!({"id":i["id"]})).await;
    {
        let mut fake = r.lock().unwrap();
        fake.unavailable = false;
        fake.events[0]["start"] = json!({"dateTime":"2027-03-01T09:00:00Z"});
        fake.events[0]["end"] = json!({"dateTime":"2027-03-01T09:30:00Z"});
    }
    checked(&w, event).await;
    totals(&w, &i, Some("moved")).await;
    r.lock().unwrap().events[0] = json!({"id":"event-1","status":"cancelled"});
    checked(&w, event).await;
    totals(&w, &i, Some("cancelled")).await;
    {
        let mut fake = r.lock().unwrap();
        fake.events[0] = correct.clone();
        fake.events[0]["attendees"] = json!([{"email":"extra@example.test"}]);
    }
    checked(&w, event).await;
    assert_eq!(w.todos("interview_review").await[0]["id"], task["id"]);
    totals(&w, &i, Some("cancelled")).await;
    // The versioned comparison disappears on edit, then the saved event matches
    // again. Neither a normal sync nor an engine restart resolves the review.
    w.ok("calendar.sync", json!({})).await;
    r.lock().unwrap().events[0] = correct.clone();
    w.ok("calendar.sync", json!({})).await;
    assert_eq!(w.one::<i64>("SELECT count(*) FROM cal_booking_checks"), 0);
    let w = w.restart().await;
    totals(&w, &i, Some("cancelled")).await;
    checked(&w, event).await;
    totals(&w, &i, None).await;
    assert_eq!(w.todos("interview_prep").await.len(), 1);
    assert_eq!(w.one::<String>("SELECT state FROM careers_interviews"), "confirmed");
    assert_eq!(r.lock().unwrap().posts.len(), 1);
    assert!(r.lock().unwrap().removed.is_empty());
    assert!(w.waiting().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn restored_copy_needs_a_fresh_check_and_attendance_is_independent_evidence() {
    let (w, r) = world().await;
    choose(&w).await;
    let original = ready(&w).await;
    confirm(&w, &original).await;
    approval(&w, "calendar.book", true).await;
    let i = w.ok("careers.interviews", json!({"candidate_id":original["candidate_id"]})).await[0].clone();
    let event = i["calendar_event"].as_str().unwrap();
    checked(&w, event).await;
    w.c.write(|tx| {
        tx.execute(
            "INSERT OR REPLACE INTO settings(key,value,updated_at) VALUES('engine.put_back.last',?,?)",
            params![
                json!({"why":"behind","data_from":tx.now-1000,"noticed_at":tx.now,"carried":{}}).to_string(),
                tx.now
            ],
        )?;
        Ok(())
    })
    .unwrap();
    let w = w.restart().await;
    totals(&w, &i, Some("recheck")).await;
    checked(&w, event).await;
    let w = w.restart().await;
    totals(&w, &i, None).await;
    r.lock().unwrap().events[0] = json!({"id":"event-1","status":"cancelled"});
    checked(&w, event).await;
    totals(&w, &i, Some("cancelled")).await;
    w.later(4 * chausar_kernel::DAY).await;
    w.no("careers.interview_outcome", json!({"id":i["id"],"outcome":"unknown"})).await;
    let happened = w.ok("careers.interview_attended", json!({"id":i["id"]})).await;
    assert_eq!(happened["state"], "attended");
    checked(&w, event).await;
    totals(&w, &i, None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dispute_stops_a_pending_preparation_message_and_updates_projected_counts() {
    let (w, r) = world_with_records(true).await;
    choose(&w).await;
    let i = ready(&w).await;
    confirm(&w, &i).await;
    approval(&w, "calendar.book", true).await;
    w.ok(
        "careers.text_save",
        json!({"kind":"interview_prep","text":"Your preparation for {company} is ready."}),
    )
    .await;
    w.o.answers(|_| Ok(json!({"strengths":[],"topics":[]})));
    w.ok("careers.interview_prep", json!({"id":i["id"]})).await;
    w.calm().await;
    let pending = w.waiting().into_iter().find(|x| x.1 == "inbox.send").unwrap();
    let event = w.one::<String>("SELECT calendar_event FROM careers_interviews");
    let correct = r.lock().unwrap().events[0].clone();
    r.lock().unwrap().events[0]["attendees"] = json!([{"email":"added@example.test"}]);
    checked(&w, &event).await;
    w.calm().await;
    let a = w.ok("approvals.get", json!({"id":pending.0})).await;
    assert_eq!(a["state"], "withdrawn");
    assert!(w.o.called("inbox.send").is_empty());
    let check = || async {
        w.ok("objects.query", json!({"type":"interview"})).await["rows"][0]["fields"]["counts"].clone()
    };
    assert_eq!(check().await, false);
    r.lock().unwrap().events[0] = correct;
    checked(&w, &event).await;
    w.calm().await;
    assert_eq!(check().await, true);
    assert!(w.o.called("inbox.send").is_empty());
    assert!(w.waiting().is_empty());
}
