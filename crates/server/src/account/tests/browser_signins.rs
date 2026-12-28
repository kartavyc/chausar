use super::*;
use crate::account::{KEY, codes, desktop_scope, install_session};
use chausar_kernel::{Op, Result, saved_signins};
use std::future::Future;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

const UNLOCK: &str = "browser.saved_signins_unlock";
const CREATE: &str = "browser.saved_signins_create";
const REVIEW: &str = "account.review_deletion";
const DELETE: &str = "account.delete";
const OTHER_EMAIL: &str = "replacement@example.test";
const SAVED: [&str; 2] = [
    "browser-saved-signin:776f726b:70726f66696c65:fixture",
    "browser-saved-signin:616e6f74686572:70726f66696c65:fixture",
];
const QUEUED: &str = "browser-saved-signin:776f726b:70726f66696c65:queued";

#[derive(Default)]
struct BrowserAccess {
    captured: Mutex<Option<saved_signins::Access>>,
    admitted: Notify,
    resume: Notify,
}

struct BrowserFixture(Arc<BrowserAccess>);

impl Module for BrowserFixture {
    fn name(&self) -> &'static str {
        "account_browser_access_fixture"
    }

    fn register(&self, setup: &mut Setup) {
        let access = self.0.clone();
        setup.ops.add(Op::write(UNLOCK, "Fixture browser unlock"), move |c: Ctx, _: Value| {
            let access = access.clone();
            async move {
                *access.captured.lock().unwrap() = c.saved_signins_access().cloned();
                Ok(json!(null))
            }
        });
        let access = self.0.clone();
        setup.ops.add(Op::write(CREATE, "Fixture browser save"), move |c: Ctx, _: Value| {
            let access = access.clone();
            async move {
                access.admitted.notify_one();
                access.resume.notified().await;
                c.write_saved_signins(None, |tx| {
                    c.k.vault().put(tx, QUEUED, &Secret::new("synthetic queued sign-in"))
                })?;
                Ok(json!(null))
            }
        });
    }
}

async fn fixture(host_lifetime: i64) -> (Ctx, Arc<BrowserAccess>) {
    let access = Arc::new(BrowserAccess::default());
    let k =
        testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(BrowserFixture(access.clone()))])
            .await;
    let host = testkit::owner(&k);
    host.write(|tx| {
        install_session(tx, "host", EMAIL, host_lifetime, "fixture_login")?;
        k.vault().put(tx, KEY, &Secret::new("synthetic account verifier"))?;
        for name in SAVED {
            k.vault().put(tx, name, &Secret::new("synthetic saved sign-in"))?;
        }
        Ok(())
    })
    .unwrap();
    (host, access)
}

impl BrowserAccess {
    async fn unlock(&self, host: &Ctx, session: &saved_signins::Session) -> saved_signins::Access {
        host.call_saved_signins(session, UNLOCK, json!({"profile":"fixture"})).await.unwrap();
        self.captured.lock().unwrap().take().unwrap()
    }

    async fn save_across(
        &self,
        host: &Ctx,
        session: &saved_signins::Session,
        change: impl Future<Output = ()>,
    ) -> Result<Value> {
        let save = host.call_saved_signins(session, CREATE, json!({"profile":"fixture"}));
        let change = async {
            self.admitted.notified().await;
            change.await;
            self.resume.notify_one();
        };
        let (result, ()) =
            tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(save, change) }).await.unwrap();
        result
    }
}

async fn confirm_deletion(phone: &Ctx) -> Value {
    let review = phone.call(REVIEW, json!({})).await.unwrap();
    let review = review["review"].as_str().unwrap();
    let code = Secret::new("01234567");
    let request_id = codes::open_deletion_fixture(phone, review, &code).unwrap();
    json!({"review":review,"request_id":request_id,"code":code.expose(),"confirm":true})
}

fn assert_saved(host: &Ctx, present: bool) {
    for name in SAVED {
        assert_eq!(host.k.vault().get(name).unwrap().is_some(), present);
    }
}

fn assert_updates(host: &Ctx, after: i64, expected: &[&str]) {
    let events = host.k.db().events_after(after, 100).unwrap();
    let topics: Vec<_> = events
        .iter()
        .filter(|e| matches!(e.topic.as_str(), "account" | "account_sessions"))
        .map(|e| {
            assert!(e.workspace_id.is_none());
            assert_eq!(e.kind, "updated");
            assert_eq!(e.entity_id, "account");
            assert_eq!(e.data, json!({}));
            e.topic.as_str()
        })
        .collect();
    assert_eq!(topics, expected);
}

