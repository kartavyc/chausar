use super::*;
use chausar_kernel::{Effect, Op, saved_signins};
use std::time::Instant;

const REVIEW: &str = "account.review_deletion";
const SEND: &str = "account.request_deletion_code";
const DELETE: &str = "account.delete";
const ALIAS: &str = "reader+two@example.test";
const BROWSER_SIGNIN: &str = "browser-saved-signin:776f726b:70726f66696c65:fixture";

async fn login(c: &Ctx, inbox: &Inbox) -> Value {
    c.call(VERIFY, challenge(c, inbox).await).await.unwrap()
}

fn ask(review: &Value) -> Value {
    json!({"review":review["review"],"proof":Uuid::new_v4().to_string()})
}

async fn deletion(c: &Ctx, inbox: &Inbox, review: &Value) -> Value {
    c.k.clock().advance(MINUTE);
    let challenge = c.call(SEND, ask(review)).await.unwrap();
    let inbox = inbox.lock().unwrap();
    let code = inbox.last().unwrap().expose();
    assert!(!challenge.to_string().contains(code));
    json!({"review":review["review"],"request_id":challenge["request_id"],"code":code,"confirm":true})
}

fn count(c: &Ctx, sql: &str) -> i64 {
    c.read(|db| Ok(db.query_row(sql, [], |r| r.get(0))?)).unwrap()
}

const LIST: &str = "browser.saved_signins_list";

struct BrowserAccess(Arc<Mutex<Option<saved_signins::Access>>>);

impl Module for BrowserAccess {
    fn name(&self) -> &'static str {
        "account_browser_access_fixture"
    }

    fn register(&self, setup: &mut Setup) {
        let captured = self.0.clone();
        setup.ops.add(Op::read(LIST, "Fixture browser access"), move |c: Ctx, _: Value| {
            let captured = captured.clone();
            async move {
                *captured.lock().unwrap() = c.saved_signins_access().cloned();
                Ok(json!(null))
            }
        });
    }
}

