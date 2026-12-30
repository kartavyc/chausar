//! All artifacts are generated here. No vendor command, release server or real account.
#[cfg(unix)]
mod updates;
use super::download::DownloadOutcome;
use super::*;
use flate2::{Compression, write::GzEncoder};
use serde_json::json;
use sha2::{Digest, Sha256};
#[cfg(unix)]
use std::path::Path;

pub(super) fn add(t: &mut tar::Builder<GzEncoder<Vec<u8>>>, path: &str, data: &str) {
    let mut h = tar::Header::new_ustar();
    h.set_size(data.len() as u64);
    h.set_mode(0o755);
    h.set_cksum();
    t.append_data(&mut h, path, data.as_bytes()).unwrap();
}

fn bundle(version: &str, target: &str, reported: &str, extra: &str) -> (CodexRelease, Vec<u8>) {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let manifest = json!({"layoutVersion":1,"target":target,"version":version,"variant":"codex",
        "entrypoint":"bin/codex","execServer":"bin/codex-exec-server","pathDir":"codex-path","resourcesDir":"codex-resources"});
    let script = r#"#!/bin/sh
[ "$HOME" = "$CODEX_HOME" ] || exit 3
[ -z "$OPENAI_API_KEY" ] || exit 3
if [ "$1" = "--version" ]; then echo "codex-cli REPORT"; exit; fi
[ "$1" = "app-server" ] || exit 4
i=0
while IFS= read -r line; do
  case "$line" in
    *'"initialize"'*) result='{"userAgent":"chausar/VERSION (test)"}';;
    *'"initialized"'*) continue;;
    *'"config/read"'*) result='{"config":{"cli_auth_credentials_store":"file"}}';;
    *) exit 5;;
  esac
  i=$((i+1))
  printf '{"id":%s,"result":%s}\n' "$i" "$result"
done
"#
    .replace("VERSION", version)
    .replace("REPORT", reported);
    add(&mut tar, "codex-package.json", &manifest.to_string());
    add(&mut tar, "bin/codex", &script);
    add(&mut tar, "bin/codex-code-mode-host", "helper");
    add(&mut tar, "codex-path/rg", "search");
    if extra != "missing" {
        add(&mut tar, "bin/codex-exec-server", "helper");
    }
    if extra == "unknown" {
        add(&mut tar, "bin/extra", "unexpected");
    }
    if extra == "link" {
        let mut h = tar::Header::new_ustar();
        h.set_size(0);
        h.set_mode(0o755);
        h.set_entry_type(tar::EntryType::Symlink);
        tar.append_link(&mut h, "bin/codex", "bin/codex-code-mode-host").unwrap();
    }
    let bytes = tar.into_inner().unwrap().finish().unwrap();
    (
        CodexRelease {
            version: version.into(),
            bytes: bytes.len() as u64,
            digest: hex::encode(Sha256::digest(&bytes)),
        },
        bytes,
    )
}

async fn fake(copies: &Copies, r: &CodexRelease, bytes: &[u8]) -> Result<()> {
    Checks::check(&copies.root, &Clock::manual(0), false, |_| async { Ok(Some(r.clone())) }).await?;
    copies
        .fetch(&r.version, &r.digest, |r, archive, job| async move {
            let chunks = futures::stream::iter(bytes.chunks(11).map(Ok::<_, ()>));
            release::receive(&r, &archive, &job, chunks).await?;
            assert_eq!(job.status().received, r.bytes);
            Ok(())
        })
        .await
}