#[tokio::test]
async fn host_account_switch_and_sign_out_revoke_admitted_saves_without_erasing_records() {
    let (host, browser) = fixture(DAY).await;
    let session = saved_signins::Session::new(Instant::now());
    let unlock = browser.unlock(&host, &session).await;
    let before = host.k.db().last_seq().unwrap();
    let result = browser
        .save_across(&host, &session, async {
            host.write(|tx| install_session(tx, "host", OTHER_EMAIL, DAY, "fixture_login")).unwrap();
        })
        .await;
    assert_eq!(result.unwrap_err().code, Code::NotAllowedNow);
    assert!(!unlock.current());
    assert_eq!(host.call(STATUS, json!({})).await.unwrap()["session"]["email"], OTHER_EMAIL);
    assert_updates(&host, before, &["account"]);
    assert_saved(&host, true);

    let unlock = browser.unlock(&host, &session).await;
    let before = host.k.db().last_seq().unwrap();
    let result = browser
        .save_across(&host, &session, async {
            host.call(OUT, json!({})).await.unwrap();
        })
        .await;
    assert_eq!(result.unwrap_err().code, Code::NotAllowedNow);
    assert!(!unlock.current());
    assert!(session.live());
    assert!(host.call(STATUS, json!({})).await.unwrap()["session"].is_null());
    assert_updates(&host, before, &["account"]);
    assert_saved(&host, true);
    assert!(host.k.vault().get(QUEUED).unwrap().is_none());
    host.k.shutdown().await;
}

#[tokio::test]
async fn paired_account_updates_keep_host_access_and_desktop_scope() {
    let (host, browser) = fixture(DAY).await;
    let phone = phone(&host.k);
    let session = saved_signins::Session::new(Instant::now());
    let unlock = browser.unlock(&host, &session).await;
    let before = host.k.db().last_seq().unwrap();
    let scope = || host.read(|db| desktop_scope(db, host.k.now())).unwrap();
    let original = scope();
    browser
        .save_across(&host, &session, async {
            phone.write(|tx| install_session(tx, "phone", OTHER_EMAIL, DAY, "fixture_login")).unwrap();
            assert!(unlock.current());
            assert_eq!(scope(), original);
            phone.call(OUT, json!({})).await.unwrap();
        })
        .await
        .unwrap();
    assert!(unlock.current());
    assert_eq!(scope(), original);
    assert_updates(&host, before, &["account_sessions", "account_sessions"]);
    assert_saved(&host, true);
    assert!(host.k.vault().get(QUEUED).unwrap().is_some());
    host.k.shutdown().await;
}

#[tokio::test]
async fn deleting_the_hosts_current_email_from_a_paired_device_revokes_browser_access_on_commit() {
    let (host, browser) = fixture(DAY).await;
    let phone = phone(&host.k);
    host.write(|tx| {
        install_session(tx, "phone", EMAIL, DAY, "fixture_login")?;
        tx.execute_batch(
            "CREATE TEMP TRIGGER stop_browser_account_delete BEFORE INSERT ON events
             WHEN NEW.topic='account' BEGIN SELECT RAISE(ABORT, 'synthetic rollback'); END;",
        )?;
        Ok(())
    })
    .unwrap();
    let session = saved_signins::Session::new(Instant::now());
    let unlock = browser.unlock(&host, &session).await;
    let input = confirm_deletion(&phone).await;
    let before = host.k.db().last_seq().unwrap();
    assert!(phone.call(DELETE, input.clone()).await.is_err());
    assert!(unlock.current());
    assert_saved(&host, true);
    assert_updates(&host, before, &[]);
    host.write(|tx| {
        tx.execute_batch("DROP TRIGGER stop_browser_account_delete;")?;
        Ok(())
    })
    .unwrap();
    phone.call(DELETE, input).await.unwrap();
    assert!(!unlock.current());
    assert!(session.live());
    assert_saved(&host, false);
    assert_updates(&host, before, &["account"]);
    host.k.shutdown().await;
}

#[tokio::test]
async fn paired_deletion_with_an_expired_or_future_host_session_preserves_all_saved_signins() {
    for expires_before_confirmation in [true, false] {
        let (host, browser) = fixture(MINUTE).await;
        let phone = phone(&host.k);
        host.write(|tx| {
            install_session(tx, "phone", EMAIL, DAY, "fixture_login")?;
            if !expires_before_confirmation {
                tx.execute(
                    "UPDATE account_sessions SET started_at=? WHERE device='host'",
                    [tx.now + MINUTE / 2],
                )?;
            }
            Ok(())
        })
        .unwrap();
        let host_status = host.call(STATUS, json!({})).await.unwrap();
        assert_eq!(host_status["session"].is_object(), expires_before_confirmation);
        let input = confirm_deletion(&phone).await;
        let session = saved_signins::Session::new(Instant::now());
        let unlock = browser.unlock(&host, &session).await;
        if expires_before_confirmation {
            host.k.clock().advance(MINUTE);
        }
        assert!(host.call(STATUS, json!({})).await.unwrap()["session"].is_null());
        assert!(
            host.read(|db| Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM account_sessions WHERE device='host')",
                [],
                |row| row.get::<_, bool>(0)
            )?))
            .unwrap()
        );
        let before = host.k.db().last_seq().unwrap();
        let scope = || host.read(|db| desktop_scope(db, host.k.now())).unwrap();
        let original = scope();
        phone.call(DELETE, input).await.unwrap();
        assert!(phone.call(STATUS, json!({})).await.unwrap()["session"].is_null());
        assert_eq!(scope(), original);
        assert!(unlock.current());
        assert_saved(&host, true);
        assert_updates(&host, before, &["account_sessions"]);
        host.k.shutdown().await;
    }
}
