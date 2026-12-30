//! Local archive, registry responses and ACP process. No vendor package or network.
use super::super::{Checks, tests::add};
use super::*;
use crate::{
    acp::{Acp, catalog},
    backend::{Backend, FixKind, Found, SignIn, SignInWay},
    manage::{ProviderKind, Providers},
    process::Launch,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{
    Autonomy, Code, HOUR, Module, Setup,
    testkit::{agent, eventually, kernel, owner},
};
use flate2::{Compression, write::GzEncoder};
use serde_json::json;
use sha2::{Digest, Sha512};
use std::{fs, future::pending, sync::Arc};

const OP: &str = "providers.opencode_program";
const STATUS: &str = "providers.opencode_status";

fn fixture(version: &str, reported: &str, package: &str) -> (CodexRelease, Vec<u8>) {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    add(&mut tar, "package/package.json", &json!({"name":package,"version":version}).to_string());
    let script=r#"#!/bin/sh
[ "$OPENCODE_DISABLE_AUTOUPDATE" = "1" ] || exit 2
[ -z "$OPENCODE_API_KEY$OPENAI_API_KEY$CODEX_HOME" ] || exit 3
[ -n "$XDG_DATA_HOME" ] && [ -n "$HOME" ] || exit 4
if [ "$1" = "--version" ]; then echo 'REPORT'; exit; fi
[ "$1" = acp ] || exit 5
i=0
while IFS= read -r line; do
  case "$line" in
    *'"initialize"'*) result='{"protocolVersion":1,"agentCapabilities":{"auth":{"status":{}}},"agentInfo":{"name":"fixture","version":"REPORT"}}';;
    *'"auth/status"'*) result='{"state":"unauthenticated"}';;
    *'"session/new"'*) echo opened > "$HOME/checked"
      if [ -f "$HOME/refuse" ]; then
        printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"Authentication required"}}\n' "$((i+1))"
        i=$((i+1))
        continue
      fi
      if [ -f "$HOME/empty" ]; then
        result='{"sessionId":"fixture"}'
      else
        result='{"sessionId":"fixture","models":{"currentModelId":"opencode/beam-free","availableModels":[{"modelId":"opencode/beam-free","name":"Beam Free"}]}}'
      fi;;
    *) exit 6;;
  esac
  i=$((i+1))
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$i" "$result"
done
"#.replace("REPORT",reported);
    add(&mut tar, "package/bin/opencode", &script);
    let bytes = tar.into_inner().unwrap().finish().unwrap();
    let r = CodexRelease {
        version: version.into(),
        bytes: bytes.len() as u64,
        digest: hex::encode(Sha512::digest(&bytes)),
    };
    (r, bytes)
}

async fn receive(r: CodexRelease, archive: PathBuf, job: Arc<Progress>, bytes: &[u8]) -> Result<()> {
    let stream = futures::stream::iter(bytes.chunks(17).map(Ok::<_, ()>));
    release::receive_with::<Sha512, _, _>(&r, &archive, &job, stream).await?;
    assert_eq!(job.status().received, r.bytes);
    Ok(())
}

async fn save(m: &Copies, r: &CodexRelease, bytes: &[u8]) -> Result<()> {
    Checks::check(&m.root, &Clock::manual(0), false, |_| async { Ok(Some(r.clone())) }).await?;
    m.fetch(&r.version, &r.digest, |r, path, job| receive(r, path, job, bytes)).await
}

async fn select(m: &Copies, r: &CodexRelease) -> Result<()> {
    m.switch_opencode(&m.library()?.revision, Some(r.digest.clone()), |_, save| save()).await
}

#[test]
fn registry_requires_the_exact_platform_stable_version_url_size_and_integrity() {
    let pin = npm::pinned();
    assert!(npm::allowed(&pin));
    assert!(release::digest(npm::binary()));
    let mut changed = pin.clone();
    changed.bytes += 1;
    assert!(!npm::allowed(&changed));
    let version = "2.900.0";
    let v = json!({"name":npm::name(),"version":version,"dist":{
        "tarball":format!("https://registry.npmjs.org/{}/-/cli-darwin-{}-{version}.tgz",npm::name(),npm::ARCH),
        "integrity":format!("sha512-{}",STANDARD.encode([7;64]))
    }});
    assert_eq!(npm::platform(&v, version, 120).unwrap().digest, "07".repeat(64));
    for (field, value) in [
        ("/name", "another"),
        ("/version", "2.900.0-rc"),
        ("/dist/tarball", "https://example.test/cli"),
        ("/dist/integrity", "sha512-YQ=="),
    ] {
        let mut wrong = v.clone();
        *wrong.pointer_mut(field).unwrap() = value.into();
        assert!(npm::platform(&wrong, version, 120).is_err());
    }
    for n in [0, 513 * 1024 * 1024] {
        assert!(npm::platform(&v, version, n).is_err());
    }
}