#[tokio::test]
async fn deleting_the_hosts_email_from_a_paired_device_revokes_browser_access_on_commit() {
    let captured = Arc::new(Mutex::new(None));
    let k =
        testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(BrowserAccess(captured.clone()))])
            .await;
    let host = testkit::owner(&k);
    let phone = phone(&k);
    host.write(|tx| {
        super::super::install_session(tx, "host", EMAIL, DAY, "synthetic_host")?;
        super::super::install_session(tx, "phone", EMAIL, DAY, "synthetic_phone")?;
        k.vault().put(tx, super::super::KEY, &Secret::new("synthetic account verifier"))?;
        tx.execute_batch(
            "CREATE TEMP TRIGGER stop_browser_account_delete BEFORE DELETE ON email_accounts
             BEGIN SELECT RAISE(ABORT, 'synthetic rollback'); END;",
        )?;
        Ok(())
    })
    .unwrap();
    let session = saved_signins::Session::new(Instant::now());
    host.call_saved_signins(&session, LIST, json!({"profile":"fixture"})).await.unwrap();
    let access = captured.lock().unwrap().take().unwrap();
    let review = phone.call(REVIEW, json!({})).await.unwrap();
    let code = Secret::new("01234567");
    let request_id =
        super::super::codes::open_deletion_fixture(&phone, review["review"].as_str().unwrap(), &code)
            .unwrap();
    let input =
        json!({"review":review["review"],"request_id":request_id,"code":code.expose(),"confirm":true});
    assert!(phone.call(DELETE, input.clone()).await.is_err());
    assert!(access.current());
    host.write(|tx| {
        tx.execute_batch("DROP TRIGGER stop_browser_account_delete;")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(count(&host, "SELECT count(*) FROM secrets WHERE name GLOB 'browser-saved-signin:*'"), 0);
    phone.call(DELETE, input).await.unwrap();
    assert!(!access.current());
    assert!(session.live());
    k.shutdown().await;
}

#[tokio::test]
async fn deleting_on_a_paired_owner_ends_all_and_only_this_identity_and_its_pending_logins() {
    let (host, inbox) = start().await;
    let phone = phone(&host.k);
    let tablet = paired(&host.k, "tablet");
    let other = paired(&host.k, "other");
    let waiting = paired(&host.k, "waiting");
    let workspaces = host.call("workspaces.list", json!({})).await.unwrap();
    let token = Secret::new(Uuid::new_v4().to_string());
    host.write(|tx| {
        host.k.vault().put(tx, "billing:fictional:token", &token)?;
        host.k.vault().put(tx, BROWSER_SIGNIN, &token)
    })
    .unwrap();
    let original = login(&host, &inbox).await;
    let scope = || host.read(|db| super::super::desktop_scope(db, host.k.now())).unwrap();
    let installed = scope();
    host.k.clock().advance(MINUTE);
    login(&phone, &inbox).await;
    let review = phone.call(REVIEW, json!({})).await.unwrap();
    assert_eq!(review["active_sessions"], 2);
    assert_eq!(review["email"], EMAIL);
    assert_eq!(review["account_id"], original["account_id"]);
    let delete = deletion(&phone, &inbox, &review).await;
    host.k.clock().advance(MINUTE);
    let old_login = challenge(&tablet, &inbox).await;
    host.k.clock().advance(MINUTE);
    let alias = challenge_for(&other, &inbox, ALIAS).await;
    let unrelated = challenge_for(&waiting, &inbox, "visitor@example.test").await;
    let signed_in = waiting.call(VERIFY, unrelated).await.unwrap();
    assert!(host.call(DELETE, delete.clone()).await.is_err());
    assert!(other.call(DELETE, delete.clone()).await.is_err());

    let (a, b) = tokio::join!(phone.call(DELETE, delete.clone()), phone.call(DELETE, delete.clone()));
    assert_ne!(a.is_ok(), b.is_ok());
    assert_ne!(scope(), installed);
    for c in [&host, &phone, &tablet] {
        assert!(c.call(STATUS, json!({})).await.unwrap()["session"].is_null());
        assert!(c.call(REVIEW, json!({})).await.is_err());
    }
    assert!(tablet.call(VERIFY, old_login).await.is_err());
    assert_eq!(count(&host, "SELECT count(*) FROM email_accounts"), 1);
    assert_eq!(waiting.call(STATUS, json!({})).await.unwrap()["session"], signed_in);
    assert_eq!(other.call(VERIFY, alias).await.unwrap()["email"], ALIAS);
    assert_eq!(host.call("workspaces.list", json!({})).await.unwrap(), workspaces);
    assert_eq!(count(&host, "SELECT count(*) FROM devices WHERE revoked_at IS NULL"), 4);
    assert!(host.k.vault().get("billing:fictional:token").unwrap().unwrap().expose() == token.expose());
    assert!(host.k.vault().get(BROWSER_SIGNIN).unwrap().is_none());
    assert!(host.k.vault().get(super::super::SERVICE).unwrap().is_some());
    host.k.clock().advance(MINUTE);
    assert_eq!(host.call(REQUEST, request(EMAIL)).await.unwrap_err().code, Code::RateLimited);
    host.k.clock().advance(HOUR);
    let fresh = login(&phone, &inbox).await;
    assert_ne!(original["account_id"], fresh["account_id"]);
    assert!(phone.call(DELETE, delete).await.is_err());
    assert_eq!(phone.call(STATUS, json!({})).await.unwrap()["session"], fresh);
    host.k.shutdown().await;
}

#[tokio::test]
async fn deleting_a_paired_only_email_account_preserves_host_browser_signins() {
    let recipient = Arc::new(Mutex::new(ALIAS));
    let (host, inbox) = start_with_recipient(Autonomy::Suggest, None, recipient.clone()).await;
    let phone = phone(&host.k);
    let saved = Secret::new(Uuid::new_v4().to_string());
    host.write(|tx| host.k.vault().put(tx, BROWSER_SIGNIN, &saved)).unwrap();
    login(&host, &inbox).await;
    host.k.clock().advance(MINUTE);
    phone.call(VERIFY, challenge_for(&phone, &inbox, ALIAS).await).await.unwrap();
    let review = phone.call(REVIEW, json!({})).await.unwrap();
    phone.call(DELETE, deletion(&phone, &inbox, &review).await).await.unwrap();
    assert!(host.k.vault().get(BROWSER_SIGNIN).unwrap().is_some());
    *recipient.lock().unwrap() = EMAIL;
    let review = host.call(REVIEW, json!({})).await.unwrap();
    host.call(DELETE, deletion(&host, &inbox, &review).await).await.unwrap();
    assert!(host.k.vault().get(BROWSER_SIGNIN).unwrap().is_none());
    host.k.shutdown().await;
}

#[tokio::test]
async fn review_is_read_only_and_confirmation_needs_fresh_purpose_bound_proof() {
    let (c, inbox) = start().await;
    assert!(c.call(REVIEW, json!({})).await.is_err());
    let login_input = challenge(&c, &inbox).await;
    let session = c.call(VERIFY, login_input.clone()).await.unwrap();
    let seq = c.k.db().last_seq().unwrap();
    let review = c.call(REVIEW, json!({})).await.unwrap();
    assert_eq!(c.k.db().last_seq().unwrap(), seq);
    assert_eq!(inbox.lock().unwrap().len(), 1);
    assert!(c.call(REVIEW, json!({"email":ALIAS})).await.is_err());
    let mut wrong = ask(&review);
    wrong["email"] = json!(ALIAS);
    assert!(c.call(SEND, wrong).await.is_err());
    let mut check = ask(&review);
    check["proof"] = json!("action");
    c.k.clock().advance(MINUTE);
    assert_eq!(c.call(SEND, check).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(inbox.lock().unwrap().len(), 1);
    let delete = deletion(&c, &inbox, &review).await;
    let as_login = json!({"email":EMAIL,"request_id":delete["request_id"],"code":delete["code"]});
    assert!(c.call(VERIFY, as_login).await.is_err());
    let mut unsigned = delete.clone();
    unsigned["confirm"] = json!(false);
    assert_eq!(c.call(DELETE, unsigned.clone()).await.unwrap_err().code, Code::InvalidInput);
    unsigned.as_object_mut().unwrap().remove("confirm");
    assert!(c.call(DELETE, unsigned).await.is_err());
    let mut tampered = delete.clone();
    tampered["account_id"] = session["account_id"].clone();
    assert!(c.call(DELETE, tampered).await.is_err());
    let mut sign_in = delete.clone();
    sign_in["request_id"] = login_input["request_id"].clone();
    sign_in["code"] = login_input["code"].clone();
    assert!(c.call(DELETE, sign_in).await.is_err());
    let mut guessed = delete.clone();
    guessed["code"] = json!("xxxxxxxx");
    for _ in 0..5 {
        assert_eq!(c.call(DELETE, guessed.clone()).await.unwrap_err().code, Code::AuthRequired);
    }
    assert!(c.call(DELETE, delete).await.is_err());
    let expired = deletion(&c, &inbox, &review).await;
    c.k.clock().advance(10 * MINUTE);
    assert!(c.call(DELETE, expired).await.is_err());
    assert_eq!(c.call(STATUS, json!({})).await.unwrap()["session"], session);
    c.k.shutdown().await;
}

#[tokio::test]
async fn sign_out_relogin_and_revocation_invalidate_the_review_and_code() {
    let (c, inbox) = start().await;
    let phone = phone(&c.k);
    login(&phone, &inbox).await;
    let first = phone.call(REVIEW, json!({})).await.unwrap();
    let delete = deletion(&phone, &inbox, &first).await;
    phone.call(OUT, json!({})).await.unwrap();
    c.k.clock().advance(MINUTE);
    login(&phone, &inbox).await;
    let next = phone.call(REVIEW, json!({})).await.unwrap();
    assert_ne!(first["review"], next["review"]);
    assert!(phone.call(SEND, ask(&first)).await.is_err());
    assert!(phone.call(DELETE, delete.clone()).await.is_err());
    let mut rebound = delete;
    rebound["review"] = next["review"].clone();
    assert!(phone.call(DELETE, rebound).await.is_err());
    let delete = deletion(&phone, &inbox, &next).await;
    c.call("devices.revoke", json!({"id":"phone"})).await.unwrap();
    assert_eq!(phone.call(DELETE, delete).await.unwrap_err().code, Code::Denied);
    assert_eq!(count(&c, "SELECT count(*) FROM email_accounts"), 1);
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_login_between_review_and_commit_is_signed_out_and_old_requests_cannot_reopen_it() {
    let (host, inbox) = start().await;
    let phone = phone(&host.k);
    login(&host, &inbox).await;
    let review = host.call(REVIEW, json!({})).await.unwrap();
    let delete = deletion(&host, &inbox, &review).await;
    host.k.clock().advance(MINUTE);
    login(&phone, &inbox).await;
    let other_review = phone.call(REVIEW, json!({})).await.unwrap();
    let second = deletion(&phone, &inbox, &other_review).await;
    host.call(DELETE, delete).await.unwrap();
    assert!(phone.call(DELETE, second).await.is_err());
    assert_eq!(count(&host, "SELECT count(*) FROM email_accounts"), 0);
    assert_eq!(count(&host, "SELECT count(*) FROM account_sessions"), 0);
    assert_eq!(count(&host, "SELECT count(*) FROM account_requests"), 0);
    host.k.shutdown().await;
}

#[tokio::test]
async fn delivery_finishing_after_erasure_cannot_open_a_code() {
    let pause = Arc::new(PauseDelivery::default());
    let (c, inbox) = start_at(Autonomy::Suggest, Some(pause.clone())).await;
    let phone = phone(&c.k);
    login(&c, &inbox).await;
    let review = c.call(REVIEW, json!({})).await.unwrap();
    let delete = deletion(&c, &inbox, &review).await;
    c.k.clock().advance(MINUTE);
    let erase_during_send = async {
        tokio::time::timeout(std::time::Duration::from_secs(5), pause.started.notified()).await.unwrap();
        c.call(DELETE, delete).await.unwrap();
        pause.resume.notify_one();
    };
    let (sent, ()) = tokio::join!(phone.call(REQUEST, request(EMAIL)), erase_during_send);
    assert_eq!(sent.unwrap_err().code, Code::AuthRequired);
    assert_eq!(count(&c, "SELECT count(*) FROM account_requests"), 0);
    assert_eq!(count(&c, "SELECT count(*) FROM email_accounts"), 0);
    c.k.shutdown().await;
}

#[tokio::test]
async fn only_the_reviewing_owner_can_delete_even_with_all_the_right_inputs_at_every_level() {
    use Autonomy::*;
    for level in [Suggest, Prepare, WithinLimits, Autonomous] {
        let (c, inbox) = start_at(level, None).await;
        let k = &c.k;
        let ws = testkit::first_workspace(k);
        login(&c, &inbox).await;
        let review = c.call(REVIEW, json!({})).await.unwrap();
        let delete = deletion(&c, &inbox, &review).await;
        let send = ask(&review);
        let (_, facts) = c.facts(SEND, &send).await.unwrap();
        assert_eq!(facts.effect, Some(Effect::Send));
        assert_eq!(facts.recipient.as_deref(), Some(EMAIL));
        assert!(facts.shown.is_empty());
        let (_, facts) = c.facts(DELETE, &delete).await.unwrap();
        assert_eq!(facts.effect, Some(Effect::Delete));
        assert_eq!(facts.account.as_deref(), review["account_id"].as_str());
        assert_eq!(facts.content.as_deref(), review["review"].as_str());
        assert!(facts.shown.is_empty());
        let workflow = Actor::Workflow {
            workflow_id: "w".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec![], tools: None, author: None }),
        };
        k.clock().advance(MINUTE);
        for actor in [
            testkit::agent(k, "fiction"),
            k.ctx(workflow, Some(&ws)),
            k.ctx(Actor::Person { device_id: "m".into(), role: Role::Member }, Some(&ws)),
            k.ctx(Actor::Person { device_id: "v".into(), role: Role::Viewer }, Some(&ws)),
            k.ctx(Actor::System { name: "housekeeping".into() }, Some(&ws)),
            phone(k),
            c.clone().with_device(Some("phone"), false),
            c.clone().with_remote_origin(true),
        ] {
            for (op, input) in [(REVIEW, json!({})), (SEND, send.clone()), (DELETE, delete.clone())] {
                assert!(actor.call(op, input.clone()).await.is_err());
                assert!(actor.call("tools.call", json!({"name":op, "input":input})).await.is_err());
            }
            assert!(actor.facts(SEND, &send).await.unwrap().1.recipient.is_none());
        }
        assert_eq!(inbox.lock().unwrap().len(), 2);
        assert_eq!(count(&c, "SELECT count(*) FROM approvals"), 0);
        c.call(DELETE, delete).await.unwrap();
        k.shutdown().await;
    }
}

#[tokio::test]
async fn failure_rolls_everything_back_and_success_leaves_no_identity_or_reusable_proof() {
    let (c, inbox) = start().await;
    login(&c, &inbox).await;
    let review = c.call(REVIEW, json!({})).await.unwrap();
    let send = ask(&review);
    c.k.clock().advance(MINUTE);
    let sent = c.call(SEND, send.clone()).await.unwrap();
    let code = inbox.lock().unwrap().last().unwrap().clone();
    let delete = json!({"request_id":sent["request_id"],"review":review["review"],"code":code.expose(),"confirm":true});
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TEMP TRIGGER stop_delete BEFORE DELETE ON email_accounts
            BEGIN SELECT RAISE(ABORT, 'test rollback'); END;",
        )?;
        Ok(())
    })
    .unwrap();
    assert!(c.call(DELETE, delete.clone()).await.is_err());
    assert_eq!(c.call(REVIEW, json!({})).await.unwrap(), review);
    assert_eq!(count(&c, "SELECT count(*) FROM account_requests WHERE state='open'"), 1);
    c.write(|tx| {
        tx.execute_batch("DROP TRIGGER stop_delete;")?;
        Ok(())
    })
    .unwrap();
    let response = c.call(DELETE, delete).await.unwrap();
    assert!(!response.to_string().contains(EMAIL));
    assert_eq!(count(&c, "SELECT count(*) FROM account_requests"), 0);
    assert_eq!(count(&c, "SELECT count(*) FROM account_rate_limits"), 2);
    assert_eq!(count(&c, "SELECT count(*) FROM receipts WHERE tool='account.request_deletion_code'"), 2);
    c.k.clock().advance(MINUTE);
    let replay = json!({"email":EMAIL,"proof":send["proof"]});
    assert_eq!(c.call(REQUEST, replay).await.unwrap_err().code, Code::RateLimited);
    let db = c.k.home().root().join("after-deletion.sqlite");
    c.k.db().backup_to(&db).unwrap();
    let bytes = std::fs::read(db).unwrap();
    let data = String::from_utf8_lossy(&bytes);
    for value in [
        EMAIL,
        code.expose(),
        send["proof"].as_str().unwrap(),
        review["account_id"].as_str().unwrap(),
        review["review"].as_str().unwrap(),
    ] {
        assert!(!data.contains(value));
    }
    c.k.clock().advance(HOUR);
    c.write(super::super::codes::prune).unwrap();
    assert_eq!(count(&c, "SELECT count(*) FROM account_rate_limits"), 0);
    c.k.shutdown().await;
}

