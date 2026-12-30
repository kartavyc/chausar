use super::*;
use crate::{
    ProviderHub,
    manage::{ProviderKind, Providers},
};
use chausar_kernel::{HOUR, testkit};
use std::{cell::Cell, future::pending};

const PROGRAM: &str = "providers.codex_program";

fn release(version: &str) -> (CodexRelease, Vec<u8>) {
    bundle(version, release::TARGET, version, "")
}

fn pinned(dir: &Path) -> Copies {
    let copies = Copies::new(dir.join("library"));
    fs::create_dir(&copies.root).unwrap();
    let (one, bytes) = release("0.9.9");
    let archive = dir.join("fixture.tar.gz");
    fs::write(&archive, bytes).unwrap();
    let record = package::unpack(&archive, &copies.root.join(&one.sha256), one.clone()).unwrap();
    copies
        .save(&mut Library { selected: Some(one.sha256), copies: vec![record], ..Library::default() })
        .unwrap();
    copies
}

fn preference(m: &Copies) -> String {
    json!(m.status(0).unwrap().release_check)["preference"].as_str().unwrap().into()
}

fn automatic(m: &Copies, clock: &Clock) {
    Checks::set_hourly(&m.root, clock.now(), true, None).unwrap();
    Checks::set_downloads(&m.root, &preference(m), true).unwrap();
}

async fn no_check(_: Dispatch) -> Result<Option<CodexRelease>> {
    panic!("unexpected check")
}

async fn no_download(_: CodexRelease, _: PathBuf, _: Arc<Progress>) -> Result<()> {
    panic!("unexpected download")
}

async fn stage(m: &Copies, clock: &Clock, offer: &CodexRelease, bytes: &[u8]) -> Result<()> {
    m.hourly_check(
        clock,
        || Ok(true),
        |_| async { Ok(Some(offer.clone())) },
        |r, path, progress| async move {
            assert_eq!(r, *offer);
            let chunks = futures::stream::iter(bytes.chunks(17).map(Ok::<_, ()>));
            release::receive(&r, &path, &progress, chunks).await
        },
    )
    .await
}

#[tokio::test]
async fn only_a_fresh_due_check_can_stage_a_newer_copy_and_removal_is_respected() {
    let tmp = tempfile::tempdir().unwrap();
    let m = pinned(tmp.path());
    let clock = Clock::manual(0);
    let before = m.status(0).unwrap();
    let (next, bytes) = release("0.10.0");
    automatic(&m, &clock);
    clock.advance(HOUR - 1);
    m.hourly_check(&clock, || Ok(true), no_check, no_download).await.unwrap();
    clock.advance(1);
    // A scheduled download cannot start if a named login or a queued switch is busy.
    m.hourly_check(&clock, || Ok(false), no_check, no_download).await.unwrap();
    let restarted = Copies::new(m.root.clone());
    stage(&restarted, &clock, &next, &bytes).await.unwrap();
    let saved = m.status(clock.now()).unwrap();
    assert_eq!(saved.selected, before.selected);
    assert_eq!(saved.available, Some(next.clone()));
    assert_eq!(saved.copies[1], next);
    assert!(saved.download.is_none() && saved.download_recovery.is_none());
    assert_eq!(m.selected_version().unwrap().as_deref(), Some("0.9.9"));
    assert!(m.selected().await.unwrap().unwrap().starts_with(m.root.join(before.selected.unwrap())));
    m.hourly_check(&clock, || Ok(true), no_check, no_download).await.unwrap();
    for offer in [next.clone(), release("0.9.8").0, bundle("0.10.0", release::TARGET, "other", "").0] {
        clock.advance(HOUR);
        m.hourly_check(&clock, || Ok(true), |_| async { Ok(Some(offer)) }, no_download).await.unwrap();
    }
    m.remove(&saved.revision, &next.sha256).unwrap();
    clock.advance(HOUR);
    restarted.hourly_check(&clock, || Ok(true), |_| async { Ok(Some(next)) }, no_download).await.unwrap();
    assert_eq!(m.status(clock.now()).unwrap().copies, before.copies);
    // Returning to system settings suspends every scheduled request, even when overdue.
    let mut lib = m.library().unwrap();
    lib.selected = None;
    m.save(&mut lib).unwrap();
    clock.advance(HOUR);
    restarted.hourly_check(&clock, || Ok(true), no_check, no_download).await.unwrap();
}