#[tokio::test]
async fn update_is_staged_not_started_then_checked_pinned_restarted_and_rolled_back() {
    let tmp = tempfile::tempdir().unwrap();
    let m = Copies::opencode(tmp.path().join("copies"));
    let (one, bytes) = fixture("2.901.0", "2.901.0", &npm::name());
    save(&m, &one, &bytes).await.unwrap();
    assert!(m.selected().await.unwrap().is_none());
    select(&m, &one).await.unwrap();
    let original = m.selected().await.unwrap().unwrap();
    let clock = Clock::manual(0);
    Checks::set_hourly(&m.root, 0, true, Some("")).unwrap();
    let preference = json!(m.opencode_status(0, false).unwrap())["release_check"]["preference"]
        .as_str()
        .unwrap()
        .to_owned();
    Checks::set_downloads(&m.root, &preference, true).unwrap();
    clock.advance(HOUR);
    let (two, next) = fixture("2.902.0", "2.902.0", &npm::name());
    m.hourly_check(
        &clock,
        || Ok(true),
        |_| async { Ok(Some(two.clone())) },
        |r, path, job| receive(r, path, job, &next),
    )
    .await
    .unwrap();
    let reopened = Copies::opencode(m.root.clone());
    assert_eq!(reopened.selected().await.unwrap(), Some(original.clone()));
    select(&reopened, &two).await.unwrap();
    assert_eq!(m.selected_version().unwrap().as_deref(), Some("2.902.0"));
    let (broken, wrong) = fixture("2.903.0", "other", &npm::name());
    save(&m, &broken, &wrong).await.unwrap();
    assert!(select(&m, &broken).await.is_err());
    assert_eq!(m.selected_version().unwrap().as_deref(), Some("2.902.0"));
    select(&m, &one).await.unwrap();
    assert_eq!(reopened.selected().await.unwrap(), Some(original.clone()));
    fs::write(&original, "changed").unwrap();
    assert!(reopened.selected().await.is_err());
    assert!(m.remove(&m.library().unwrap().revision, &one.digest).is_err());
    select(&m, &two).await.unwrap();
    m.remove(&m.library().unwrap().revision, &one.digest).unwrap();
    assert!(!original.exists());
}

#[tokio::test]
async fn offline_changed_bytes_wrong_platform_cancel_and_interruption_keep_the_pin() {
    let tmp = tempfile::tempdir().unwrap();
    let m = Copies::opencode(tmp.path().join("copies"));
    let (one, bytes) = fixture("2.901.0", "2.901.0", &npm::name());
    save(&m, &one, &bytes).await.unwrap();
    select(&m, &one).await.unwrap();
    let clock = Clock::manual(0);
    assert!(
        Checks::check(&m.root, &clock, false, |_| async { Err(Error::unavailable("offline")) })
            .await
            .is_err()
    );
    assert!(m.status(0).unwrap().available.is_none());
    let (other, bytes) = fixture("2.902.0", "2.902.0", "another");
    assert!(save(&m, &other, &bytes).await.is_err());
    let (r, mut bytes) = fixture("2.902.0", "2.902.0", &npm::name());
    bytes[3] ^= 1;
    assert!(save(&m, &r, &bytes).await.is_err());
    let hold = |_, _, _| pending();
    let mut transfer = Box::pin(m.fetch(&r.version, &r.digest, hold));
    assert!(futures::poll!(&mut transfer).is_pending());
    let id = m.status(0).unwrap().download.unwrap().id;
    assert!(m.cancel("wrong").is_err());
    m.cancel(&id).unwrap();
    transfer.await.unwrap();
    assert_eq!(m.status(0).unwrap().download_recovery.unwrap().outcome, DownloadOutcome::Cancelled);
    let mut retry = Box::pin(m.fetch(&r.version, &r.digest, hold));
    assert!(futures::poll!(&mut retry).is_pending());
    assert!(m.cancel(&id).is_err());
    drop(retry);
    let restarted = Copies::opencode(m.root.clone());
    let s = restarted.status(0).unwrap();
    assert_eq!(s.download_recovery.unwrap().outcome, DownloadOutcome::Interrupted);
    assert_eq!(s.copies, vec![one.clone()]);
    assert_eq!(s.selected, Some(one.digest));
}

