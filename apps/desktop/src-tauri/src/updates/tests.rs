use super::*;
use serde_json::json;

#[test]
fn only_live_work_blocks_a_restart_and_unknown_states_fail_closed() {
    let h = json!({"jobs":{"queued":9,"waiting":2},"pending_approvals":7,"database":"ok","restart":{"sending":false,"signing_in":false}});
    let device = json!({"active":[]});
    assert_eq!(idle(&h, &device), Ok(()));
    for (path, value, result) in [
        ("/jobs/running", json!(1), "working"),
        ("/jobs/running", json!("zero"), "unknown"),
        ("/restart/sending", json!(true), "sending"),
        ("/restart/signing_in", json!(true), "signin"),
        ("/restart", json!(null), "unknown"),
        ("/database", json!("broken"), "unknown"),
    ] {
        let mut changed = h.clone();
        changed["jobs"]["running"] = json!(0);
        *changed.pointer_mut(path).unwrap() = value;
        assert_eq!(idle(&changed, &device), Err(result));
    }
    for state in ["person", "agent"] {
        assert_eq!(idle(&h, &json!({"active":[{"state":state}]})), Err("control"));
    }
    assert_eq!(idle(&h, &Value::Null), Err("unknown"));
    assert!(same_release(2, "1.0", Some(2), Some("1.0")));
    assert!(!same_release(2, "1.0", Some(1), Some("1.0")));
    assert!(!same_release(2, "1.0", Some(2), Some("2.0")));
    assert!(!same_release(2, "1.0", None, None));
}

#[test]
fn only_a_secure_release_feed_can_enable_updates() {
    assert!(!configured(None));
    let mut release = json!({"requireSignedVersion":true,"pubkey":"fixture","endpoints":["https://releases.service.dev/latest.json"]});
    assert!(configured(Some(&release)));
    for endpoint in [
        "http://releases.service.dev",
        "https://updates.example.org",
        "https://127.0.0.1",
        "https://user@host.dev",
        "https://host.dev/a?token=oops",
    ] {
        release["endpoints"][0] = json!(endpoint);
        assert!(!configured(Some(&release)));
    }
    release["endpoints"][0] = json!("https://releases.service.dev/latest.json");
    release["requireSignedVersion"] = json!(false);
    assert!(!configured(Some(&release)));
    release["requireSignedVersion"] = json!(true);
    release["allowDowngrades"] = json!(true);
    assert!(!configured(Some(&release)));
}

#[test]
fn external_status_revokes_cached_offers_and_background_work() {
    let updates = Updates::default();
    let offer = Offer { id: 2, version: "1.2.3".into(), signature: "fixture".into() };
    *updates.pending.lock().unwrap() = Some(Pending::Offered(offer));
    updates.downloading.store(true, Ordering::Release);
    let stopped = updates.stop_download.notified();
    let status = updates.external_status("1.2.2".into(), installation::External::Nix).unwrap();
    assert_eq!(
        serde_json::to_value(status).unwrap(),
        json!({
            "current": "1.2.2", "enabled": false, "external": "nix", "available": null,
            "offer": null, "prepared": null, "automatic_checks": null, "restart_later": false,
            "downloading": false, "launch_failed": false
        })
    );
    assert!(updates.take_offer(Some(2), Some("1.2.3")).is_err());
    assert!(futures_util::FutureExt::now_or_never(stopped).is_some());
}

#[test]
fn stale_windows_cannot_consume_an_offer_for_the_same_version() {
    let updates = Updates::default();
    let offer = Offer { id: 2, version: "1.2.3".into(), signature: "fixture".into() };
    *updates.pending.lock().unwrap() = Some(Pending::Offered(offer));
    assert!(updates.take_offer(Some(1), Some("1.2.3")).is_err());
    assert!(updates.take_offer(Some(2), Some("1.2.4")).is_err());
    assert_eq!(updates.take_offer(Some(2), Some("1.2.3")).unwrap().signature, "fixture");
    assert!(updates.take_offer(Some(2), Some("1.2.3")).is_err());
    let lock = updates.begin().unwrap();
    assert!(updates.begin().is_err());
    drop(lock);
    assert!(updates.begin().is_ok());
}
