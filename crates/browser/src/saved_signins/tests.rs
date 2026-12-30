mod import;

use super::*;
use crate::BrowserModule;
use chausar_kernel::vault::BROWSER_SAVED_SIGNIN_PREFIX;
use chausar_kernel::{Actor, Autonomy, Clock, Home, Kernel, Module, Options, Role, Sealer, testkit};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub(super) const PROFILE: &str = "bprof_fixture";
pub(super) const OTHER: &str = "bprof_fixture_extra";
const SITE: &str = "https://catalog.test";
const USERNAME: &str = "fictional-vault-name";
const PASSWORD: &str = "fictional-vault-value";
const LIST: &str = "browser.saved_signins_list";
const CREATE: &str = "browser.saved_signins_create";
const UPDATE: &str = "browser.saved_signins_update";
const DELETE: &str = "browser.saved_signins_delete";
const LOCK: &str = "browser.saved_signins_lock";
const UNLOCK: &str = "browser.saved_signins_unlock";

#[derive(Default)]
struct Sealing {
    refuse_credentials: AtomicBool,
    credential_opens: AtomicUsize,
}

impl Sealer for Sealing {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>> {
        if plain.starts_with(b"[") && self.refuse_credentials.load(Ordering::Relaxed) {
            // The ordinary API would log a detail. The guarded call must strip this one.
            return Err(Error::internal(String::from_utf8_lossy(plain)));
        }
        testkit::PlainSealer.seal(plain)
    }

    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        let plain = testkit::PlainSealer.open(sealed)?;
        if plain.starts_with(b"[") {
            self.credential_opens.fetch_add(1, Ordering::Relaxed);
            return Err(Error::internal("Saved sign-in management opened a credential."));
        }
        Ok(plain)
    }
}

struct Level(Autonomy);

#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "saved_signins_test"
    }

    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
        s.provide(Arc::new(Session::new(Instant::now())));
    }
}

pub(super) struct Fixture {
    home: Home,
    sealing: Arc<Sealing>,
}

impl Fixture {
    pub(super) fn new() -> Self {
        Self { home: testkit::temp_home(), sealing: Arc::new(Sealing::default()) }
    }

    pub(super) fn open(&self, autonomy: Autonomy) -> Kernel {
        Kernel::open(
            Options {
                home: self.home.clone(),
                clock: Clock::manual(testkit::START),
                sealer: self.sealing.clone(),
                slots: 1,
            },
            vec![Box::new(BrowserModule), Box::new(Level(autonomy))],
        )
        .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.home.root());
    }
}

pub(super) fn profile(k: &Kernel, ws: &str, id: &str, kind: &str) {
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO browser_profiles(id,workspace_id,name,kind,headless,created_at,updated_at)
             VALUES(?1,?2,'Fixture',?3,1,0,0)",
                params![id, ws, kind],
            )?;
            Ok(())
        })
        .unwrap();
}

fn entry(profile: &str, origin: &str) -> Value {
    json!({"profile": profile, "origin": origin, "username": USERNAME, "password": PASSWORD})
}

fn target(profile: &str, entry: &Value) -> Value {
    json!({"profile": profile, "id": entry["id"], "revision": entry["revision"]})
}

async fn invoke(c: &Ctx, op: &str, input: Value) -> Value {
    c.call_saved_signins(&c.k.ext::<Session>().unwrap(), op, input).await.unwrap()
}

async fn refuted(c: &Ctx, op: &str, input: Value, code: Code) {
    let err = c
        .call_saved_signins(&c.k.ext::<Session>().unwrap(), op, input)
        .await
        .expect_err("expected a refusal");
    assert_eq!(err.code, code);
    let wire = serde_json::to_string(&err).unwrap();
    assert!([SITE, USERNAME, PASSWORD].iter().all(|value| !wire.contains(*value)));
}