#[tokio::test]
async fn only_system_opencode_offers_terminal_login_after_an_auth_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let m = Copies::opencode(tmp.path().join("copies"));
    let (r, bytes) = fixture("2.900.0", "2.900.0", &npm::name());
    save(&m, &r, &bytes).await.unwrap();
    select(&m, &r).await.unwrap();
    // Give the system stand-in its own temporary home too. Only selection decides the login route.
    let system = tmp.path().join("system");
    let fixed = managed_launch(m.selected().await.unwrap().unwrap(), &system).unwrap();
    let private = tmp.path().join("private");
    let about = catalog::known().into_iter().find(|p| p.id == "opencode").unwrap();
    let mut acp = Acp::new(about, Some(fixed), private.clone());
    acp.copies = Some(m);
    let acp = Arc::new(acp);
    let providers = Providers::only(vec![("opencode", "OpenCode", ProviderKind::Program, acp.clone())]);
    let k = kernel(vec![Box::new(providers)]).await;
    let user = owner(&k);
    eventually("initial OpenCode check", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT glanced_at IS NOT NULL FROM providers WHERE id='opencode'",
                    [],
                    |row| row.get::<_, bool>(0),
                )?)
            })
            .unwrap()
    })
    .await;
    let connect = json!({"id":"opencode","agreed":true,"reviewed_access":acp.before()});
    let listed = user.call("providers.connect", connect.clone()).await.unwrap();
    assert_eq!(listed["models"][0]["id"], "opencode/beam-free");
    let denied = acp.sign_in(SignInWay::Browser).await.unwrap_err();
    assert_eq!(denied.code, Code::NotAllowedNow);
    assert!(denied.message.contains("OpenCode Go"));
    for mode in ["empty", "refuse"] {
        fs::write(private.join("home").join(mode), "").unwrap();
        let p = user.call("providers.connect", connect.clone()).await.unwrap();
        assert_eq!(p["models"], json!([]));
        assert!(p["answered_at"].is_null());
        assert_eq!(p["reason"], denied.message);
        assert_eq!(p["fix"]["kind"], "check_again");
        assert!(p["fix"]["command"].is_null());
    }
    let test = user.call("providers.test", json!({"id":"opencode","model":"default"})).await.unwrap();
    assert_eq!(test["ok"], false);
    assert_eq!(test["provider"]["fix"]["kind"], "check_again");
    assert!(test["message"].as_str().unwrap().contains(&denied.message));
    assert!(!system.join("home/checked").exists());
    user.call("providers.disconnect", json!({"id":"opencode"})).await.unwrap();
    let m = acp.copies.as_ref().unwrap();
    m.switch_opencode(&m.library().unwrap().revision, None, |_, save| save()).await.unwrap();
    for mode in ["empty", "refuse"] {
        fs::write(system.join("home").join(mode), "").unwrap();
        let h = acp.connection_catalog().await;
        assert_eq!(h.found, Found::NeedsSignIn);
        let fix = h.fix.unwrap();
        assert_eq!(fix.kind, FixKind::SignIn);
        assert_eq!(fix.command.as_deref(), Some("opencode auth login"));
    }
    assert!(matches!(acp.sign_in(SignInWay::Browser).await.unwrap(),
        SignIn::Command { command, .. } if command == "opencode auth login"));
    k.shutdown().await;
}