#[tokio::test]
async fn wrong_layout_platform_and_truncated_data_do_not_make_a_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let copies = Copies::new(tmp.path().join("library"));
    for (target, extra) in
        [("other", ""), (release::TARGET, "missing"), (release::TARGET, "unknown"), (release::TARGET, "link")]
    {
        let (r, bytes) = bundle("0.181.0", target, "0.181.0", extra);
        assert!(fake(&copies, &r, &bytes).await.is_err());
    }
    let (r, mut bytes) = bundle("0.181.0", release::TARGET, "0.181.0", "");
    assert!(fake(&copies, &r, &bytes[1..]).await.is_err());
    bytes[1] ^= 1;
    assert!(fake(&copies, &r, &bytes).await.is_err());
    assert!(copies.library().unwrap().copies.is_empty());
    assert_eq!(copies.status(0).unwrap().download_recovery.unwrap().outcome, DownloadOutcome::Failed);
    assert!(
        fs::read_dir(&copies.root)
            .unwrap()
            .all(|entry| { !entry.unwrap().file_name().to_string_lossy().starts_with("get_") })
    );
    assert!(copies.selected().await.unwrap().is_none());
}

#[cfg(unix)]
#[tokio::test]
async fn cancelled_interrupted_and_failed_updates_keep_the_verified_choice_and_can_be_retried() {
    let tmp = tempfile::tempdir().unwrap();
    let codex = Codex::at(None, tmp.path().join("isolated"));
    let m = Copies::new(tmp.path().join("library"));
    let restarted = Copies::new(m.root.clone());
    let (one, bytes) = bundle("0.181.0", release::TARGET, "0.181.0", "");
    fake(&m, &one, &bytes).await.unwrap();
    let revision = m.library().unwrap().revision;
    m.select(&codex, &revision, Some(one.digest.clone())).await.unwrap();
    let revision = m.library().unwrap().revision;
    let working = m.selected().await.unwrap().unwrap();
    let (two, valid) = bundle("0.182.0", release::TARGET, "0.182.0", "");
    let clock = Clock::manual(0);
    Checks::check(&m.root, &clock, false, |_| async { Ok(Some(two.clone())) }).await.unwrap();

    let hold = |_, _, _| std::future::pending();
    let mut first = Box::pin(m.fetch(&two.version, &two.digest, hold));
    assert!(futures::poll!(&mut first).is_pending());
    let first_id = m.status(0).unwrap().download.unwrap().id;
    assert!(restarted.status(0).unwrap().download_recovery.is_none());
    assert_eq!(restarted.fetch(&two.version, &two.digest, hold).await.unwrap_err().code, Code::Conflict);
    assert_eq!(restarted.select(&codex, &revision, None).await.unwrap_err().code, Code::Conflict);
    m.cancel(&first_id).unwrap();
    first.await.unwrap();
    assert!(!m.root.join(&first_id).exists());
    let cancelled = restarted.status(0).unwrap().download_recovery.unwrap();
    assert_eq!(cancelled.outcome, DownloadOutcome::Cancelled);
    assert_eq!(cancelled.release, two);

    let mut second = Box::pin(m.fetch(&two.version, &two.digest, hold));
    assert!(futures::poll!(&mut second).is_pending());
    let second_id = m.status(0).unwrap().download.unwrap().id;
    assert!(m.cancel(&first_id).is_err(), "an old cancel cannot stop a retry");
    drop(second);
    let status = restarted.status(0).unwrap();
    assert!(status.download.is_none());
    assert_eq!(status.download_recovery.unwrap().outcome, DownloadOutcome::Interrupted);
    // A process exit can leave both staging and a package renamed before the library saved.
    fs::create_dir(m.root.join(&second_id)).unwrap();
    fs::write(m.root.join(&second_id).join("download"), "partial").unwrap();
    fs::create_dir(m.root.join(&two.digest)).unwrap();
    assert!(fake(&restarted, &two, &valid[1..]).await.is_err());
    assert!(!m.root.join(&second_id).exists());
    assert_eq!(m.status(0).unwrap().download_recovery.unwrap().outcome, DownloadOutcome::Failed);
    assert_eq!(m.library().unwrap().revision, revision);
    assert_eq!(m.selected().await.unwrap(), Some(working.clone()));

    let (new_offer, _) = bundle("0.183.0", release::TARGET, "0.183.0", "");
    Checks::check(&m.root, &clock, false, |_| async { Ok(Some(new_offer)) }).await.unwrap();
    assert!(m.fetch(&two.version, &two.digest, |_, _, _| async { panic!("stale offer") }).await.is_err());
    fake(&restarted, &two, &valid).await.unwrap();
    let status = m.status(0).unwrap();
    assert!(status.download_recovery.is_none());
    assert_eq!(status.selected, Some(one.digest.clone()));
    assert_eq!(m.selected().await.unwrap(), Some(working));
    assert_eq!(status.copies, vec![one, two]);
}