#[tokio::test]
async fn automatic_transfer_is_exclusive_revocable_and_does_not_retry_after_a_restart() {
    for outcome in [DownloadOutcome::Cancelled, DownloadOutcome::Interrupted, DownloadOutcome::Failed] {
        let tmp = tempfile::tempdir().unwrap();
        let m = pinned(tmp.path());
        let other = Copies::new(m.root.clone());
        let clock = Clock::manual(0);
        let (next, bytes) = release("0.10.0");
        let before = m.status(0).unwrap();
        automatic(&m, &clock);
        clock.advance(HOUR);
        if outcome == DownloadOutcome::Failed {
            let mut corrupt = bytes.clone();
            corrupt[0] ^= 1;
            assert!(stage(&m, &clock, &next, &corrupt).await.is_err());
        } else {
            let mut transfer = Box::pin(m.hourly_check(
                &clock,
                || Ok(true),
                |_| async { Ok(Some(next.clone())) },
                |_, _, progress| async move {
                    progress.received.store(17, Ordering::Relaxed);
                    pending().await
                },
            ));
            assert!(futures::poll!(&mut transfer).is_pending());
            let progress = m.status(clock.now()).unwrap().download.unwrap();
            assert!(progress.automatic);
            assert_eq!((progress.received, progress.total), (17, next.bytes));
            assert!(other.status(clock.now()).unwrap().download_recovery.is_none());
            assert_eq!(
                other.fetch(&next.version, &next.sha256, no_download).await.unwrap_err().code,
                Code::Conflict
            );
            assert!(other.reserve::<()>(&before.revision, None, || panic!("no switch")).is_err());
            if outcome == DownloadOutcome::Cancelled {
                other
                    .apply(
                        &clock,
                        CodexAction::AutomaticDownloads {
                            enabled: false,
                            preference: preference(&m),
                            revision: before.revision.clone(),
                        },
                    )
                    .await
                    .unwrap();
                transfer.await.unwrap();
                Checks::set_downloads(&m.root, &preference(&m), true).unwrap();
            } else {
                drop(transfer);
            }
            assert!(!m.root.join(progress.id).exists());
        }
        let saved = other.status(clock.now()).unwrap();
        assert_eq!(saved.download_recovery.unwrap().outcome, outcome);
        assert_eq!(saved.selected, before.selected);
        assert_eq!(saved.revision, before.revision);
        assert!(!m.root.join(&next.sha256).exists());
        clock.advance(HOUR);
        other
            .hourly_check(&clock, || Ok(true), |_| async { Ok(Some(next.clone())) }, no_download)
            .await
            .unwrap();
        fake(&other, &next, &bytes).await.unwrap();
        assert_eq!(m.status(0).unwrap().copies[1], next);
    }
}

#[tokio::test]
async fn new_work_during_a_check_defers_staging_and_hourly_opt_out_stops_a_download() {
    let tmp = tempfile::tempdir().unwrap();
    let m = pinned(tmp.path());
    let clock = Clock::manual(0);
    automatic(&m, &clock);
    let stale_preference = preference(&m);
    let (next, _) = release("0.10.0");
    clock.advance(HOUR);
    let idle = Cell::new(true);
    m.hourly_check(
        &clock,
        || Ok(idle.get()),
        |_| async {
            idle.set(false);
            Ok(Some(next.clone()))
        },
        no_download,
    )
    .await
    .unwrap();
    clock.advance(HOUR);
    let mut transfer = Box::pin(m.hourly_check(
        &clock,
        || Ok(true),
        |_| async { Ok(Some(next.clone())) },
        |_, _, _| pending(),
    ));
    assert!(futures::poll!(&mut transfer).is_pending());
    Checks::set_hourly(&m.root, clock.now(), false, Some(&stale_preference)).unwrap();
    transfer.await.unwrap();
    assert_eq!(m.status(clock.now()).unwrap().download_recovery.unwrap().outcome, DownloadOutcome::Cancelled);
    clock.advance(HOUR);
    m.hourly_check(&clock, || Ok(true), no_check, no_download).await.unwrap();
    Checks::set_hourly(&m.root, clock.now(), true, None).unwrap();
    assert!(Checks::set_downloads(&m.root, &stale_preference, true).is_err());
    clock.advance(HOUR);
    m.hourly_check(&clock, || Ok(true), |_| async { Ok(Some(release("0.11.0").0)) }, no_download)
        .await
        .unwrap();
}

