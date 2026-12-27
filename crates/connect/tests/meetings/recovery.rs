//! A dropped acknowledgement may leave a real participant in the room for an hour.
//! Exercise the actual receipt machine, including Activity decisions, across restarts.
use super::*;
use chausar_kernel::{Dispatch, external};
use sha2::{Digest, Sha256};

async fn restart(old: Kernel) -> (Kernel, Ctx) {
    let home = testkit::power_cut(&old).home(&old).await;
    let k = testkit::open(home, old.clock().clone(), vec![Box::new(chausar_connect::Connect::default())]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    (k, c)
}

fn receipt(c: &Ctx, target: &Value) -> external::Receipt {
    c.read(|db| external::get(db, target["id"].as_str().unwrap())).unwrap()
}

async fn missed(c: &Ctx, s: &Script, meeting: &Value) -> Value {
    let request = approved(c, meeting).await;
    s.answer(StatusCode::BAD_GATEWAY, json!({"echo":INVITE}));
    let err = c.call("meetings.join", request).await.unwrap_err();
    assert_eq!(err.code, Code::Uncertain);
    let id = err.data.unwrap()["receipt_id"].clone();
    let metadata = s.post(0).1["metadata"].clone();
    *s.status.lock().unwrap() = json!({"id":BOT,"metadata":metadata,"bot_name":"Chausar (taking notes)",
        "meeting_url":{"platform":"zoom","meeting_id":"123456789","meeting_password":"privateExample"},
        "status_changes":[{"code":"ready"},{"code":"in_waiting_room"}],
        "recordings":[{"media_shortcuts":{"transcript":{"status":{"code":"done"},
            "data":{"download_url":"https://untrusted.invalid/never?signature=privateDownload"}}}}]});
    json!({"id":id,"bot":BOT})
}

#[tokio::test]
async fn activity_done_recovery_departure_and_another_visit_across_restarts() {
    let (k, c, s, mut meeting) = setup().await;
    let stale = approved(&c, &meeting).await;
    let target = missed(&c, &s, &meeting).await;
    let id = json!({"id":target["id"]});
    c.call("receipts.settle", json!({"id":target["id"],"happened":true})).await.unwrap();
    assert!(receipt(&c, &target).response.is_none());
    let (k, c) = restart(k).await;
    for op in ["meetings.status", "meetings.leave"] {
        assert!(c.call(op, id.clone()).await.is_err());
    }
    assert!(c.call("meetings.review", meeting.clone()).await.is_err());
    let (a, b) = tokio::join!(
        c.call("meetings.reconcile", target.clone()),
        c.call("meetings.reconcile", target.clone())
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let visit = a.or(b).unwrap();
    assert_eq!(visit["bot"], BOT);
    assert_eq!(visit["id"], target["id"]);
    assert_eq!(receipt(&c, &target).attempts, 1);
    assert_eq!(receipt(&c, &target).response, Some(json!({"bot":BOT})));
    assert!(c.call("meetings.reconcile", json!({"id":target["id"],"bot":NEXT})).await.is_err());
    assert_eq!(s.count(), 1);
    let (k, c) = restart(k).await;
    assert_eq!(c.call("meetings.list", json!({})).await.unwrap(), json!([visit]));
    let status = c.call("meetings.status", id.clone()).await.unwrap();
    assert_eq!(status["phase"], "waiting");
    assert_eq!(status["can_leave"], true);
    assert!(c.call("meetings.review", meeting.clone()).await.is_err());
    s.answer(StatusCode::OK, json!({}));
    c.call("meetings.leave", id.clone()).await.unwrap();
    assert_eq!(s.post(1).0, format!("/api/v1/bot/{BOT}/leave_call/"));
    assert!(c.call("meetings.review", meeting.clone()).await.is_err());
    s.state("call_ended", json!([]));
    assert!(c.call("meetings.review", meeting.clone()).await.is_err(), "Check status first");
    let left = c.call("meetings.status", id.clone()).await.unwrap();
    assert_eq!(left["phase"], "left");
    assert_eq!(left["can_leave"], false);
    assert_eq!(receipt(&c, &target).response, Some(json!({"bot":BOT,"terminal":"left"})));
    assert!(c.call("meetings.join", stale).await.is_err());
    let old_account = approved(&c, &meeting).await;
    c.call("connections.remove", json!({"id":meeting["connection_id"]})).await.unwrap();
    let (k, c) = restart(k).await;
    let history = c.call("meetings.list", json!({})).await.unwrap();
    assert_eq!(history[0]["terminal"], "left");
    let next =
        connect(&c, "recall", json!({"token":KEY,"region":"local-test"}), json!({"base_url":s.base})).await;
    assert_ne!(meeting["connection_id"], next);
    meeting["connection_id"] = json!(next);
    meeting["link"] = json!("https://zoom.us/j/123456789?pwd=freshExample");
    let before = s.reads();
    assert!(c.call("meetings.join", old_account).await.is_err());
    let fresh = approved(&c, &meeting).await;
    for flag in ["everyone_agreed", "confirm_cost"] {
        let mut missing = fresh.clone();
        missing[flag] = json!(false);
        assert_eq!(c.call("meetings.join", missing).await.unwrap_err().code, Code::Denied);
    }
    s.answer(StatusCode::CREATED, json!({"id":NEXT}));
    let (a, b) = tokio::join!(c.call("meetings.join", fresh.clone()), c.call("meetings.join", fresh.clone()));
    let again = a.or(b).unwrap();
    assert_ne!(again["id"], visit["id"]);
    assert_eq!(again["bot"], NEXT);
    assert_eq!(s.reads(), before, "no credential check of the earlier visit");
    assert_ne!(s.post(0).1["metadata"], s.post(2).1["metadata"]);
    assert!(c.call("meetings.join", fresh).await.is_err());
    s.state("in_call_recording", json!([]));
    s.status.lock().unwrap()["id"] = json!(NEXT);
    let status = c.call("meetings.status", json!({"id":again["id"]})).await.unwrap();
    assert_eq!(status["phase"], "recording");
    assert_eq!(s.reads.lock().unwrap().last().unwrap(), &format!("/api/v1/bot/{NEXT}/"));
    assert_eq!(s.count(), 3, "two creates and one departure");
    assert_eq!(s.post(0).0, "/api/v1/bot/");
    assert_eq!(s.post(2).0, "/api/v1/bot/");
    for text in [KEY, "zoom.us/", "fictionalPasscode", "privateExample", "privateDownload", "freshExample"] {
        assert!(!in_db(&k, text));
    }
    k.shutdown().await;
}

#[tokio::test]
async fn uncertain_needs_the_exact_room_visit_owner_and_provider_record() {
    let (k, c, s, meeting) = setup().await;
    assert_eq!(k.ops().get("meetings.reconcile").unwrap().spec.effect, Effect::Fetch);
    let target = missed(&c, &s, &meeting).await;
    let source = s.status.lock().unwrap().clone();
    let before = s.reads();
    for bot in ["", "00000000-0000-0000-0000-000000000000", INVITE, "not-an-id"] {
        assert!(c.call("meetings.reconcile", json!({"id":target["id"],"bot":bot})).await.is_err());
    }
    for actor in other_actors(&k, &c) {
        assert!(actor.call("meetings.reconcile", target.clone()).await.is_err());
    }
    let other = k.ctx(Actor::Owner, Some("different"));
    assert_eq!(other.call("meetings.reconcile", target.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(s.reads(), before);
    for (field, wrong) in [
        ("id", json!(NEXT)),
        ("meeting_url", json!("https://zoom.us/j/123456780?pwd=privateExample")),
        ("meeting_url", json!({"platform":"google_meet","meeting_id":"123456789"})),
        ("meeting_url", Value::Null),
        ("metadata", json!({"chausar_visit":"another-attempt"})),
        ("metadata", Value::Null),
        ("status_changes", Value::Null),
    ] {
        let mut bad = source.clone();
        bad[field] = wrong;
        *s.status.lock().unwrap() = bad;
        let e = c.call("meetings.reconcile", target.clone()).await.unwrap_err();
        assert!(!format!("{e:?}").contains("privateExample"));
        assert_eq!(receipt(&c, &target).state, external::ReceiptState::Uncertain);
        assert!(receipt(&c, &target).response.is_none());
        assert_eq!(c.call("meetings.review", meeting.clone()).await.unwrap_err().code, Code::Uncertain);
    }
    *s.status.lock().unwrap() = source;
    let v = c.call("meetings.reconcile", target.clone()).await.unwrap();
    assert_eq!(v["bot"], BOT);
    assert_eq!(receipt(&c, &target).state, external::ReceiptState::Confirmed);
    assert!(receipt(&c, &target).error.is_none());
    assert_eq!(s.count(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn in_flight_recovery_cannot_overwrite_an_owner_decision_or_a_key_repair() {
    for repair in [false, true] {
        let (k, c, s, meeting) = setup().await;
        let stale = approved(&c, &meeting).await;
        let target = missed(&c, &s, &meeting).await;
        let pause = Arc::new(PendingRead::default());
        *s.pause.lock().unwrap() = Some(pause.clone());
        let change = async {
            tokio::time::timeout(std::time::Duration::from_secs(10), pause.started.notified()).await.unwrap();
            if repair {
                let cid = meeting["connection_id"].as_str().unwrap();
                k.db()
                    .write(|tx| {
                        k.vault().put(
                            tx,
                            &format!("connection:{cid}:token"),
                            &Secret::new("fictional-second-account"),
                        )
                    })
                    .unwrap();
            } else {
                c.call("receipts.settle", json!({"id":target["id"],"happened":false})).await.unwrap();
            }
            pause.resume.notify_one();
        };
        let (answer, _) = tokio::join!(c.call("meetings.reconcile", target.clone()), change);
        assert!(answer.is_err());
        assert!(receipt(&c, &target).response.is_none());
        let before = s.reads();
        assert!(c.call("meetings.reconcile", target.clone()).await.is_err());
        assert_eq!(s.reads(), before);
        assert!(c.call("meetings.join", stale).await.is_err());
        if repair {
            assert_eq!(receipt(&c, &target).state, external::ReceiptState::Uncertain);
            assert!(c.call("meetings.review", meeting).await.is_err());
        } else {
            assert_eq!(receipt(&c, &target).state, external::ReceiptState::NotDone);
            assert!(c.call("meetings.review", meeting).await.is_ok());
        }
        assert_eq!(s.count(), 1);
        k.shutdown().await;
    }
}

#[tokio::test]
async fn leave_ack_unknown_or_missing_credentials_never_prove_departure() {
    let (k, c, s, mut meeting) = setup().await;
    let v = c.call("meetings.join", approved(&c, &meeting).await).await.unwrap();
    let id = json!({"id":v["id"]});
    s.answer(StatusCode::OK, json!({"accepted":true}));
    c.call("meetings.leave", id.clone()).await.unwrap();
    for code in ["ready", "in_waiting_room", "recording_permission_denied", "new_provider_state"] {
        s.state(code, json!([]));
        let status = c.call("meetings.status", id.clone()).await.unwrap();
        assert_eq!(status["leave_requested"], true);
        assert!(c.call("meetings.review", meeting.clone()).await.is_err());
    }
    c.call("connections.remove", json!({"id":meeting["connection_id"]})).await.unwrap();
    let next =
        connect(&c, "recall", json!({"token":KEY,"region":"local-test"}), json!({"base_url":s.base})).await;
    meeting["connection_id"] = json!(next);
    s.state("done", json!([]));
    assert!(c.call("meetings.status", id).await.is_err());
    assert!(c.call("meetings.review", meeting).await.is_err());
    assert_eq!(s.count(), 2);
    k.shutdown().await;
}

#[tokio::test]
async fn legacy_owner_reference_requires_independent_evidence_and_no_reuse() {
    let (k, c, s, meeting) = setup().await;
    let room = hex::encode(Sha256::digest(json!([c.workspace().unwrap(), "Zoom", "123456789"]).to_string()));
    let request = json!({"room":room,"platform":"Zoom","connection_id":meeting["connection_id"],
        "region":"local-test","everyone_agreed":true,"confirm_cost":true});
    let result = c
        .external(
            "meetings.join",
            &format!("meeting:join:{room}:first"),
            "Previous visit",
            request,
            || async { Dispatch::Unknown("Lost response".into()) },
        )
        .await;
    let id = result.unwrap_err().data.unwrap()["receipt_id"].clone();
    c.call("receipts.settle", json!({"id":id,"happened":true})).await.unwrap();
    let target = json!({"id":id,"bot":BOT});
    s.state("done", json!([]));
    assert!(c.call("meetings.reconcile", target.clone()).await.is_err());
    {
        let mut record = s.status.lock().unwrap();
        record["bot_name"] = json!("Chausar (taking notes)");
        record["created_at"] = json!("2026-01-03T04:30:02Z");
    }
    assert!(c.call("meetings.reconcile", target.clone()).await.is_err());
    s.status.lock().unwrap()["created_at"] = json!("2026-01-05T04:30:02Z");
    let v = c.call("meetings.reconcile", target).await.unwrap();
    assert_eq!(v["terminal"], "finished");
    assert_eq!(s.count(), 0);
    // A stale create acknowledgement for a different visit is not a usable ID.
    let request = approved(&c, &meeting).await;
    assert_eq!(c.call("meetings.join", request).await.unwrap_err().code, Code::Uncertain);
    assert_eq!(s.count(), 1);
    let pending = c.call("meetings.list", json!({})).await.unwrap()[0].clone();
    assert!(pending["bot"].is_null());
    s.status.lock().unwrap()["metadata"] = s.post(0).1["metadata"].clone();
    assert!(c.call("meetings.reconcile", json!({"id":pending["id"],"bot":BOT})).await.is_err());
    assert!(c.call("meetings.review", meeting).await.is_err());
    k.shutdown().await;
}

#[tokio::test]
async fn stale_status_and_a_pre_upgrade_review_cannot_revive_or_replace_the_participant() {
    let (k, c, s, meeting) = setup().await;
    let mut old = approved(&c, &meeting).await;
    let visit = c.call("meetings.join", old.clone()).await.unwrap();
    let id = json!({"id":visit["id"]});
    // Reproduce exactly what an older running client could hold while this bot was still active.
    let cid = meeting["connection_id"].as_str().unwrap();
    let (_, rev) =
        c.read(|db| k.vault().versioned_in(db, &format!("connection:{cid}:token"))).unwrap().unwrap();
    let mut request = receipt(&c, &id).request;
    let mut body = s.post(0).1;
    for field in ["binding", "visit"] {
        request.as_object_mut().unwrap().remove(field);
    }
    body.as_object_mut().unwrap().remove("metadata");
    let key = format!("meeting:join:{}:{}", request["room"].as_str().unwrap(), visit["id"].as_str().unwrap());
    old["review"] = json!(hex::encode(Sha256::digest(json!([rev, key, request, body]).to_string())));
    s.state("done", json!([]));
    s.status.lock().unwrap()["meeting_url"] = json!("https://zoom.us/j/777123456");
    assert!(c.call("meetings.status", id.clone()).await.is_err());
    assert!(c.call("meetings.review", meeting.clone()).await.is_err());
    s.state("in_call_recording", json!([]));
    let pause = Arc::new(PendingRead::default());
    *s.pause.lock().unwrap() = Some(pause.clone());
    let finish = async {
        tokio::time::timeout(std::time::Duration::from_secs(10), pause.started.notified()).await.unwrap();
        s.state("done", json!([]));
        assert_eq!(c.call("meetings.status", id.clone()).await.unwrap()["phase"], "finished");
        pause.resume.notify_one();
    };
    let (late, _) = tokio::join!(c.call("meetings.status", id.clone()), finish);
    assert!(late.is_err());
    assert_eq!(receipt(&c, &id).response.unwrap()["terminal"], "finished");
    assert!(c.call("meetings.leave", id).await.is_err());
    assert_eq!(c.call("meetings.join", old).await.unwrap_err().code, Code::Conflict);
    assert!(c.call("meetings.review", meeting).await.is_ok());
    assert_eq!(s.count(), 1);
    k.shutdown().await;
}
