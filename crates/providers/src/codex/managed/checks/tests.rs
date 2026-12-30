use super::*;
use chausar_kernel::Error;
use std::{
    cell::Cell,
    future::{pending, ready},
};
use tokio::sync::oneshot;

fn release() -> CodexRelease {
    CodexRelease { version: "0.182.0".into(), digest: "ab".repeat(32), bytes: 123 }
}

#[tokio::test]
async fn repeated_opt_in_keeps_the_deadline_and_failures_back_off_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clock = Clock::manual(0);
    let no_fetch = |_| async { panic!("not due") };
    Checks::set_hourly(root, clock.now(), true, None).unwrap();
    clock.advance(HOUR - 1);
    Checks::set_hourly(root, clock.now(), true, None).unwrap();
    Checks::check(root, &clock, true, no_fetch).await.unwrap();
    clock.advance(1);
    for (index, delay) in [2, 4, 8, 16, 24, 24].into_iter().enumerate() {
        let now = clock.now();
        assert!(
            Checks::check(root, &clock, true, |_| async { Err(Error::unavailable("fixture")) })
                .await
                .is_err()
        );
        let saved = Checks::load(root).unwrap();
        assert!(saved.offer().is_none());
        let status = saved.status(now, true);
        assert_eq!(status.outcome, CheckOutcome::Failed);
        assert_eq!(status.last_checked_at, Some(now));
        assert_eq!(status.next_check_at, Some(now + delay * HOUR));
        clock.advance(delay * HOUR - 1);
        Checks::check(root, &clock, true, no_fetch).await.unwrap();
        if index < 5 {
            clock.advance(1);
        }
    }
    Checks::check(root, &clock, false, |_| async { Ok(Some(release())) }).await.unwrap();
    let saved = Checks::load(root).unwrap();
    assert_eq!(saved.offer(), Some(&release()));
    let status = saved.status(clock.now(), true);
    assert_eq!(status.outcome, CheckOutcome::Succeeded);
    assert_eq!(status.next_check_at, Some(clock.now() + HOUR));
    Checks::check(root, &clock, true, no_fetch).await.unwrap();
    assert!(
        Checks::check(root, &clock, false, |_| async { Err(Error::unavailable("fixture")) }).await.is_err()
    );
    assert!(Checks::load(root).unwrap().offer().is_none());
}

#[tokio::test]
async fn opt_out_drops_pending_dns_before_it_can_dispatch_even_after_reenabling() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clock = Clock::manual(0);
    Checks::set_hourly(root, clock.now(), true, None).unwrap();
    clock.advance(HOUR);
    let (resolve, dns) = oneshot::channel::<()>();
    let mut running = Box::pin(Checks::check(root, &clock, true, |dispatch| {
        let dns = async {
            dns.await.unwrap();
            Ok(())
        };
        dispatch.send(dns, |()| async { panic!("a revoked check cannot dispatch") })
    }));
    assert!(futures::poll!(&mut running).is_pending());
    Checks::check(root, &clock, true, |_| async { panic!("the due check was already claimed") })
        .await
        .unwrap();
    Checks::set_hourly(root, clock.now(), false, None).unwrap();
    Checks::set_hourly(root, clock.now(), false, None).unwrap();
    assert!(!Checks::load(root).unwrap().status(clock.now(), true).hourly);
    Checks::set_hourly(root, clock.now(), true, None).unwrap();
    assert!(matches!(futures::poll!(&mut running), Poll::Ready(Ok(None))));
    assert!(resolve.send(()).is_err());
    let saved = Checks::load(root).unwrap();
    assert!(saved.offer().is_none());
    assert_eq!(saved.status(clock.now(), true).last_checked_at, None);
    assert_eq!(saved.status(clock.now(), true).next_check_at, Some(2 * HOUR));
}

#[tokio::test]
async fn dispatch_revalidates_the_claim_after_dns_even_with_a_new_hourly_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clock = Clock::manual(0);
    Checks::set_hourly(root, clock.now(), true, None).unwrap();
    clock.advance(HOUR);
    Checks::check(root, &clock, true, |dispatch| {
        let dns = async {
            // Let the initial DNS poll release its permission lock.
            tokio::task::yield_now().await;
            // Revoke after the last cancellation poll and before dispatch.
            Checks::set_hourly(root, clock.now(), false, None).unwrap();
            Checks::set_hourly(root, clock.now(), true, None).unwrap();
            clock.advance(HOUR);
            let mut successor = Box::pin(Checks::check(root, &clock, true, |_| pending()));
            assert!(futures::poll!(&mut successor).is_pending());
            Ok(())
        };
        dispatch.send(dns, |()| async { panic!("a new claim cannot authorize the old request") })
    })
    .await
    .unwrap();
    let saved = Checks::load(root).unwrap();
    assert!(saved.offer().is_none());
    assert_eq!(saved.status(clock.now(), true).last_checked_at, None);
    assert_eq!(saved.status(clock.now(), true).outcome, CheckOutcome::Interrupted);
}

