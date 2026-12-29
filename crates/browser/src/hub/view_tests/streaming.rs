use super::*;

async fn cast(k: &Kernel, t: &LiveTab, n: usize, data: &str) {
    let ev = CdpEvent {
        session: Some(t.session.clone()),
        method: "Page.screencastFrame".into(),
        params: json!({"sessionId": n, "data":data, "metadata":{
            "timestamp":wall() as f64 / 1000.0 + 1.0 + n as f64 * 0.001,
            "deviceWidth":VIEW_W, "deviceHeight":VIEW_H
        }}),
    };
    handle(
        k,
        &Hub::of(k).unwrap(),
        &t.profile_id,
        &t.workspace_id,
        &t.cdp,
        std::path::Path::new("."),
        &mut HashMap::new(),
        ev,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn a_stationary_page_does_not_queue_duplicate_frames() {
    let (k, page, t, _) = watched().await;
    let mut stalled = k.signals();
    for n in 0..200 {
        cast(&k, &t, n, "same").await;
    }
    assert_eq!(lock(&page.calls).iter().filter(|m| *m == "Page.screencastFrameAck").count(), 200);
    let frames = std::iter::from_fn(|| stalled.try_recv().ok()).filter(|s| s.kind == "frame").count();
    assert_eq!(frames, 1);
}

fn connected(k: &Kernel) -> (Ctx, CancellationToken) {
    let closed = CancellationToken::new();
    let connection = chausar_kernel::kernel::ClientConnection::new(closed.clone());
    (testkit::owner(k).with_remote_origin(true).with_client_connection(connection), closed)
}

fn start(viewer: &str) -> Value {
    json!({"tab":"one","viewer":viewer,"on":true})
}

fn next(viewer: &str, after: &Value) -> Value {
    json!({"tab":"one","viewer":viewer,"on":true,"after":after})
}

fn stop(viewer: &str) -> Value {
    json!({"tab":"one","viewer":viewer,"on":false})
}

const WATCH: &str = "browser.watch";

#[tokio::test]
async fn a_stalled_viewer_skips_superseded_frames_without_blocking_another_connection() {
    let (k, page, t, _) = watched().await;
    let (slow, closed) = connected(&k);
    let (fast, _) = connected(&k);
    fast.call(WATCH, json!({"tab":"one","on":false})).await.unwrap();
    lock(&page.calls).clear();
    let mut signals = k.signals();
    let first = slow.call(WATCH, start("slow")).await.unwrap();
    assert_eq!(first["frame"]["data"], "picture");
    assert_eq!(fast.call(WATCH, start("fast")).await.unwrap(), first);
    assert_eq!(t.watching.load(Ordering::SeqCst), 2);
    assert_eq!(lock(&page.calls).iter().filter(|m| *m == "Page.startScreencast").count(), 1);
    assert_eq!(lock(&page.calls).iter().filter(|m| *m == "Page.captureScreenshot").count(), 1);

    let waiting = fast.call(WATCH, next("fast", &first["serial"]));
    tokio::pin!(waiting);
    assert!(futures::poll!(&mut waiting).is_pending());
    assert!(fast.call(WATCH, next("fast", &first["serial"])).await.is_err());
    for n in 0..200 {
        cast(&k, &t, n, &format!("frame-{n}")).await;
    }
    let current = waiting.await.unwrap();
    assert_eq!(current["frame"]["data"], "frame-199");
    assert_eq!(slow.call(WATCH, next("slow", &first["serial"])).await.unwrap(), current);
    assert!(std::iter::from_fn(|| signals.try_recv().ok()).all(|s| s.kind != "frame"));
    assert!(fast.call(WATCH, next("slow", &json!(0))).await.is_err());
    assert!(fast.call(WATCH, stop("slow")).await.is_err());
    let input = |viewer: &str| {
        json!({"tab":"one","viewer":viewer,
        "document":first["frame"]["document"],"events":[mouse("mousePressed")]})
    };
    assert!(fast.call(USE, input("slow")).await.is_err());
    closed.cancel();
    assert!(slow.call(USE, input("slow")).await.is_err());
    assert!(slow.call(WATCH, next("slow", &json!(0))).await.is_err());
    assert!(lock(&page.input).is_empty());

    // A parked read never owns the dispatch lock. An owner can still take the page.
    let parked = fast.call(WATCH, next("fast", &current["serial"]));
    tokio::pin!(parked);
    assert!(futures::poll!(&mut parked).is_pending());
    fast.call("browser.take", json!({"tab":"one"})).await.unwrap();
    assert!(fast.call("browser.input", input("fast")).await.is_err());
    let fresh = parked.await.unwrap();
    assert_ne!(fresh["frame"]["document"], current["frame"]["document"]);
    let mut packet = input("fast");
    packet["document"] = fresh["frame"]["document"].clone();
    let mut unbound = packet.clone();
    unbound["document"] = Value::Null;
    assert!(fast.call("browser.input", unbound).await.is_err());
    fast.call("browser.input", packet.clone()).await.unwrap();
    fast.call(WATCH, stop("fast")).await.unwrap();
    assert!(fast.call("browser.input", packet).await.is_err());
    assert_eq!(lock(&page.input).len(), 1);

    // No 'off' from the lost socket. The new one has independent cleanup.
    let (new, _) = connected(&k);
    new.call(WATCH, start("reconnected")).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while t.watching.load(Ordering::SeqCst) != 1 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    new.call(WATCH, stop("reconnected")).await.unwrap();
    assert_eq!(t.watching.load(Ordering::SeqCst), 0);
    assert!(!t.has_picture());
    assert_eq!(lock(&page.calls).last().unwrap(), "Page.stopScreencast");
}

#[tokio::test]
async fn a_parked_watch_cannot_turn_into_a_private_capture_or_an_action() {
    let (k, page, t, _) = watched().await;
    let (remote, _) = connected(&k);
    let owner = testkit::owner(&k);
    let first = remote.call(WATCH, start("slow")).await.unwrap();
    let parked = remote.call(WATCH, next("slow", &first["serial"]));
    tokio::pin!(parked);
    assert!(futures::poll!(&mut parked).is_pending());
    let tab = json!({"tab":"one"});
    owner.call("browser.ask_person", json!({"tab":"one","reason":"Check this page"})).await.unwrap();
    assert!(parked.await.is_err());
    let mut signals = k.signals();
    owner.call("browser.take", tab.clone()).await.unwrap();
    lock(&page.calls).clear();
    cast(&k, &t, 0, "private marker").await;
    assert!(!t.has_picture());
    assert!(remote.call(WATCH, start("late")).await.is_err());
    assert!(owner.call(WATCH, start("late")).await.is_err());
    assert!(
        remote
            .call(
                "browser.input",
                json!({"tab":"one","viewer":"slow",
        "document":first["frame"]["document"],"events":[mouse("mousePressed")]})
            )
            .await
            .is_err()
    );
    assert!(lock(&page.input).is_empty());
    assert_eq!(*lock(&page.calls), ["Page.screencastFrameAck"]);
    assert!(std::iter::from_fn(|| signals.try_recv().ok()).all(|s| s.kind != "frame"));
}

#[tokio::test]
async fn wheel_burst_gets_one_trailing_capture_then_none_while_idle_or_hidden() {
    let (k, page, t, _) = watched().await;
    let (owner, _) = connected(&k);
    owner.call("browser.take", json!({"tab":"one"})).await.unwrap();
    let first = owner.call(WATCH, start("active")).await.unwrap();
    owner.call(WATCH, json!({"tab":"one","on":false})).await.unwrap();
    lock(&page.calls).clear();
    let events = vec![json!({"kind":"wheel","x":10,"y":10,"dx":0,"dy":8}); 15];
    let packet = json!({"tab":"one","viewer":"active","document":first["frame"]["document"],"events":events});
    owner.call("browser.input", packet.clone()).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(450)).await;
    let shots = || lock(&page.calls).iter().filter(|m| *m == "Page.captureScreenshot").count();
    assert_eq!(shots(), 1);
    assert_eq!(owner.call(WATCH, next("active", &json!(0))).await.unwrap(), first);
    owner.call("browser.input", packet).await.unwrap();
    owner.call(WATCH, stop("active")).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(shots(), 1);
    assert_eq!(t.watching.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn reconnection_replaces_a_lost_foreground_lease_without_replaying_its_keys() {
    let (k, page, t, _) = watched().await;
    let (old, closed) = connected(&k);
    let (new, _) = connected(&k);
    let first = old.call(WATCH, start("first")).await.unwrap();
    let packet = |viewer: &str| {
        json!({"tab":"one","viewer":viewer,
        "document":first["frame"]["document"],"events":[mouse("mousePressed")]})
    };
    let lease = old.call(USE, packet("first")).await.unwrap();
    new.call(WATCH, start("second")).await.unwrap();
    assert!(new.call(USE, packet("second")).await.is_err());
    closed.cancel();
    new.call(USE, packet("second")).await.unwrap();
    assert!(old.call(USE, json!({"tab":"one","lease":lease["lease"],"release":true})).await.is_err());
    assert!(t.with_owner());
    assert_eq!(lock(&page.input).len(), 2);
}

#[tokio::test]
async fn a_delayed_private_capture_cannot_block_handback_or_return_its_old_picture() {
    let (k, page, t, _) = watched().await;
    Hub::of(&k).unwrap().forbid_launch.store(true, Ordering::SeqCst);
    let owner = testkit::owner(&k);
    let tab = json!({"tab":"one"});
    owner.call("browser.ask_person", json!({"tab":"one","reason":"Check this page"})).await.unwrap();
    owner.call("browser.take", tab.clone()).await.unwrap();
    let watch = json!({"tab":"one","on":true,"private":true});
    let first = owner.call(WATCH, watch.clone()).await.unwrap();
    owner.call(WATCH, json!({"tab":"one","on":false})).await.unwrap();
    assert!(t.matches_view(first["private_frame"]["document"].as_str().unwrap()).await);
    page.hold_picture.store(true, Ordering::SeqCst);
    let pending = owner.call(WATCH, watch.clone());
    tokio::pin!(pending);
    tokio::select! {
        r = &mut pending => panic!("capture ended before hand-back: {r:?}"),
        () = page.capturing.notified() => {}
    }
    tokio::time::timeout(std::time::Duration::from_secs(1), owner.call("browser.hand_back", tab))
        .await
        .unwrap()
        .unwrap();
    page.finish.notify_one();
    assert!(pending.await.is_err());
    assert!(owner.call(WATCH, watch).await.is_err());
}