#[tokio::test]
async fn real_owner_operation_uses_the_reviewed_program_and_private_no_key_session() {
    let tmp = tempfile::tempdir().unwrap();
    let system = tmp.path().join("system");
    fs::write(&system, "untouched").unwrap();
    let about = catalog::known().into_iter().find(|p| p.id == "opencode").unwrap();
    let mut acp = Acp::new(about, Some(Launch::new(&system, &[])), tmp.path().join("private"));
    let (r, bytes) = fixture("2.900.0", "2.900.0", &npm::name());
    let mut copies = Copies::opencode(tmp.path().join("copies"));
    let archive =
        format!("https://registry.npmjs.org/{}/-/cli-darwin-{}-2.900.0.tgz", npm::name(), npm::ARCH);
    let metadata = format!("https://registry.npmjs.org/@opencode%2fcli-darwin-{}/2.900.0", npm::ARCH);
    let requests = Arc::new(std::sync::Mutex::new(vec![]));
    let calls = requests.clone();
    copies.opencode.as_mut().unwrap().fixture = Some(Box::new(move |address, head| {
        use axum::http::Response;
        calls.lock().unwrap().push((address.to_string(), head));
        let body = match (address, head) {
            ("https://registry.npmjs.org/@opencode%2fcli/latest", false) => {
                json!({"name":"@opencode/cli","version":"2.900.0"}).to_string().into_bytes()
            }
            (url, false) if url == metadata => {
                let integrity = format!("sha512-{}", STANDARD.encode(Sha512::digest(&bytes)));
                json!({"name":npm::name(),"version":"2.900.0",
                       "dist":{"tarball":archive,"integrity":integrity}})
                .to_string()
                .into_bytes()
            }
            (url, true) if url == archive => {
                let size = Response::builder().header("content-length", bytes.len());
                return Ok(size.body(Vec::<u8>::new()).unwrap().into());
            }
            (url, false) if url == archive => bytes.clone(),
            _ => panic!("unexpected registry request"),
        };
        Ok(Response::new(body).into())
    }));
    acp.copies = Some(copies);
    let acp = Arc::new(acp);
    let m = acp.copies.as_ref().unwrap();
    let providers = Providers::only(vec![("opencode", "OpenCode", ProviderKind::Program, acp.clone())]);
    let k = kernel(vec![Box::new(providers)]).await;
    let user = owner(&k);
    assert!(requests.lock().unwrap().is_empty());
    let offered = user.call(OP, json!({"action":"check"})).await.unwrap();
    assert_eq!(offered["available"]["digest"], r.digest);
    let mut download = json!({"action":"download","digest":r.digest,"version":r.version,"bytes":r.bytes});
    download["bytes"] = (r.bytes + 1).into();
    assert!(user.call(OP, download.clone()).await.is_err());
    assert_eq!(requests.lock().unwrap().len(), 3);
    download["bytes"] = r.bytes.into();
    let staged = user.call(OP, download).await.unwrap();
    assert!(staged["selected"].is_null());
    assert_eq!(requests.lock().unwrap().len(), 4);
    let status = user.call(STATUS, json!({})).await.unwrap();
    assert_eq!(status["baseline"]["version"], "2.4.5");
    assert_eq!(status["copies"][0]["digest"], r.digest);
    assert_eq!(status["release_check"]["hourly"], false);
    let action = json!({"action":"use","revision":status["revision"],"digest":r.digest});
    let entry = k.ext::<crate::ProviderHub>().unwrap().entry("opencode").unwrap();
    let checking = entry.looking.lock().await;
    assert_eq!(user.call(OP, action.clone()).await.unwrap_err().code, Code::Conflict);
    assert!(m.selected().await.unwrap().is_none());
    drop(checking);
    let after = user.call(OP, action.clone()).await.unwrap();
    assert!(user.call(OP, action).await.is_err());
    let marker = tmp.path().join("private/home/checked");
    assert!(!marker.exists());
    assert_eq!(acp.glance().await.version.as_deref(), Some("2.900.0"));
    let connection = user
        .call("providers.connect", json!({"id":"opencode","agreed":true,"reviewed_access":acp.before()}))
        .await
        .unwrap();
    assert_eq!(connection["models"][0]["id"], "opencode/beam-free");
    assert!(marker.exists());
    let (update, bytes) = fixture("2.901.0", "2.901.0", &npm::name());
    save(m, &update, &bytes).await.unwrap();
    let revision = m.library().unwrap().revision;
    let mut activate = json!({"action":"use","digest":update.digest,"revision":revision});
    assert_eq!(user.call(OP, activate.clone()).await.unwrap_err().code, Code::Conflict);
    activate["reviewed_connection"] = "stale".into();
    assert_eq!(user.call(OP, activate.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(m.library().unwrap().selected.unwrap(), after["selected"]);
    let listed = user.call("providers.list", json!({})).await.unwrap();
    activate["reviewed_connection"] = listed[0]["continuity"]["revision"].clone();
    let updated = user.call(OP, activate).await.unwrap();
    assert_eq!(updated["selected"], update.digest);
    let system_action = json!({"action":"use_system","revision":updated["revision"]});
    assert!(user.call(OP, system_action.clone()).await.is_err());
    let path = m.selected().await.unwrap().unwrap();
    fs::write(path, "changed").unwrap();
    assert_eq!(acp.connection_catalog().await.found, crate::backend::Found::Broken);
    user.call("providers.disconnect", json!({"id":"opencode"})).await.unwrap();
    let back = user.call(OP, system_action).await.unwrap();
    assert!(back["selected"].is_null());
    assert_eq!(fs::read_to_string(system).unwrap(), "untouched");
    k.shutdown().await;
}

struct Level(Autonomy);
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

#[tokio::test]
async fn only_the_local_owner_can_read_or_change_the_library() {
    use Autonomy::*;
    for level in [Suggest, Prepare, WithinLimits, Autonomous] {
        let k = kernel(vec![Box::new(Providers::only(vec![])), Box::new(Level(level))]).await;
        for caller in [
            agent(&k, "helper"),
            owner(&k).with_remote_origin(true),
            owner(&k).with_paired(true),
            owner(&k).with_local_script(),
        ] {
            for (op, arg) in [
                (STATUS, json!({})),
                (OP, json!({"action":"check"})),
                (OP, json!({"action":"check","hourly":true,"preference":""})),
                (OP, json!({"action":"use_system","revision":"old"})),
            ] {
                assert_eq!(caller.call(op, arg).await.unwrap_err().code, Code::Denied);
            }
        }
        assert_eq!(
            owner(&k).call(OP, json!({"action":"check","url":"elsewhere"})).await.unwrap_err().code,
            Code::InvalidInput
        );
        k.shutdown().await;
    }
}