#[tokio::test]
async fn opt_out_drops_a_dispatched_check_and_keeps_the_previous_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clock = Clock::manual(0);
    Checks::check(root, &clock, false, |_| async { Ok(Some(release())) }).await.unwrap();
    Checks::set_hourly(root, clock.now(), true, None).unwrap();
    clock.advance(HOUR);
    let started = Cell::new(false);
    let (finish, response) = oneshot::channel::<()>();
    let mut running = Box::pin(Checks::check(root, &clock, true, |dispatch| {
        let started = &started;
        dispatch.send(ready(Ok(())), move |()| async move {
            started.set(true);
            response.await.unwrap();
            Err(Error::unavailable("fixture"))
        })
    }));
    assert!(futures::poll!(&mut running).is_pending());
    assert!(started.get());
    Checks::set_hourly(root, clock.now(), false, None).unwrap();
    assert!(matches!(futures::poll!(&mut running), Poll::Ready(Ok(None))));
    assert!(finish.send(()).is_err());
    let saved = Checks::load(root).unwrap();
    assert_eq!(saved.offer(), Some(&release()));
    assert_eq!(saved.status(clock.now(), true).last_checked_at, Some(0));
}

#[tokio::test]
async fn opt_out_leaves_a_pending_manual_check_authorized() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clock = Clock::manual(0);
    Checks::set_hourly(root, clock.now(), true, None).unwrap();
    let (resolve, dns) = oneshot::channel::<()>();
    let mut manual = Box::pin(Checks::check(root, &clock, false, |dispatch| {
        let dns = async {
            dns.await.unwrap();
            Ok(())
        };
        dispatch.send(dns, |()| async { Ok(release()) })
    }));
    assert!(futures::poll!(&mut manual).is_pending());
    Checks::set_hourly(root, clock.now(), false, None).unwrap();
    assert_eq!(Checks::load(root).unwrap().status(clock.now(), true).outcome, CheckOutcome::Checking);
    resolve.send(()).unwrap();
    manual.await.unwrap();
    let saved = Checks::load(root).unwrap();
    assert_eq!(saved.offer(), Some(&release()));
    assert!(!saved.status(clock.now(), true).hourly);
    assert_eq!(saved.status(clock.now(), true).last_checked_at, Some(0));
}

#[tokio::test]
async fn a_result_that_finishes_while_opt_out_is_saved_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clock = Clock::manual(0);
    Checks::set_hourly(root, clock.now(), true, None).unwrap();
    clock.advance(HOUR);
    Checks::check(root, &clock, true, |dispatch| async {
        let result = dispatch.send(ready(Ok(())), |()| async { Ok(release()) }).await;
        Checks::set_hourly(root, clock.now(), false, None).unwrap();
        Checks::set_hourly(root, clock.now(), true, None).unwrap();
        result
    })
    .await
    .unwrap();
    let saved = Checks::load(root).unwrap();
    assert!(saved.offer().is_none());
    assert_eq!(saved.status(clock.now(), true).last_checked_at, None);
}

#[tokio::test]
async fn dropped_check_can_be_retried_immediately_without_restarting_hourly_checks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clock = Clock::manual(0);
    Checks::set_hourly(root, clock.now(), true, None).unwrap();
    clock.advance(HOUR);
    let mut running =
        Box::pin(Checks::check(root, &clock, true, |dispatch| dispatch.send(ready(Ok(())), |()| pending())));
    assert!(futures::poll!(&mut running).is_pending());
    drop(running);
    let saved = Checks::load(root).unwrap();
    let status = saved.status(clock.now(), true);
    assert_eq!(status.outcome, CheckOutcome::Interrupted);
    assert_eq!(status.next_check_at, Some(2 * HOUR));
    Checks::check(root, &clock, true, |_| async { panic!("the cooldown survives a restart") }).await.unwrap();
    Checks::check(root, &clock, false, |_| async { Ok(Some(release())) }).await.unwrap();
    assert_eq!(Checks::load(root).unwrap().offer(), Some(&release()));
}

#[tokio::test]
async fn an_expired_check_cannot_publish_its_old_offer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clock = Clock::manual(0);
    Checks::check(root, &clock, false, |_| async {
        clock.advance(CHECK_LEASE);
        Ok(Some(release()))
    })
    .await
    .unwrap();
    let saved = Checks::load(root).unwrap();
    assert_eq!(saved.status(clock.now(), false).outcome, CheckOutcome::Interrupted);
    assert!(saved.offer().is_none());
    Checks::check(root, &clock, false, |_| async { Ok(Some(release())) }).await.unwrap();
    assert_eq!(Checks::load(root).unwrap().offer(), Some(&release()));
}

#[tokio::test]
async fn a_fresh_opt_in_does_not_authorize_the_previous_download_or_its_redirect() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    Checks::set_hourly(root, 0, true, None).unwrap();
    let toggle = |on| {
        Checks::set_downloads(root, &Checks::load(root).unwrap().preference, on).unwrap();
    };
    toggle(true);
    let old = Checks::load(root).unwrap().downloads(root).unwrap();
    let (finish, dns) = oneshot::channel();
    let mut request = Box::pin(old.clone().send(
        async {
            dns.await.unwrap();
            Ok(())
        },
        |()| async { panic!("stale transfer") },
    ));
    assert!(futures::poll!(&mut request).is_pending());
    toggle(false);
    toggle(true);
    finish.send(()).unwrap();
    assert_eq!(request.await.unwrap(), None::<()>);
    assert_eq!(
        old.clone().send(async { panic!("redirect DNS") }, |()| async { Ok(()) }).await.unwrap(),
        None
    );
    assert!(old.lock().is_err(), "a revoked transfer cannot publish");
}
