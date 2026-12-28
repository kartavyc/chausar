use super::*;
use chausar_kernel::Error;
use std::future::pending;

fn release() -> CodexRelease {
    CodexRelease { version: "0.182.0".into(), sha256: "ab".repeat(32), bytes: 123 }
}

#[tokio::test]
async fn repeated_opt_in_keeps_the_deadline_and_failures_back_off_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clock = Clock::manual(0);
    let no_fetch = || async { panic!("not due") };
    Checks::set_hourly(root, clock.now(), true).unwrap();
    clock.advance(HOUR - 1);
    Checks::set_hourly(root, clock.now(), true).unwrap();
    Checks::check(root, &clock, true, no_fetch).await.unwrap();
    clock.advance(1);
    for (index, delay) in [2, 4, 8, 16, 24, 24].into_iter().enumerate() {
        let now = clock.now();
        assert!(
            Checks::check(root, &clock, true, || async { Err(Error::unavailable("fixture")) }).await.is_err()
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
    Checks::check(root, &clock, false, || async { Ok(release()) }).await.unwrap();
    let saved = Checks::load(root).unwrap();
    assert_eq!(saved.offer(), Some(&release()));
    let status = saved.status(clock.now(), true);
    assert_eq!(status.outcome, CheckOutcome::Succeeded);
    assert_eq!(status.next_check_at, Some(clock.now() + HOUR));
    Checks::check(root, &clock, true, no_fetch).await.unwrap();
    assert!(
        Checks::check(root, &clock, false, || async { Err(Error::unavailable("fixture")) }).await.is_err()
    );
    assert!(Checks::load(root).unwrap().offer().is_none());
}

#[tokio::test]
async fn opt_out_during_a_check_discards_its_result_even_after_reenabling() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clock = Clock::manual(0);
    Checks::set_hourly(root, clock.now(), true).unwrap();
    clock.advance(HOUR);
    Checks::check(root, &clock, true, || async {
        Checks::check(root, &clock, true, || async { panic!("the due check was already claimed") })
            .await
            .unwrap();
        Checks::set_hourly(root, clock.now(), false).unwrap();
        Checks::set_hourly(root, clock.now(), false).unwrap();
        assert!(!Checks::load(root).unwrap().status(clock.now(), true).hourly);
        Checks::set_hourly(root, clock.now(), true).unwrap();
        Ok(release())
    })
    .await
    .unwrap();
    let saved = Checks::load(root).unwrap();
    assert!(saved.offer().is_none());
    assert_eq!(saved.status(clock.now(), true).last_checked_at, None);
}

#[tokio::test]
async fn restart_after_dispatch_reports_interruption_and_preserves_the_cooldown() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let clock = Clock::manual(0);
    Checks::set_hourly(root, clock.now(), true).unwrap();
    clock.advance(HOUR);
    let mut running = Box::pin(Checks::check(root, &clock, true, pending));
    assert!(futures::poll!(&mut running).is_pending());
    drop(running);
    clock.advance(CHECK_LEASE);
    let saved = Checks::load(root).unwrap();
    let status = saved.status(clock.now(), true);
    assert_eq!(status.outcome, CheckOutcome::Interrupted);
    assert_eq!(status.next_check_at, Some(2 * HOUR));
    Checks::check(root, &clock, true, || async { panic!("the cooldown survives a restart") }).await.unwrap();
    clock.advance(HOUR - CHECK_LEASE);
    Checks::check(root, &clock, true, || async { Ok(release()) }).await.unwrap();
    assert_eq!(Checks::load(root).unwrap().offer(), Some(&release()));
}