#[tokio::test]
async fn management_is_unavailable_to_agents_workflows_and_other_hosts_at_every_autonomy() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let f = Fixture::new();
        let k = f.open(level);
        let ws = testkit::first_workspace(&k);
        profile(&k, &ws, PROFILE, "named");
        let host = testkit::owner(&k);
        let authorized = invoke(&host, UNLOCK, json!({"profile":PROFILE})).await;
        assert_eq!(authorized, json!({"ok":true}));
        let event_mark = k.db().last_seq().unwrap();
        let input = entry(PROFILE, SITE);
        for unauthorized in [
            testkit::agent(&k, "agt_fixture"),
            k.ctx(
                Actor::Workflow {
                    workflow_id: "wf_fixture".into(),
                    run_id: "run_fixture".into(),
                    step: None,
                    reach: None,
                },
                Some(&ws),
            ),
            k.ctx(Actor::system("fixture"), Some(&ws)),
            k.ctx(Actor::Person { device_id: "fixture_device".into(), role: Role::Member }, Some(&ws)),
            host.clone().with_paired(true),
            host.clone().with_remote_origin(true),
        ] {
            refuted(&unauthorized, CREATE, input.clone(), Code::Denied).await;
            refuted(&unauthorized, LIST, json!({"profile":PROFILE}), Code::Denied).await;
        }
        assert_eq!(host.call(CREATE, input.clone()).await.unwrap_err().code, Code::Denied);
        assert_eq!(
            host.call("tools.call", json!({"name":CREATE,"input":input})).await.unwrap_err().code,
            Code::Denied
        );
        assert!(host.tool(CREATE).await.is_err());
        assert!(host.facts(CREATE, &input).await.is_err());
        assert!(k.ops().get(CREATE).unwrap().try_shown(&host, &input).await.is_err());
        let malformed =
            json!({"profile":PROFILE, "origin":SITE, "username":USERNAME, "password":42, (PASSWORD):true});
        refuted(&host, CREATE, malformed, Code::InvalidInput).await;
        assert_eq!(k.db().last_seq().unwrap(), event_mark);
        k.db()
            .read(|db| {
                for table in ["approvals", "decisions", "receipts"] {
                    let rows =
                        db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0))?;
                    assert_eq!(rows, 0);
                }
                Ok(())
            })
            .unwrap();
    }
}

