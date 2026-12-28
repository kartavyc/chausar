use super::*;

fn captions(s: &Script, query: &str) -> Value {
    json!({"id":"sample-recording","media_shortcuts":{"transcript":{"id":"sample-transcript",
        "status":{"code":"done"},"data":{"download_url":format!("{}/live-captions{query}",s.base)}}}})
}

#[tokio::test]
async fn live_captions_are_owner_readable_in_order_and_stop_during_leave() {
    let (k, c, s, meeting) = setup().await;
    let visit = c.call("meetings.join", approved(&c, &meeting).await).await.unwrap();
    let id = json!({"id":visit["id"]});
    s.state("in_call_recording", json!([]));
    let status = c.call("meetings.status", id.clone()).await.unwrap();
    let input = json!({"id":visit["id"],"live_review":status["reply_review"]});
    let pending = c.call("meetings.transcript", input.clone()).await.unwrap();
    assert_eq!(pending, json!({"live":"pending","lines":[],"incomplete":false}));

    let mut other = input.clone();
    other["live_review"] = json!("another visit");
    let reads = s.reads();
    assert_eq!(c.call("meetings.transcript", other).await.unwrap_err().code, Code::Conflict);
    let other_workspace = k.ctx(Actor::Owner, Some("other"));
    assert_eq!(
        other_workspace.call("meetings.transcript", input.clone()).await.unwrap_err().code,
        Code::NotFound
    );
    for actor in other_actors(&k, &c) {
        assert!(actor.call("meetings.transcript", input.clone()).await.is_err());
    }
    assert_eq!(s.reads(), reads);

    let processing = json!({"media_shortcuts":{"transcript":{"status":{"code":"processing"}}}});
    s.state("in_call_recording", json!([captions(&s, ""), processing]));
    let available = c.call("meetings.transcript", input.clone()).await.unwrap();
    assert_eq!(available["live"], "ready");
    assert_eq!(available["incomplete"], true);
    assert_eq!(available["lines"].as_array().unwrap().len(), 2);
    assert_eq!(available["lines"][0]["name"], "Neel Example");
    assert_eq!(available["lines"][1]["name"], "Ira Example");
    assert!(available["lines"][1]["ask"].is_string());

    s.state("in_call_recording", json!([captions(&s, "?order=updated"), processing]));
    let updated = c.call("meetings.transcript", input.clone()).await.unwrap();
    assert_eq!(updated["lines"].as_array().unwrap().len(), 3);
    assert_eq!(updated["lines"][1]["ask"], available["lines"][1]["ask"]);
    assert_ne!(updated["lines"][2]["ask"], updated["lines"][1]["ask"]);

    let pause = Arc::new(PendingRead::default());
    *s.pause_captions.lock().unwrap() = Some(pause.clone());
    let loading = c.call("meetings.transcript", input.clone());
    let leave = async {
        pause.started.notified().await;
        s.answer(StatusCode::OK, json!({}));
        let left = c.call("meetings.leave", id.clone()).await;
        pause.resume.notify_one();
        left.unwrap();
    };
    let (late, ()) = tokio::join!(loading, leave);
    assert_eq!(late.unwrap_err().code, Code::Conflict);
    assert_eq!(s.count(), 2, "only join and leave reach the provider as writes");
    assert!(!in_db(&k, "Chausar, when?"));

    s.state("done", json!([]));
    c.call("meetings.status", id).await.unwrap();
    s.answer(StatusCode::CREATED, json!({"id":NEXT}));
    let next = c.call("meetings.join", approved(&c, &meeting).await).await.unwrap();
    *s.status.lock().unwrap() =
        json!({"id":NEXT,"status_changes":[{"code":"in_call_recording"}],"recordings":[]});
    let status = c.call("meetings.status", json!({"id":next["id"]})).await.unwrap();
    let next = c
        .call("meetings.transcript", json!({"id":next["id"],"live_review":status["reply_review"]}))
        .await
        .unwrap();
    assert_eq!(next, pending);
    assert_eq!(c.call("meetings.transcript", input).await.unwrap_err().code, Code::Conflict);
    k.shutdown().await;
}