#[cfg(unix)]
#[tokio::test]
async fn new_copy_is_checked_and_inactive_until_selected_with_reversible_version_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut codex = Codex::at(None, tmp.path().join("isolated"));
    codex.copies = Some(Copies::new(tmp.path().join("library")));
    let m = codex.copies.as_ref().unwrap();
    let (one, bytes) = bundle("0.181.0", release::TARGET, "0.181.0", "");
    fake(m, &one, &bytes).await.unwrap();
    assert!(m.selected().await.unwrap().is_none());
    let before = m.library().unwrap().revision;
    m.select(&codex, &before, Some(one.digest.clone())).await.unwrap();
    let program = m.root.join(&one.digest).join("bin/codex");
    assert_eq!(m.selected_version().unwrap().as_deref(), Some("0.181.0"));
    let selected = codex.launch().await.unwrap().unwrap();
    assert_eq!(selected.program, program);
    assert!(selected.args.iter().any(|arg| arg == "check_for_update_on_startup=false"));
    assert!(selected.env.iter().any(|(name, path)| name == "CODEX_HOME" && Path::new(path) == codex.home()));
    let (two, broken) = bundle("0.182.0", release::TARGET, "0.181.0", "");
    assert!(fake(m, &two, &broken).await.is_err());
    assert_eq!(m.selected().await.unwrap(), Some(program.clone()));
    let (two, valid) = bundle("0.182.0", release::TARGET, "0.182.0", "");
    fake(m, &two, &valid).await.unwrap();
    let revision = m.library().unwrap().revision;
    assert!(m.select(&codex, &before, None).await.is_err());
    assert!(m.remove(&revision, &one.digest).is_err());
    let lock = codex.live.lock().await;
    assert!(m.select(&codex, &revision, None).await.is_err());
    drop(lock);
    m.select(&codex, &revision, Some(two.digest.clone())).await.unwrap();
    assert!(m.selected().await.unwrap().unwrap().starts_with(m.root.join(&two.digest)));
    let restored = Copies::new(m.root.clone());
    restored.select(&codex, &restored.library().unwrap().revision, Some(one.digest.clone())).await.unwrap();
    assert_eq!(restored.selected().await.unwrap(), Some(program.clone()));
    let helper = m.root.join(&one.digest).join("codex-path/rg");
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(m.selected_version().is_err(), "discovery must not claim a broken helper is usable");
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(m.selected_version().unwrap().as_deref(), Some("0.181.0"));
    fs::write(&helper, "changed").unwrap();
    assert!(codex.launch().await.is_err(), "no fallback to a different program");
    m.select(&codex, &m.library().unwrap().revision, None).await.unwrap();
    assert!(m.selected().await.unwrap().is_none());
    m.remove(&m.library().unwrap().revision, &one.digest).unwrap();
    assert!(!program.exists());
    assert!(m.root.join(&two.digest).exists());
}

#[tokio::test]
async fn cancellation_and_review_match_only_the_exact_download() {
    let tmp = tempfile::tempdir().unwrap();
    let m = Copies::new(tmp.path().join("library"));
    let (r, _) = bundle("0.181.0", release::TARGET, "0.181.0", "");
    Checks::check(&m.root, &Clock::manual(0), false, |_| async { Ok(Some(r.clone())) }).await.unwrap();
    assert_eq!(m.offer(&r.version, &r.digest).unwrap(), r);
    assert!(m.offer("0.182.0", &r.digest).is_err());
    assert!(m.offer(&r.version, "different").is_err());
    let job = Arc::new(Progress::new(r));
    *m.job.lock().unwrap() = Some(job.clone());
    assert!(m.cancel("old").is_err());
    assert!(!job.stop.is_cancelled());
    m.cancel(&job.id).unwrap();
    assert!(job.stop.is_cancelled());
}