#[test]
fn upgrade_preserves_existing_sessions_rate_limits_and_pending_codes_without_guessing_aliases() {
    let db = chausar_kernel::rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../account.sql")).unwrap();
    db.execute_batch(
        "INSERT INTO email_accounts VALUES('one','reader@example.test',1);
        INSERT INTO account_sessions VALUES('host','one',1,100);
        INSERT INTO account_requests VALUES
            ('a',NULL,'host',x'01',x'02',x'03',1,0,'used',1,1),
            ('b',NULL,'phone',x'01',x'04',x'05',0,2,'open',2,2);",
    )
    .unwrap();
    db.execute_batch(include_str!("../deletion.sql")).unwrap();
    let truth = |sql| db.query_row(sql, [], |r| r.get::<_, bool>(0)).unwrap();
    assert!(truth("SELECT generation<>'' AND account_id='one' FROM account_sessions"));
    assert!(truth("SELECT count(*)=2 FROM account_rate_limits"));
    assert!(truth("SELECT count(*)=1 FROM account_requests"));
    assert!(truth(
        "SELECT id='b' AND legacy_mailbox=x'01' AND destination IS NULL
        AND purpose='login' AND attempts=2 AND verifier=x'05' FROM account_requests"
    ));
}

#[tokio::test]
async fn legacy_alias_challenge_must_finish_before_deletion_without_invalidating_the_alias() {
    let (c, inbox) = start().await;
    let phone = phone(&c.k);
    login(&c, &inbox).await;
    c.k.clock().advance(MINUTE);
    let alias = challenge_for(&phone, &inbox, ALIAS).await;
    // Model the shared mailbox tag left on an open challenge by the v1 upgrade.
    c.write(|tx| {
        tx.execute(
            "UPDATE account_requests SET destination=NULL,
            legacy_mailbox=(SELECT mailbox FROM account_rate_limits ORDER BY created_at DESC LIMIT 1)
            WHERE device='phone'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    c.k.clock().advance(MINUTE);
    let review = c.call(REVIEW, json!({})).await.unwrap();
    assert_eq!(c.call(SEND, ask(&review)).await.unwrap_err().code, Code::Conflict);
    let session = phone.call(VERIFY, alias).await.unwrap();
    let delete = deletion(&c, &inbox, &review).await;
    c.call(DELETE, delete).await.unwrap();
    assert_eq!(phone.call(STATUS, json!({})).await.unwrap()["session"], session);
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_fresh_code_cannot_extend_an_expired_session() {
    let (c, inbox) = start().await;
    login(&c, &inbox).await;
    c.k.clock().advance(30 * DAY - 2 * MINUTE);
    let review = c.call(REVIEW, json!({})).await.unwrap();
    let delete = deletion(&c, &inbox, &review).await;
    c.k.clock().advance(MINUTE);
    assert_eq!(c.call(DELETE, delete).await.unwrap_err().code, Code::AuthRequired);
    assert_eq!(count(&c, "SELECT count(*) FROM email_accounts"), 1);
    c.k.shutdown().await;
}