#[tokio::test]
async fn a_caption_download_cannot_finish_after_the_original_key_changes() {
    let (k, c, s, meeting) = setup().await;
    let visit = c.call("meetings.join", approved(&c, &meeting).await).await.unwrap();
    s.state("done", json!([captions(&s, "")]));
    let pause = Arc::new(PendingRead::default());
    *s.pause_captions.lock().unwrap() = Some(pause.clone());
    let download = c.call("meetings.transcript", json!({"id":visit["id"]}));
    let replace_key = async {
        pause.started.notified().await;
        let cid = meeting["connection_id"].as_str().unwrap();
        k.db()
            .write(|tx| {
                k.vault().put(tx, &format!("connection:{cid}:token"), &Secret::new("another-fake-key"))
            })
            .unwrap();
        pause.resume.notify_one();
    };
    let (late, ()) = tokio::join!(download, replace_key);
    assert_eq!(late.unwrap_err().code, Code::Conflict);
    assert!(!in_db(&k, "Chausar, when?"));
    k.shutdown().await;
}

#[tokio::test]
async fn a_workspace_hold_blocks_legacy_captions_and_invalidates_in_flight_reads() {
    let (k, c, s, meeting) = setup().await;
    let visit = c.call("meetings.join", approved(&c, &meeting).await).await.unwrap();
    let id = json!({"id":visit["id"]});
    let mut second = captions(&s, "?order=updated");
    second["id"] = json!("second-sample-recording");
    s.state("in_call_recording", json!([captions(&s, ""), second]));
    let status = c.call("meetings.status", id.clone()).await.unwrap();
    let input = json!({"id":visit["id"],"live_review":status["reply_review"]});
    assert_eq!(c.call("meetings.transcript", input.clone()).await.unwrap()["live"], "ready");

    let hold = || {
        k.db()
            .write(|tx| chausar_kernel::hold::put(tx, c.workspace()?, chausar_kernel::hold::Why::Arrived))
            .unwrap();
    };
    let lift = || k.db().write(|tx| chausar_kernel::hold::lift(tx, c.workspace()?)).unwrap();
    for (stage, request) in [(&s.pause, &input), (&s.pause_captions, &input), (&s.pause_captions, &id)] {
        let pause = Arc::new(PendingRead::default());
        *stage.lock().unwrap() = Some(pause.clone());
        let loading = c.call("meetings.transcript", request.clone());
        let round_trip = async {
            pause.started.notified().await;
            let reads = s.reads();
            hold();
            for request in [input.clone(), id.clone()] {
                assert_eq!(c.call("meetings.transcript", request).await.unwrap_err().code, Code::Conflict);
            }
            lift();
            pause.resume.notify_one();
            reads
        };
        let (late, reads) = tokio::join!(loading, round_trip);
        assert_eq!(late.unwrap_err().code, Code::Conflict);
        assert_eq!(s.reads(), reads, "a stale read must stop before its next provider request");
    }
    assert_eq!(c.call("meetings.transcript", input).await.unwrap()["live"], "ready");
    k.shutdown().await;
}

#[tokio::test]
async fn a_legacy_live_download_cannot_outlast_recording_denial_or_restart() {
    let (k, c, s, meeting) = setup().await;
    let visit = c.call("meetings.join", approved(&c, &meeting).await).await.unwrap();
    let id = json!({"id":visit["id"]});
    s.state("in_call_recording", json!([captions(&s, "")]));
    let record = s.status.lock().unwrap().clone();
    let status = c.call("meetings.status", id.clone()).await.unwrap();
    let input = json!({"id":visit["id"],"live_review":status["reply_review"]});
    let pause = Arc::new(PendingRead::default());
    *s.pause_captions.lock().unwrap() = Some(pause.clone());
    let loading = c.call("meetings.transcript", input.clone());
    let deny = async {
        pause.started.notified().await;
        s.state("recording_permission_denied", json!([]));
        let current = c.call("meetings.status", id).await.unwrap();
        assert_eq!(current["phase"], "denied");
        *s.status.lock().unwrap() = record;
        pause.resume.notify_one();
    };
    let (late, ()) = tokio::join!(loading, deny);
    assert_eq!(late.unwrap_err().code, Code::Conflict);

    let home = testkit::power_cut(&k).home(&k).await;
    let restarted =
        testkit::open(home, k.clock().clone(), vec![Box::new(chausar_connect::Connect::default())]);
    restarted.start().await.unwrap();
    let reads = s.reads();
    let c = testkit::owner(&restarted);
    assert_eq!(c.call("meetings.transcript", input).await.unwrap_err().code, Code::Conflict);
    assert_eq!(s.reads(), reads);
    restarted.shutdown().await;
}
