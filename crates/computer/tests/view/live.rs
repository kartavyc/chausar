//! No sockets, desktop, or real input. All callers use the kernel directly.
use super::*;

async fn review(local: &Ctx, viewer: &Ctx, app: &Fake) -> Value {
    {
        let mut w = app.0.lock().unwrap();
        w.generation = Some(1);
        w.indicator = true;
    }
    let request = viewer.call("computer.view_request", json!({"live":true})).await.unwrap();
    assert_eq!(sessions(local).await["view"]["state"], "live_waiting");
    assert!(local.call("computer.view_preview", preview(&request)).await.is_err());
    let mut input = preview(&request);
    input["live"] = json!(true);
    let p = local.call("computer.view_preview", input).await.unwrap();
    assert_eq!(p["live_window"], "Fixture Mail · New message · #1");
    let yes = json!({"request":request, "preview":p["preview"], "live":true});
    assert!(viewer.call("computer.view_allow", yes.clone()).await.is_err());
    assert!(
        local.call("computer.view_allow", json!({"request":request,"preview":p["preview"]})).await.is_err()
    );
    assert!(viewer.call("computer.view_frame", request).await.is_err());
    yes
}

async fn begin(local: &Ctx, viewer: &Ctx, app: &Fake) -> Value {
    let yes = review(local, viewer, app).await;
    local.call("computer.view_allow", yes.clone()).await.unwrap();
    assert_eq!(sessions(local).await["view"]["remaining_ms"], 15_000);
    yes
}

#[tokio::test]
async fn unsupported_hosts_keep_picture_review_and_never_upgrade_it() {
    assert!(chausar_kernel::machine::describe::<ViewMachine>().audit().is_empty());
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    assert_eq!(sessions(&viewer).await["live_view_available"], false);
    assert!(viewer.call("computer.view_request", json!({"live":true})).await.is_err());
    assert!(app.did().is_empty());
    let r = ask(&viewer).await;
    let p = local.call("computer.view_preview", preview(&r)).await.unwrap();
    let mut yes = json!({"request":r,"preview":p["preview"],"live":true});
    app.0.lock().unwrap().generation = Some(1);
    assert!(local.call("computer.view_allow", yes.clone()).await.is_err());
    yes["live"] = json!(false);
    local.call("computer.view_allow", yes).await.unwrap();
    assert_eq!(viewer.call("computer.view_frame", r.clone()).await.unwrap()["base64"], p["base64"]);
    assert!(viewer.call("computer.view_request", json!({"live":true,"previous":r})).await.is_err());
    assert_eq!(app.did(), ["picture"]);
    k.shutdown().await;
}

#[tokio::test]
async fn only_host_drives_masked_frames_and_neither_end_can_extend_or_reuse_consent() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let yes = begin(&local, &viewer, &app).await;
    let r = &yes["request"];
    assert!(local.call("computer.view_update", yes.clone()).await.is_err());
    assert!(viewer.call("computer.view_update", yes.clone()).await.is_err());
    assert_eq!(viewer.call("computer.view_frame", r.clone()).await.unwrap()["base64"], "");
    assert_eq!(app.did(), ["picture"]);
    let other = local.clone().with_device(Some("dev_other"), true).with_remote_origin(true);
    for tick in 1..=7 {
        scene(&app, tick);
        k.clock().advance(2000);
        local.call("computer.view_update", yes.clone()).await.unwrap();
        assert!(other.call("computer.view_frame", r.clone()).await.is_err());
        let frame = viewer.call("computer.view_frame", r.clone()).await.unwrap();
        let bytes =
            base64::engine::general_purpose::STANDARD.decode(frame["base64"].as_str().unwrap()).unwrap();
        let img = image::load_from_memory(&bytes).unwrap().to_rgba8();
        assert_eq!(img.get_pixel(100, 100).0[0], tick);
        assert_eq!(img.get_pixel(100, 270).0, [40, 40, 40, 255]);
        assert_eq!(viewer.call("computer.view_frame", r.clone()).await.unwrap()["base64"], "");
    }
    assert_eq!(sessions(&local).await["view_starts"], 1);
    assert_eq!(sessions(&local).await["view"]["remaining_ms"], 1000);
    k.clock().advance(1000);
    assert!(viewer.call("computer.view_frame", r.clone()).await.is_err());
    assert!(local.call("computer.view_update", yes.clone()).await.is_err());
    assert!(local.call("computer.view_allow", yes).await.is_err());
    let activity = local.call("computer.activity", json!({})).await.unwrap().to_string();
    assert_eq!(activity.matches("live_started").count(), 1);
    for text in [activity, serde_json::to_string(&k.db().events_after(0, 500).unwrap()).unwrap()] {
        assert!(!text.contains("iVBOR") && !text.contains("New message") && !text.contains("preview_"));
    }
    k.shutdown().await;
}

