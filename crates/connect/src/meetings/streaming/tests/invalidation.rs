use super::*;
use crate::meetings::phase;

impl Fixture {
    async fn restart(&mut self) {
        let clock = self.k.clock().clone();
        let home = testkit::power_cut(&self.k).home(&self.k).await;
        self.k = testkit::open(home, clock, vec![Box::new(FixtureModule(true))]);
        self.k.start().await.unwrap();
        self.owner = testkit::owner(&self.k);
    }

    fn scope(&self) -> Scope {
        self.k
            .db()
            .read(|db| {
                let r = external::get(db, &self.receipt)?;
                Ok(scope_for(&r, self.visit, self.bot).unwrap())
            })
            .unwrap()
    }

    fn has_buffered_words(&self, scope: &Scope) -> bool {
        let stream = self.k.ext::<Streaming>().unwrap();
        !stream.buffer().snapshot(scope, self.k.now(), Instant::now()).lines.is_empty()
    }
}

#[tokio::test]
async fn recall_denial_survives_reordered_status_reads_and_restart() {
    let mut f = Fixture::new(true).await;
    f.confirm();
    let scope = f.scope();
    let old_read = participant::session(&f.owner, &f.receipt).unwrap();
    let in_call = json!({"id":f.bot,"status_changes":[{"code":"in_call_recording"}]});
    old_read.observe(&f.owner, &f.receipt, &in_call).unwrap();
    let body = f.event(f.bot, WORDS);
    assert_eq!(f.deliver("msg_before_denial", &body).await, StatusCode::NO_CONTENT);
    assert!(f.has_buffered_words(&scope));

    // Recall may report the previous denial in a newer snapshot that ends in-call.
    let later_read = participant::session(&f.owner, &f.receipt).unwrap();
    let denied = json!({"id":f.bot,"status_changes":[
        {"code":"recording_permission_denied"},{"code":"in_call_recording"}]});
    assert!(matches!(phase(&denied), MeetingPhase::Recording));
    later_read.observe(&f.owner, &f.receipt, &denied).unwrap();
    assert!(!f.has_buffered_words(&scope));
    // An older in-call read can arrive after the denial has already committed.
    old_read.observe(&f.owner, &f.receipt, &in_call).unwrap();
    assert_eq!(f.deliver("msg_after_denial", &body).await, StatusCode::NO_CONTENT);
    assert!(!f.has_buffered_words(&scope));
    let review = old_read.review;
    assert_eq!(
        serde_json::to_value(snapshot(&f.owner, &f.receipt, &review, MeetingPhase::Recording).unwrap())
            .unwrap(),
        json!({"live":"unavailable","lines":[],"incomplete":false})
    );

    f.restart().await;
    assert_eq!(f.deliver("msg_after_restart", &body).await, StatusCode::NO_CONTENT);
    assert!(!f.has_buffered_words(&scope));
    let live = f.owner.call("meetings.transcript", json!({"id":f.receipt,"live_review":review})).await;
    assert_eq!(live.unwrap(), json!({"live":"unavailable","lines":[],"incomplete":false}));
    let terminal = participant::session(&f.owner, &f.receipt).unwrap();
    terminal.observe(&f.owner, &f.receipt, &json!({"id":f.bot,"status_changes":[{"code":"done"}]})).unwrap();
    let r = f.k.db().read(|db| external::get(db, &f.receipt)).unwrap();
    assert!(matches!(participant::terminal(&r), Some(MeetingPhase::Finished)));
    assert!(participant::recording_denied(&r));
}