#[tokio::test]
async fn automatic_check_needs_consent_and_a_selected_chausar_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let m = Copies::new(tmp.path().join("library"));
    let other = Copies::new(tmp.path().join("other-profile"));
    let clock = Clock::manual(0);
    let no_download = |_, _, _| async { panic!("metadata only") };
    let no_fetch = |_| async { panic!("a check was not authorized or due") };
    m.hourly_check(&clock, || Ok(true), no_fetch, no_download).await.unwrap();
    Checks::set_hourly(&m.root, clock.now(), true, None).unwrap();
    clock.advance(chausar_kernel::HOUR);
    // Using the system copy, or having no installed copy, never triggers a check.
    m.hourly_check(&clock, || Ok(true), no_fetch, no_download).await.unwrap();
    let (one, _) = bundle("0.181.0", release::TARGET, "0.181.0", "");
    let (two, _) = bundle("0.182.0", release::TARGET, "0.182.0", "");
    for copies in [&m, &other] {
        fs::create_dir_all(&copies.root).unwrap();
        let mut lib = Library {
            revision: String::new(),
            selected: Some(one.digest.clone()),
            copies: vec![serde_json::from_value(json!({"release": one, "hashes": {}})).unwrap()],
            download_attempt: None,
            reviewed_through: None,
        };
        copies.save(&mut lib).unwrap();
    }
    let revision = m.library().unwrap().revision;
    let restarted = Copies::new(m.root.clone());
    other.hourly_check(&clock, || Ok(true), no_fetch, no_download).await.unwrap();
    restarted
        .hourly_check(&clock, || Ok(true), |_| async { Ok(Some(two.clone())) }, no_download)
        .await
        .unwrap();
    m.hourly_check(&clock, || Ok(true), no_fetch, no_download).await.unwrap();
    assert_eq!(m.offer(&two.version, &two.digest).unwrap(), two);
    assert!(m.offer(&two.version, &one.digest).is_err());
    assert_eq!(m.library().unwrap().revision, revision);
    assert_eq!(m.library().unwrap().selected, Some(one.digest));
    assert_eq!(m.library().unwrap().copies.len(), 1);
    assert!(!m.root.join(&two.digest).exists());
    Checks::set_hourly(&m.root, clock.now(), false, None).unwrap();
    clock.advance(2 * chausar_kernel::HOUR);
    restarted.hourly_check(&clock, || Ok(true), no_fetch, no_download).await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn switching_checks_activity_and_the_review_again_after_verification() {
    let tmp = tempfile::tempdir().unwrap();
    let codex = Codex::at(None, tmp.path().join("isolated"));
    let m = Copies::new(tmp.path().join("library"));
    let (one, bytes) = bundle("0.181.0", release::TARGET, "0.181.0", "");
    fake(&m, &one, &bytes).await.unwrap();
    let before = m.library().unwrap().revision;
    let held = codex.live.lock().await;
    assert!(codex.switch_busy());
    let result = m.select_checked(&codex, &before, Some(one.digest.clone()), || panic!("busy")).await;
    assert_eq!(result.unwrap_err().code, Code::Conflict);
    drop(held);
    assert!(!codex.switch_busy());
    let checked = std::cell::Cell::new(false);
    let result = m
        .select_checked(&codex, &before, Some(one.digest), || {
            if checked.replace(true) { Err(stale()) } else { Ok(()) }
        })
        .await;
    assert_eq!(result.unwrap_err().code, Code::Conflict);
    assert_eq!(m.library().unwrap().revision, before);
    assert!(m.selected().await.unwrap().is_none());
}