#[tokio::test]
async fn only_explicit_unlock_exposes_site_metadata_and_it_expires_and_restarts_locked() {
    let f = Fixture::new();
    let k = f.open(Autonomy::Autonomous);
    let ws = testkit::first_workspace(&k);
    let host = testkit::owner(&k);
    profile(&k, &ws, PROFILE, "named");
    profile(&k, &ws, OTHER, "shared");
    profile(&k, &ws, "system_fixture", "system");
    let other_ws =
        host.call("workspaces.create", json!({"name":"Separate fixture", "kind":"business"})).await.unwrap();
    let separate = k.ctx(Actor::Owner, other_ws["id"].as_str());
    let p = json!({"profile":PROFILE});
    let closed = json!({"locked":true,"entries":[]});
    assert_eq!(invoke(&host, LIST, p.clone()).await, closed);
    refuted(&host, CREATE, entry(PROFILE, SITE), Code::NotAllowedNow).await;
    refuted(&separate, UNLOCK, p.clone(), Code::NotFound).await;
    refuted(&host, UNLOCK, json!({"profile":"system_fixture"}), Code::NotFound).await;
    invoke(&host, UNLOCK, p.clone()).await;
    refuted(&host, CREATE, entry(OTHER, SITE), Code::NotAllowedNow).await;
    let seq = k.db().last_seq().unwrap();
    let a = invoke(&host, CREATE, entry(PROFILE, "HTTPS://CATALOG.TEST:443/")).await;
    assert_eq!(a["origin"], SITE);
    let visible = invoke(&host, LIST, p.clone()).await;
    assert_eq!(visible, json!({"locked":false,"entries":[a]}));
    assert!([USERNAME, PASSWORD].iter().all(|value| !visible.to_string().contains(*value)));
    refuted(&host, CREATE, entry(PROFILE, SITE), Code::Conflict).await;
    refuted(&host, LIST, json!({"profile":"missing"}), Code::NotFound).await;
    let b = invoke(&host, CREATE, entry(PROFILE, "https://catalog.test:8443")).await;
    assert_ne!(a["id"], b["id"]);
    k.db()
        .read(|db| {
            let mut q = db.prepare("SELECT name, sealed FROM secrets WHERE name GLOB ?")?;
            let rows = q
                .query_map([format!("{BROWSER_SAVED_SIGNIN_PREFIX}*")], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(rows.len(), 4);
            for (name, blob) in rows {
                assert!(
                    [SITE, USERNAME, PASSWORD]
                        .iter()
                        .all(|value| !name.contains(*value)
                            && !String::from_utf8_lossy(&blob).contains(*value))
                );
            }
            Ok(())
        })
        .unwrap();
    let state = k.ext::<Unlocks>().unwrap();
    let scope = Scope { workspace: ws, profile: PROFILE.into() };
    let expired = Instant::now() - Duration::from_secs(1);
    let deadline = state.0.lock().unwrap()[&(scope.clone(), Section::Signins)].until;
    invoke(&host, LIST, p.clone()).await;
    assert_eq!(
        state.0.lock().unwrap()[&(scope.clone(), Section::Signins)].until,
        deadline,
        "list polling extended the unlock"
    );
    state.0.lock().unwrap().get_mut(&(scope, Section::Signins)).unwrap().until = expired;
    assert_eq!(invoke(&host, LIST, p.clone()).await, closed);
    refuted(&host, DELETE, target(PROFILE, &a), Code::NotAllowedNow).await;
    assert_eq!(k.db().last_seq().unwrap(), seq);
    invoke(&host, UNLOCK, p.clone()).await;
    drop(host);
    drop(separate);
    drop(state);
    k.shutdown().await;
    drop(k);
    let reopened = f.open(Autonomy::Autonomous);
    let host = testkit::owner(&reopened);
    assert_eq!(invoke(&host, LIST, p.clone()).await, closed);
    invoke(&host, UNLOCK, p.clone()).await;
    assert_eq!(invoke(&host, LIST, p.clone()).await["entries"].as_array().unwrap().len(), 2);
    invoke(&host, LOCK, p.clone()).await;
    assert_eq!(invoke(&host, LIST, p).await, closed);
    assert_eq!(f.sealing.credential_opens.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn a_new_desktop_attachment_cannot_reuse_or_lock_another_attachments_unlock() {
    let f = Fixture::new();
    let k = f.open(Autonomy::Autonomous);
    let host = testkit::owner(&k);
    profile(&k, &testkit::first_workspace(&k), PROFILE, "named");
    let p = json!({"profile":PROFILE});
    let closed = json!({"locked":true,"entries":[]});
    let first = k.ext::<Session>().unwrap();
    invoke(&host, UNLOCK, p.clone()).await;
    let added = invoke(&host, CREATE, entry(PROFILE, SITE)).await;

    let next = Session::new(Instant::now());
    assert_eq!(host.call_saved_signins(&next, LIST, p.clone()).await.unwrap(), closed);
    assert_eq!(
        host.call_saved_signins(&next, DELETE, target(PROFILE, &added)).await.unwrap_err().code,
        Code::NotAllowedNow,
    );
    host.call_saved_signins(&next, LOCK, p.clone()).await.unwrap();
    assert_eq!(invoke(&host, LIST, p.clone()).await["entries"], json!([added]));

    first.close();
    refuted(&host, LIST, p.clone(), Code::Denied).await;
    assert_eq!(host.call_saved_signins(&next, LIST, p.clone()).await.unwrap(), closed);
    host.call_saved_signins(&next, UNLOCK, p.clone()).await.unwrap();
    refuted(&host, LOCK, p.clone(), Code::Denied).await;
    assert_eq!(host.call_saved_signins(&next, LIST, p).await.unwrap()["entries"], json!([added]));
}

#[tokio::test]
async fn erasing_the_host_account_revokes_existing_unlocks_even_when_no_rows_remain() {
    let f = Fixture::new();
    let k = f.open(Autonomy::Autonomous);
    let ws = testkit::first_workspace(&k);
    let c = testkit::owner(&k);
    for id in [PROFILE, OTHER] {
        profile(&k, &ws, id, "named");
        invoke(&c, UNLOCK, json!({"profile":id})).await;
    }
    let created = invoke(&c, CREATE, entry(PROFILE, SITE)).await;
    let rejected = c.write::<()>(|tx| {
        chausar_kernel::vault::clear_browser_saved_signins(tx)?;
        tx.invalidate_host_saved_signins();
        Err(Error::internal("synthetic account erasure rollback"))
    });
    assert!(rejected.is_err());
    assert_eq!(invoke(&c, LIST, json!({"profile":PROFILE})).await["entries"], json!([created]));
    invoke(&c, DELETE, target(PROFILE, &created)).await;
    c.write(|tx| {
        assert_eq!(chausar_kernel::vault::clear_browser_saved_signins(tx)?, 0);
        tx.invalidate_host_saved_signins();
        Ok(())
    })
    .unwrap();
    for id in [PROFILE, OTHER] {
        assert_eq!(invoke(&c, LIST, json!({"profile":id})).await, json!({"locked":true,"entries":[]}));
        refuted(&c, CREATE, entry(id, SITE), Code::NotAllowedNow).await;
    }
    invoke(&c, UNLOCK, json!({"profile":PROFILE})).await;
    invoke(&c, CREATE, entry(PROFILE, SITE)).await;
}

#[tokio::test]
async fn replacement_is_atomic_and_deletion_uses_the_current_scope_and_revision() {
    let f = Fixture::new();
    let k = f.open(Autonomy::Prepare);
    let ws = testkit::first_workspace(&k);
    let c = testkit::owner(&k);
    for id in [PROFILE, OTHER] {
        profile(&k, &ws, id, "named");
        invoke(&c, UNLOCK, json!({"profile":id})).await;
    }
    let added = invoke(&c, CREATE, entry(PROFILE, SITE)).await;
    let p = json!({"profile":PROFILE});
    let t = target(PROFILE, &added);
    let mut replacement = entry(PROFILE, "https://member.catalog.test");
    replacement["id"] = t["id"].clone();
    replacement["revision"] = t["revision"].clone();
    f.sealing.refuse_credentials.store(true, Ordering::Relaxed);
    refuted(&c, UPDATE, replacement.clone(), Code::Unavailable).await;
    assert_eq!(invoke(&c, LIST, p.clone()).await["entries"], json!([added]));
    f.sealing.refuse_credentials.store(false, Ordering::Relaxed);
    let next = invoke(&c, UPDATE, replacement.clone()).await;
    assert_eq!(next["id"], added["id"]);
    assert_ne!(next["revision"], added["revision"]);
    refuted(&c, UPDATE, replacement, Code::Conflict).await;
    refuted(&c, DELETE, t, Code::Conflict).await;
    refuted(&c, DELETE, target(OTHER, &next), Code::Conflict).await;
    let current = target(PROFILE, &next);
    invoke(&c, DELETE, current.clone()).await;
    refuted(&c, DELETE, current, Code::Conflict).await;
    assert_eq!(invoke(&c, LIST, p).await, json!({"locked":false,"entries":[]}));
    assert_eq!(f.sealing.credential_opens.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn full_profile_cleanup_erases_only_its_scope_and_revokes_unlock() {
    let f = Fixture::new();
    let k = f.open(Autonomy::Prepare);
    let ws = testkit::first_workspace(&k);
    let c = testkit::owner(&k);
    for id in [PROFILE, OTHER] {
        profile(&k, &ws, id, "named");
        invoke(&c, UNLOCK, json!({"profile":id})).await;
        invoke(&c, CREATE, entry(id, SITE)).await;
    }
    let remote = c.clone().with_paired(true);
    for op in ["browser.profile_empty", "browser.profile_forget"] {
        assert_eq!(remote.call(op, json!({"id": PROFILE})).await.unwrap_err().code, Code::Denied);
    }
    c.call("browser.profile_empty", json!({"id":PROFILE})).await.unwrap();
    assert_eq!(invoke(&c, LIST, json!({"profile":PROFILE})).await, json!({"locked":true,"entries":[]}));
    invoke(&c, UNLOCK, json!({"profile":PROFILE})).await;
    assert_eq!(invoke(&c, LIST, json!({"profile":PROFILE})).await["entries"], json!([]));
    assert_eq!(invoke(&c, LIST, json!({"profile":OTHER})).await["entries"].as_array().unwrap().len(), 1);
    c.call("browser.profile_forget", json!({"id": OTHER})).await.unwrap();
    refuted(&c, LIST, json!({"profile":OTHER}), Code::NotFound).await;
    invoke(&c, CREATE, entry(PROFILE, SITE)).await;
    k.db().write(|tx| remove_workspace(tx, &ws)).unwrap();
    assert_eq!(invoke(&c, LIST, json!({"profile":PROFILE})).await["entries"], json!([]));
}

#[tokio::test]
async fn private_signin_fill_needs_an_unlocked_matching_origin_and_private_tab() {
    let f = Fixture::new();
    let k = f.open(Autonomy::Autonomous);
    let host = testkit::owner(&k);
    let ws = testkit::first_workspace(&k);
    profile(&k, &ws, PROFILE, "named");
    let p = json!({"profile": PROFILE});
    invoke(&host, UNLOCK, p.clone()).await;
    let saved = invoke(&host, CREATE, entry(PROFILE, SITE)).await;
    let mut request = target(PROFILE, &saved);
    request["origin"] = json!(SITE);
    request["field"] = json!("current-password");
    request["document"] = json!("test-document");
    request["tab"] = json!("not-a-private-tab");
    let fill = "browser.saved_signins_fill";
    assert_eq!(host.call(fill, request.clone()).await.unwrap_err().code, Code::Denied);
    refuted(&host.clone().with_paired(true), fill, request.clone(), Code::Denied).await;
    refuted(&testkit::agent(&k, "ag_fixture"), fill, request.clone(), Code::Denied).await;
    refuted(&host, fill, request.clone(), Code::Unavailable).await;
    invoke(&host, LOCK, p).await;
    refuted(&host, fill, request, Code::NotAllowedNow).await;
    k.db()
        .write(|tx| {
            let scope = store::Scope { workspace: ws, profile: PROFILE.into() };
            let selected =
                store::Target::new(saved["id"].as_str().unwrap(), saved["revision"].as_str().unwrap())?;
            let wrong = store::selected(k.vault(), tx, &scope, selected, "https://other.test", true);
            assert_eq!(wrong.unwrap_err().code, Code::Conflict);
            Ok(())
        })
        .unwrap();
    assert_eq!(f.sealing.credential_opens.load(Ordering::Relaxed), 0);
    k.shutdown().await;
}