#[tokio::test]
async fn signed_retries_after_restart_keep_the_original_caption_deadline() {
    let mut f = Fixture::new(true).await;
    f.confirm();
    let body = f.event(f.bot, WORDS);
    assert_eq!(f.deliver("msg_retried", &body).await, StatusCode::NO_CONTENT);
    assert_eq!(f.snapshot()["live"], "ready");
    f.k.clock().advance(55_000);
    f.restart().await;
    assert_eq!(f.snapshot()["live"], "pending");

    // Recall can sign the same payload again with a fresh delivery timestamp.
    assert_eq!(f.deliver("msg_retried", &body).await, StatusCode::NO_CONTENT);
    let retried = f.snapshot();
    assert_eq!(retried["live"], "ready");
    assert!((1..=5000).contains(&retried["lines"][0]["valid_for_ms"].as_u64().unwrap()));
    f.k.clock().advance(5_000);
    assert_eq!(f.snapshot()["live"], "pending");
    assert_eq!(f.deliver("msg_new_delivery_id", &body).await, StatusCode::NO_CONTENT);
    assert_eq!(f.snapshot()["live"], "pending");

    let fresh = f.event(f.bot, "A new fictional caption.");
    assert_eq!(f.deliver("msg_fresh", &fresh).await, StatusCode::NO_CONTENT);
    assert_eq!(f.snapshot()["lines"][0]["text"], "A new fictional caption.");
}

#[tokio::test]
async fn a_delivery_timestamp_cannot_replace_missing_signed_word_time() {
    let f = Fixture::new(true).await;
    f.confirm();
    let mut body: Value = serde_json::from_str(&f.event(f.bot, WORDS)).unwrap();
    let timestamp = &mut body["data"]["data"]["words"][0]["start_timestamp"];
    timestamp.as_object_mut().unwrap().remove("absolute");
    assert_eq!(f.deliver("msg_missing_word_time", &body.to_string()).await, StatusCode::BAD_REQUEST);
    assert_eq!(f.snapshot()["live"], "pending");
}

#[tokio::test]
async fn workspace_round_trips_invalidate_old_captions_and_exact_reviews() {
    for archive in [true, false] {
        let mut f = Fixture::new(true).await;
        f.confirm();
        let ws = f.owner.workspace().unwrap().to_owned();
        let scope = f.scope();
        let opt_in = json!({"connection_id":f.account,"link":INVITE,"live_captions":true});
        let before = f.owner.call("meetings.review", opt_in.clone()).await.unwrap();
        let body = f.event(f.bot, WORDS);
        assert_eq!(f.deliver("msg_before_workspace_change", &body).await, StatusCode::NO_CONTENT);
        assert!(f.has_buffered_words(&scope));

        // No caption read or delivery sees the workspace while it is inactive.
        if archive {
            f.owner.call("workspaces.archive", json!({"id":ws})).await.unwrap();
            f.owner.call("workspaces.restore", json!({"id":ws})).await.unwrap();
        } else {
            f.k.db()
                .write(|tx| chausar_kernel::hold::put(tx, &ws, chausar_kernel::hold::Why::Arrived))
                .unwrap();
            f.k.db().write(|tx| chausar_kernel::hold::lift(tx, &ws)).unwrap();
        }

        let stream = f.k.ext::<Streaming>().unwrap();
        stream.prune(f.k.db(), f.k.clock());
        assert!(!f.has_buffered_words(&scope));
        assert_eq!(f.deliver("msg_after_workspace_change", &body).await, StatusCode::NO_CONTENT);
        assert!(!f.has_buffered_words(&scope));
        assert_eq!(f.snapshot()["live"], "unavailable");
        let after = f.owner.call("meetings.review", opt_in.clone()).await.unwrap();
        assert_ne!(before["review"], after["review"]);
        let stale_join = json!({"meeting":opt_in,"review":before["review"],"everyone_agreed":true,
            "confirm_cost":true,"everyone_agreed_live_captions":true,"confirm_live_captions_cost":true});
        assert_eq!(f.owner.call("meetings.join", stale_join).await.unwrap_err().code, Code::Conflict);

        f.restart().await;
        assert_eq!(f.deliver("msg_after_workspace_restart", &body).await, StatusCode::NO_CONTENT);
        assert!(!f.has_buffered_words(&scope));
        assert_eq!(f.snapshot()["live"], "unavailable");
    }
}

#[tokio::test]
async fn streaming_grants_without_a_workspace_revision_fail_closed() {
    let f = Fixture::new(true).await;
    f.confirm();
    f.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE receipts SET request=json_remove(request,'$.streaming.workspace_revision') WHERE id=?",
                [&f.receipt],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(f.deliver("msg_legacy_grant", &f.event(f.bot, WORDS)).await, StatusCode::NO_CONTENT);
    assert_eq!(f.snapshot()["live"], "unavailable");
}