#[tokio::test]
async fn privacy_failure_window_change_and_lost_host_discard_even_a_pending_picture() {
    for cause in
        ["focus", "empty", "mask", "title", "app", "replacement", "hidden", "idle", "device", "access"]
    {
        let (k, local, app) = host().await;
        let viewer = paired(&k, &local);
        let yes = begin(&local, &viewer, &app).await;
        k.clock().advance(1000);
        local.call("computer.view_update", yes.clone()).await.unwrap();
        k.clock().advance(1000);
        match cause {
            "focus" => app.0.lock().unwrap().focus_unreadable = true,
            "empty" => app.0.lock().unwrap().nodes.clear(),
            "mask" => app.0.lock().unwrap().nodes.last_mut().unwrap().frame = Some([1., 2., 0., 0.]),
            "title" => app.0.lock().unwrap().windows[0].title = Some("Other".into()),
            "app" => app.0.lock().unwrap().app.name = "Passwords".into(),
            "replacement" => app.0.lock().unwrap().generation = Some(2),
            "hidden" => app.0.lock().unwrap().indicator = false,
            "idle" => k.clock().advance(2000),
            "device" => {
                local.call("devices.revoke", json!({"id":"dev_mira"})).await.unwrap();
            }
            _ => grant(&local, false).await,
        }
        if matches!(cause, "focus" | "empty" | "mask") {
            assert!(local.call("computer.view_update", yes.clone()).await.is_err(), "{cause}");
        }
        assert!(viewer.call("computer.view_frame", yes["request"].clone()).await.is_err(), "{cause}");
        assert!(sessions(&local).await["view"].is_null(), "{cause}");
        k.shutdown().await;
    }
}

#[tokio::test]
async fn stop_during_native_capture_wins_and_cannot_cancel_a_fresh_request() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let yes = begin(&local, &viewer, &app).await;
    k.clock().advance(1000);
    let (entered, waiting) = tokio::sync::oneshot::channel();
    let (resume, paused) = std::sync::mpsc::channel();
    app.0.lock().unwrap().during_capture = Some(Box::new(move || {
        entered.send(()).unwrap();
        paused.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    }));
    let host = local.clone();
    let input = yes.clone();
    let capture = tokio::spawn(async move { host.call("computer.view_update", input).await });
    waiting.await.unwrap();
    local.call("computer.view_end", json!({"id":yes["request"]["id"]})).await.unwrap();
    let next = ask(&viewer).await;
    resume.send(()).unwrap();
    assert!(capture.await.unwrap().is_err());
    assert!(viewer.call("computer.view_frame", yes["request"].clone()).await.is_err());
    assert_eq!(sessions(&local).await["view"]["id"], next["id"]);
    assert_eq!(sessions(&local).await["view_starts"], 0);
    k.shutdown().await;
}

#[test]
fn shipping_adapters_do_not_opt_in_to_live_view() {
    // Capability queries only. No native window, permission or screen calls.
    use chausar_computer::platform::{self, Computer};
    assert!(platform::linux::Linux.live_view().is_none());
    assert!(platform::windows::Windows.live_view().is_none());
    #[cfg(target_os = "macos")]
    assert!(platform::mac::Mac.live_view().is_none());
}

#[tokio::test]
async fn a_reused_window_number_cannot_inherit_the_preview_or_a_previous_grant() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let yes = review(&local, &viewer, &app).await;
    app.0.lock().unwrap().generation = Some(2);
    assert!(local.call("computer.view_allow", yes.clone()).await.is_err());
    assert!(viewer.call("computer.view_frame", yes["request"].clone()).await.is_err());
    k.clock().advance(30_000);
    assert!(sessions(&local).await["view"].is_null());
    let next = begin(&local, &viewer, &app).await;
    k.clock().advance(1000);
    assert!(local.call("computer.view_update", yes).await.is_err());
    local.call("computer.view_update", next.clone()).await.unwrap();
    chausar_computer::owner_said(&k, chausar_computer::watch::Says::Stop);
    assert!(viewer.call("computer.view_frame", next["request"].clone()).await.is_err());
    k.shutdown().await;
}

