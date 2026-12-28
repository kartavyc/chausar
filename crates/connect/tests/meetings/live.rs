use super::*;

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
    assert_eq!(s.reads(), reads);

    s.state("in_call_recording", json!([
        {"media_shortcuts":{"transcript":{"status":{"code":"done"},"data":{"download_url":format!("{}/live-captions", s.base)}}}},
        {"media_shortcuts":{"transcript":{"status":{"code":"processing"}}}}
    ]));
    let available = c.call("meetings.transcript", input.clone()).await.unwrap();
    assert_eq!(available["live"], "ready");
    assert_eq!(available["incomplete"], true);
    assert_eq!(available["lines"].as_array().unwrap().len(), 2);
    assert_eq!(available["lines"][0]["name"], "Neel Example");
    assert_eq!(available["lines"][1]["name"], "Ira Example");
    assert!(available["lines"][1]["ask"].is_string());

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