#[tokio::test]
async fn host_operation_separates_the_two_grants_and_preserves_named_sessions_and_usage() {
    let tmp = tempfile::tempdir().unwrap();
    let mut primary = Codex::at(None, tmp.path().join("primary"));
    primary.copies = Some(pinned(tmp.path()));
    let primary = Arc::new(primary);
    let m = primary.copies.as_ref().unwrap();
    let providers = Providers::only(vec![("codex", "Codex", ProviderKind::Program, primary.clone())]);
    let k = testkit::kernel(vec![Box::new(providers)]).await;
    let owner = testkit::owner(&k);
    let id = new_id("codex");
    let named = Arc::new(Codex::standard(&k, &id, None).unwrap());
    k.ext::<ProviderHub>().unwrap().add_backend(&id, "Studio", "fixture", named.clone());
    fs::create_dir_all(named.home()).unwrap();
    let marker = named.home().join("untouched");
    fs::write(&marker, "studio").unwrap();
    let status = || owner.call("providers.codex_status", json!({}));
    let before = status().await.unwrap();
    let enable = |s: &serde_json::Value| {
        json!({"action":"automatic_downloads","enabled":true,
        "revision":s["revision"],"preference":s["release_check"]["preference"]})
    };
    assert_eq!(owner.call(PROGRAM, enable(&before)).await.unwrap_err().code, Code::Conflict);
    let checked = owner.call(PROGRAM, json!({"action":"check","hourly":true,"preference":""})).await.unwrap();
    assert_eq!(checked["release_check"]["automatic_downloads"], false);
    assert_eq!(checked["release_check"]["next_check_at"], k.now() + HOUR);
    let mut stale = enable(&checked);
    stale["revision"] = "old".into();
    assert_eq!(owner.call(PROGRAM, stale).await.unwrap_err().code, Code::Conflict);
    let saved = owner.call(PROGRAM, enable(&checked)).await.unwrap();
    assert_eq!(saved["release_check"]["automatic_downloads"], true);
    assert_eq!(saved["release_check"]["outcome"], "never");
    assert_eq!(owner.call(PROGRAM, enable(&checked)).await.unwrap_err().code, Code::Conflict);
    // Advance only the synthetic scheduler. The engine's own watcher is never due.
    let clock = Clock::manual(k.now() + HOUR);
    let (next, bytes) = release("0.10.0");
    stage(m, &clock, &next, &bytes).await.unwrap();
    let session = named.live.lock().await;
    let offered = status().await.unwrap();
    assert_eq!(offered["switch_busy"], true);
    assert_eq!(offered["selected"], before["selected"]);
    assert_eq!(offered["copies"][1]["version"], next.version);
    let activate = json!({"action":"use","revision":offered["revision"],"sha256":next.sha256});
    assert_eq!(owner.call(PROGRAM, activate).await.unwrap_err().code, Code::Conflict);
    assert_eq!(status().await.unwrap()["selected"], before["selected"]);
    drop(session);
    assert_eq!(fs::read_to_string(marker).unwrap(), "studio");
    assert_eq!(
        k.db()
            .read(|db| Ok(db.query_row("SELECT count(*) FROM usage_records", [], |r| r.get::<_, i64>(0))?))
            .unwrap(),
        0
    );
    let stopped = owner
        .call(
            PROGRAM,
            json!({"action":"check","hourly":false,
        "preference":saved["release_check"]["preference"]}),
        )
        .await
        .unwrap();
    assert_eq!(stopped["release_check"]["automatic_downloads"], false);
    assert!(stopped["release_check"]["next_check_at"].is_null());
    k.shutdown().await;
}

#[tokio::test]
async fn hourly_consent_never_runs_a_new_program_or_overrides_a_failed_activation_probe() {
    let tmp = tempfile::tempdir().unwrap();
    let m = pinned(tmp.path());
    let clock = Clock::manual(0);
    automatic(&m, &clock);
    let before = m.status(0).unwrap();
    let (mismatch, bytes) = bundle("0.10.0", release::TARGET, "0.9.9", "");
    clock.advance(HOUR);
    // A --version probe would fail. Only the owner's use action may run it.
    stage(&m, &clock, &mismatch, &bytes).await.unwrap();
    let codex = Codex::at(None, tmp.path().join("isolated"));
    let saved = m.status(clock.now()).unwrap();
    assert!(m.select(&codex, &saved.revision, Some(mismatch.sha256)).await.is_err());
    assert_eq!(m.status(clock.now()).unwrap().selected, before.selected);
    for version in ["0.11.0", "0.12.0", "0.13.0"] {
        let (newer, bytes) = release(version);
        clock.advance(HOUR);
        stage(&m, &clock, &newer, &bytes).await.unwrap();
    }
    clock.advance(HOUR);
    m.hourly_check(&clock, || Ok(true), |_| async { Ok(Some(release("0.14.0").0)) }, no_download)
        .await
        .unwrap();
    let full = m.status(clock.now()).unwrap();
    assert_eq!(full.copies.len(), 5);
    assert_eq!(full.selected, before.selected);
    assert_eq!(full.available.unwrap().version, "0.14.0");
}