#[tokio::test]
async fn restart_discards_the_live_grant_and_its_uncollected_pixels() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let yes = begin(&local, &viewer, &app).await;
    k.clock().advance(1000);
    local.call("computer.view_update", yes.clone()).await.unwrap();
    let home = testkit::power_cut(&k).home(&k).await;
    let restarted = testkit::open(home, k.clock().clone(), modules(&app, Autonomy::Prepare));
    restarted.start().await.unwrap();
    let owner = testkit::owner(&restarted);
    let device = owner.clone().with_device(Some("dev_mira"), true);
    assert!(sessions(&owner).await["view"].is_null());
    assert!(owner.call("computer.view_update", yes.clone()).await.is_err());
    assert!(device.call("computer.view_frame", yes["request"].clone()).await.is_err());
    assert_eq!(app.did(), ["picture", "picture"]);
    restarted.shutdown().await;
}

#[tokio::test]
async fn approval_requires_a_visible_stop_and_cannot_be_replayed_when_it_returns() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let yes = review(&local, &viewer, &app).await;
    app.0.lock().unwrap().indicator = false;
    assert!(local.call("computer.view_allow", yes.clone()).await.is_err());
    app.0.lock().unwrap().indicator = true;
    assert!(local.call("computer.view_allow", yes.clone()).await.is_err());
    assert!(viewer.call("computer.view_frame", yes["request"].clone()).await.is_err());
    assert_eq!(app.did(), ["picture"]);
    k.shutdown().await;
}

#[tokio::test]
async fn a_stop_or_lost_grant_while_inspecting_prevents_even_starting_the_capture() {
    for cause in ["stop", "revoke", "expired", "hidden", "replacement"] {
        let (k, local, app) = host().await;
        let viewer = paired(&k, &local);
        let yes = begin(&local, &viewer, &app).await;
        k.clock().advance(1000);
        let (entered, waiting) = tokio::sync::oneshot::channel();
        let (resume, paused) = std::sync::mpsc::channel();
        app.0.lock().unwrap().during_windows = Some(Box::new(move || {
            entered.send(()).unwrap();
            paused.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        }));
        let host = local.clone();
        let input = yes.clone();
        let worker = tokio::spawn(async move { host.call("computer.view_update", input).await });
        waiting.await.unwrap();
        match cause {
            "stop" => {
                local.call("computer.view_end", json!({"id":yes["request"]["id"]})).await.unwrap();
            }
            "revoke" => {
                local.call("devices.revoke", json!({"id":"dev_mira"})).await.unwrap();
            }
            "expired" => k.clock().advance(2000),
            "hidden" => app.0.lock().unwrap().indicator = false,
            _ => app.0.lock().unwrap().generation = Some(2),
        }
        resume.send(()).unwrap();
        assert!(worker.await.unwrap().is_err(), "{cause}");
        assert_eq!(app.did(), ["picture"], "only the reviewed preview was captured for {cause}");
        assert!(viewer.call("computer.view_frame", yes["request"].clone()).await.is_err());
        assert!(sessions(&local).await["view"].is_null());
        k.shutdown().await;
    }
}

#[tokio::test]
async fn a_cancelled_live_preview_cannot_take_a_picture_after_window_lookup_returns() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    app.0.lock().unwrap().generation = Some(1);
    let request = viewer.call("computer.view_request", json!({"live":true})).await.unwrap();
    let mut input = preview(&request);
    input["live"] = json!(true);
    let (entered, waiting) = tokio::sync::oneshot::channel();
    let (resume, paused) = std::sync::mpsc::channel();
    app.0.lock().unwrap().during_windows = Some(Box::new(move || {
        entered.send(()).unwrap();
        paused.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    }));
    let host = local.clone();
    let worker = tokio::spawn(async move { host.call("computer.view_preview", input).await });
    waiting.await.unwrap();
    viewer.call("computer.view_end", json!({"id":request["id"]})).await.unwrap();
    resume.send(()).unwrap();
    assert!(worker.await.unwrap().is_err());
    assert!(app.did().is_empty());
    k.shutdown().await;
}
