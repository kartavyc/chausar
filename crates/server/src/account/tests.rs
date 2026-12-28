use super::{codes::EmailCode, delivery::Fixture};
use crate::{Gate, ServerModule, devices::DeviceGate};
use axum::{Json, Router, http::HeaderMap, routing::post};
use chausar_kernel::{
    Actor, Autonomy, Clock, Code, Ctx, DAY, HOUR, Kernel, MINUTE, Module, Reach, Role, Secret, Setup,
    machine::describe, testkit,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

mod browser_passkey;
mod browser_signins;
mod deletion;
mod handoff;
mod provisioning;

const EMAIL: &str = "reader+one@example.test";
const REQUEST: &str = "account.request_code";
const VERIFY: &str = "account.verify";
const OUT: &str = "account.sign_out";
const STATUS: &str = "account.status";
const SETUP: &str = "account.configure";

struct Local(String, Autonomy);
impl Module for Local {
    fn name(&self) -> &'static str {
        "local_test"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(Fixture(self.0.clone())));
        let level = self.1;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

fn config() -> Value {
    json!({"disable":false,"service":{
        "sender":"login@example.test", "check_url":"https://check.example.test/human",
        "turnstile_secret":Uuid::new_v4().to_string(), "resend_key":Uuid::new_v4().to_string()
    }})
}

type Inbox = Arc<Mutex<Vec<Secret>>>;

async fn start() -> (Ctx, Inbox) {
    start_at(Autonomy::Suggest, None).await
}

#[derive(Default)]
struct PauseDelivery {
    started: tokio::sync::Notify,
    resume: tokio::sync::Notify,
}

async fn unconfigured() -> (Ctx, Inbox, Value) {
    unconfigured_at(Autonomy::Suggest, None, Arc::new(Mutex::new(EMAIL))).await
}

async fn unconfigured_at(
    level: Autonomy,
    pause: Option<Arc<PauseDelivery>>,
    deletion_to: Arc<Mutex<&'static str>>,
) -> (Ctx, Inbox, Value) {
    let inbox = Inbox::default();
    let received = inbox.clone();
    let config = config();
    let expected = config["service"]["turnstile_secret"].clone();
    let key = format!("Bearer {}", config["service"]["resend_key"].as_str().unwrap());
    let app = Router::new()
        .route(
            "/siteverify",
            post(move |Json(body): Json<Value>| async move {
                let proof = &body["response"];
                Json(json!({
                    "success":body["secret"] == expected && proof != "fail",
                    "hostname": if proof=="site" {"other.example.test"} else {"check.example.test"},
                    "action": if proof=="action" {"another_action"} else {"chausar_sign_in"}
                }))
            }),
        )
        .route(
            "/emails",
            post(move |headers: HeaderMap, Json(body): Json<Value>| async move {
                assert!(headers["authorization"] == key);
                assert!(headers.contains_key("idempotency-key"));
                assert_eq!(body["from"], "login@example.test");
                let text = body["text"].as_str().unwrap();
                let code = text.lines().next().unwrap();
                assert!(code.len() == 8 && code.bytes().all(|b| b.is_ascii_digit()));
                let deletion = body["subject"].as_str().unwrap().contains("deletion");
                if deletion {
                    assert_eq!(body["to"], json!([*deletion_to.lock().unwrap()]));
                    assert!(text.contains("permanently delete") && text.contains("मिटाने"));
                }
                received.lock().unwrap().push(Secret::new(code));
                let later = received.lock().unwrap().len() > 1;
                if let Some(pause) = pause
                    && !deletion
                    && later
                {
                    pause.started.notify_one();
                    pause.resume.notified().await;
                }
                // An upstream error can echo the entire secret message. Never retain it.
                if body["to"][0] == "error@example.test" {
                    return (axum::http::StatusCode::BAD_REQUEST, Json(body));
                }
                (axum::http::StatusCode::OK, Json(json!({"id":"accepted","echo":text})))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let k = testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(Local(url, level))]).await;
    let c = testkit::owner(&k);
    assert!(c.call(STATUS, json!({})).await.unwrap()["check_url"].is_null());
    assert_eq!(c.call(REQUEST, request(EMAIL)).await.unwrap_err().code, Code::Missing);
    (c, inbox, config)
}

async fn revision(c: &Ctx) -> Value {
    let revision = c.call(STATUS, json!({})).await.unwrap()["configuration_revision"].clone();
    assert!(revision.as_str().is_some_and(|s| !s.is_empty()));
    revision
}

async fn start_at(level: Autonomy, pause: Option<Arc<PauseDelivery>>) -> (Ctx, Inbox) {
    start_with_recipient(level, pause, Arc::new(Mutex::new(EMAIL))).await
}

async fn start_with_recipient(
    level: Autonomy,
    pause: Option<Arc<PauseDelivery>>,
    deletion_to: Arc<Mutex<&'static str>>,
) -> (Ctx, Inbox) {
    let (c, inbox, mut config) = unconfigured_at(level, pause, deletion_to).await;
    config["expected_revision"] = revision(&c).await;
    c.call(SETUP, config).await.unwrap();
    (c, inbox)
}

fn request(email: &str) -> Value {
    json!({"email":email,"proof":Uuid::new_v4().to_string()})
}
async fn challenge(c: &Ctx, inbox: &Inbox) -> Value {
    challenge_for(c, inbox, EMAIL).await
}
async fn challenge_for(c: &Ctx, inbox: &Inbox, email: &str) -> Value {
    let out = c.call(REQUEST, request(email)).await.unwrap();
    let input = inbox.lock().unwrap();
    let code = input.last().unwrap().expose();
    assert!(!out.to_string().contains(code));
    json!({"email":email,"request_id":out["request_id"],"code":code})
}
fn phone(k: &Kernel) -> Ctx {
    paired(k, "phone")
}
fn paired(k: &Kernel, id: &str) -> Ctx {
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at) VALUES(?1,?1,'owner',?1,0)",
                [id],
            )?;
            Ok(())
        })
        .unwrap();
    testkit::owner(k).with_device(Some(id), true).with_remote_origin(true)
}

#[tokio::test]
async fn stale_settings_cannot_end_new_sessions_or_cancel_pending_codes() {
    let (first, inbox, mut setup) = unconfigured().await;
    let second = testkit::owner(&first.k);
    let initial = revision(&first).await;
    assert_eq!(second.call(SETUP, setup.clone()).await.unwrap_err().code, Code::InvalidInput);
    setup["expected_revision"] = revision(&second).await;
    second.call(SETUP, setup.clone()).await.unwrap();

    // Replace with identical values in the same clock tick. A dialog in the first window
    // still refers to the previous settings, even though the public URL is unchanged.
    let previous = revision(&first).await;
    assert_ne!(previous, initial);
    setup["expected_revision"] = revision(&second).await;
    second.call(SETUP, setup).await.unwrap();
    let current = revision(&second).await;
    assert_ne!(current, previous);
    let login = challenge(&second, &inbox).await;
    let session = second.call(VERIFY, login).await.unwrap();
    first.k.clock().advance(MINUTE);
    let other = phone(&first.k);
    let pending = challenge(&other, &inbox).await;
    assert!(other.call(STATUS, json!({})).await.unwrap()["configuration_revision"].is_null());

    for stale in [&initial, &previous] {
        let mut replace = config();
        replace["expected_revision"] = stale.clone();
        let disable = json!({"disable":true,"expected_revision":stale});
        for input in [replace, disable] {
            assert_eq!(first.call(SETUP, input).await.unwrap_err().code, Code::Conflict);
        }
    }
    assert_eq!(revision(&second).await, current);
    assert_eq!(second.call(STATUS, json!({})).await.unwrap()["session"], session);
    other.call(VERIFY, pending).await.unwrap();

    second.call(SETUP, json!({"disable":true,"expected_revision":current})).await.unwrap();
    for window in [&first, &other] {
        let status = window.call(STATUS, json!({})).await.unwrap();
        assert!(status["session"].is_null() && status["check_url"].is_null());
    }
    let disabled = revision(&first).await;
    assert_ne!(disabled, initial);
    assert_ne!(disabled, current);
    assert!(first.k.vault().get(super::SERVICE).unwrap().is_none());
    assert!(first.k.vault().get(super::KEY).unwrap().is_none());
    first.k.shutdown().await;
}

#[tokio::test]
async fn an_existing_installation_without_a_revision_is_not_first_time_setup() {
    let (c, _, mut setup) = unconfigured().await;
    setup["expected_revision"] = revision(&c).await;
    // A previous release stored the service but had no revision entry.
    let old = Secret::new(setup["service"].to_string());
    c.write(|tx| c.k.vault().put(tx, super::SERVICE, &old)).unwrap();
    let existing = revision(&c).await;
    assert_eq!(c.call(SETUP, setup.clone()).await.unwrap_err().code, Code::Conflict);
    setup["expected_revision"] = existing.clone();
    c.call(SETUP, setup).await.unwrap();
    assert_ne!(revision(&c).await, existing);
    c.k.shutdown().await;
}

#[tokio::test]
async fn one_redemption_per_code_and_no_new_workspace_authority() {
    assert!(describe::<EmailCode>().audit().is_empty());
    let (c, inbox) = start().await;
    let phone = phone(&c.k);
    let before = c.call("workspaces.list", json!({})).await.unwrap();
    let input = challenge(&c, &inbox).await;
    assert!(phone.call(VERIFY, input.clone()).await.is_err());
    let mut alias = input.clone();
    alias["email"] = json!("reader@example.test");
    assert!(c.call(VERIFY, alias).await.is_err());
    let (a, b) = tokio::join!(c.call(VERIFY, input.clone()), c.call(VERIFY, input.clone()));
    assert_ne!(a.is_ok(), b.is_ok());
    let session = a.or(b).unwrap();
    assert_eq!(session["email"], EMAIL);
    assert_eq!(c.call(STATUS, json!({})).await.unwrap()["session"], session);
    assert!(phone.call(STATUS, json!({})).await.unwrap()["session"].is_null());
    let gate = DeviceGate { owner: Uuid::new_v4().to_string() };
    for value in [&session["account_id"], &input["code"], &input["request_id"]] {
        assert!(gate.admit(&c.k, value.as_str().unwrap()).is_none());
    }
    assert_eq!(c.call("workspaces.list", json!({})).await.unwrap(), before);
    c.k.clock().advance(MINUTE);
    let again = challenge(&phone, &inbox).await;
    let second = phone.call(VERIFY, again).await.unwrap();
    assert_eq!(second["account_id"], session["account_id"]);
    c.call(OUT, json!({})).await.unwrap();
    assert!(c.call(STATUS, json!({})).await.unwrap()["session"].is_null());
    assert!(c.call(VERIFY, input).await.is_err());
    assert_eq!(phone.call(STATUS, json!({})).await.unwrap()["session"], second);
    c.k.clock().advance(30 * DAY);
    assert!(phone.call(STATUS, json!({})).await.unwrap()["session"].is_null());
    c.k.shutdown().await;
}

#[tokio::test]
async fn desktop_scope_tracks_the_host_login_and_ignores_paired_owner_logins() {
    let (host, inbox) = start().await;
    let other = phone(&host.k);
    let scope = || host.read(|db| super::desktop_scope(db, host.k.now())).unwrap();
    let before = scope();
    host.call(VERIFY, challenge(&host, &inbox).await).await.unwrap();
    let original = scope();
    assert_ne!(original.0, before.0);
    assert_ne!(original.1, before.1);
    assert!(host.call("settings.get", json!({"key": super::DESKTOP_REVISION})).await.is_err());
    assert!(
        host.call("settings.set", json!({"key": super::DESKTOP_REVISION, "value": "old"})).await.is_err()
    );

    let other_email = "different@example.test";
    let code = challenge_for(&other, &inbox, other_email).await;
    other.call(VERIFY, code).await.unwrap();
    assert_eq!(scope(), original);
    other.call(OUT, json!({})).await.unwrap();
    assert_eq!(scope(), original);

    host.call(OUT, json!({})).await.unwrap();
    let signed_out = scope();
    assert_ne!(signed_out.1, original.1);
    assert_ne!(signed_out.0, original.0);
    assert_ne!(signed_out.0, before.0);
    host.k.clock().advance(HOUR);
    host.call(VERIFY, challenge(&host, &inbox).await).await.unwrap();
    let again = scope();
    assert_eq!(again.0, original.0);
    assert_ne!(again.1, original.1);

    host.call(OUT, json!({})).await.unwrap();
    host.k.clock().advance(MINUTE);
    let code = challenge_for(&host, &inbox, other_email).await;
    host.call(VERIFY, code).await.unwrap();
    let replacement = scope();
    assert_ne!(replacement.0, original.0);
    assert_ne!(replacement.1, again.1);
    host.k.clock().advance(30 * DAY);
    let expired = scope();
    assert_ne!(expired.0, replacement.0);
    assert_ne!(expired.1, replacement.1);
    host.k.shutdown().await;
}

#[tokio::test]
async fn attempts_expiry_replacement_and_sign_out_close_the_request() {
    let (c, inbox) = start().await;
    let first = challenge(&c, &inbox).await;
    let mut wrong = first.clone();
    let digits = first["code"].as_str().unwrap();
    let different = if digits.starts_with('0') { '1' } else { '0' };
    wrong["code"] = json!(format!("{different}{}", &digits[1..]));
    for _ in 0..5 {
        assert_eq!(c.call(VERIFY, wrong.clone()).await.unwrap_err().code, Code::AuthRequired);
    }
    assert!(c.call(VERIFY, first).await.is_err());
    c.k.clock().advance(MINUTE);
    let second = challenge(&c, &inbox).await;
    c.k.clock().advance(10 * MINUTE);
    assert!(c.call(VERIFY, second).await.is_err());
    let old = challenge(&c, &inbox).await;
    c.k.clock().advance(MINUTE);
    let current = challenge(&c, &inbox).await;
    assert!(c.call(VERIFY, old).await.is_err());
    c.call(OUT, json!({})).await.unwrap();
    assert!(c.call(VERIFY, current).await.is_err());
    c.k.clock().advance(MINUTE);
    let current = challenge(&c, &inbox).await;
    assert_eq!(c.call(SETUP, json!({"disable":true})).await.unwrap_err().code, Code::InvalidInput);
    c.call(SETUP, json!({"disable":true,"expected_revision":revision(&c).await})).await.unwrap();
    assert!(c.call(VERIFY, current).await.is_err());
    assert!(c.call(STATUS, json!({})).await.unwrap()["session"].is_null());
    c.k.shutdown().await;
}

#[tokio::test]
async fn only_a_fresh_check_for_our_site_and_action_can_send() {
    let (c, inbox) = start().await;
    for proof in ["site", "action", "fail"] {
        let input = json!({"email":EMAIL,"proof":proof});
        assert_eq!(c.call(REQUEST, input).await.unwrap_err().code, Code::InvalidInput);
        c.k.clock().advance(MINUTE);
    }
    assert!(inbox.lock().unwrap().is_empty());
    let attempt = request(EMAIL);
    let (a, b) = tokio::join!(c.call(REQUEST, attempt.clone()), c.call(REQUEST, attempt.clone()));
    assert_ne!(a.is_ok(), b.is_ok());
    c.k.clock().advance(MINUTE);
    assert_eq!(c.call(REQUEST, attempt).await.unwrap_err().code, Code::RateLimited);
    c.call(REQUEST, request("next@example.test")).await.unwrap();
    c.k.clock().advance(MINUTE);
    assert_eq!(c.call(REQUEST, request("another@example.test")).await.unwrap_err().code, Code::RateLimited);
    assert_eq!(inbox.lock().unwrap().len(), 2);
    c.k.clock().advance(HOUR);
    c.call(REQUEST, request("another@example.test")).await.unwrap();
    c.k.shutdown().await;
}

#[tokio::test]
async fn no_echo_in_replies_receipts_events_or_database() {
    let (c, inbox) = start().await;
    let attempt = request("error@example.test");
    let err = c.call(REQUEST, attempt.clone()).await.unwrap_err();
    assert_eq!(err.code, Code::Unavailable);
    c.k.clock().advance(MINUTE);
    let good = challenge(&c, &inbox).await;
    c.call(VERIFY, good).await.unwrap();
    let db = c.k.home().root().join("audit.sqlite");
    c.k.db().backup_to(&db).unwrap();
    let bytes = std::fs::read(db).unwrap();
    let data = String::from_utf8_lossy(&bytes);
    for secret in inbox.lock().unwrap().iter() {
        assert!(!format!("{err:?}").contains(secret.expose()));
        assert!(!data.contains(secret.expose()));
    }
    assert!(!data.contains(attempt["proof"].as_str().unwrap()));
    assert!(!data.contains("error@example.test"));
    c.k.shutdown().await;
}

#[tokio::test]
async fn setup_is_host_only_and_automation_and_team_roles_are_always_refused() {
    use Autonomy::*;
    for level in [Suggest, Prepare, WithinLimits, Autonomous] {
        let k = testkit::open(
            testkit::temp_home(),
            Clock::manual(testkit::START),
            vec![Box::new(ServerModule::default()), Box::new(Local(String::new(), level))],
        );
        let ws = testkit::first_workspace(&k);
        let owner = testkit::owner(&k);
        let mut setup = config();
        setup["expected_revision"] = revision(&owner).await;
        assert!(phone(&k).call(SETUP, setup.clone()).await.is_err());
        let mut bad = setup.clone();
        bad["service"]["check_url"] = json!("http://check.example.test");
        assert!(owner.call(SETUP, bad).await.is_err());
        let workflow = Actor::Workflow {
            workflow_id: "w".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec![], tools: None, author: None }),
        };
        for actor in [
            testkit::agent(&k, "fiction"),
            k.ctx(workflow, Some(&ws)),
            k.ctx(Actor::Person { device_id: "m".into(), role: Role::Member }, Some(&ws)),
            k.ctx(Actor::Person { device_id: "v".into(), role: Role::Viewer }, Some(&ws)),
            owner.clone().with_device(Some("phone"), false),
            owner.clone().with_remote_origin(true),
        ] {
            for (op, input) in [
                (SETUP, setup.clone()),
                (STATUS, json!({})),
                (REQUEST, request(EMAIL)),
                (VERIFY, json!({"email":EMAIL,"code":"bad","request_id":"x"})),
                (OUT, json!({})),
            ] {
                assert!(actor.call(op, input).await.is_err(), "{op}");
            }
        }
        assert!(owner.call(STATUS, json!({})).await.unwrap()["check_url"].is_null());
        k.shutdown().await;
    }
}

#[tokio::test]
async fn sessions_survive_an_ordinary_restart_but_not_a_restored_copy() {
    let (c, inbox) = start().await;
    let home = c.k.home().clone();
    let configured = revision(&c).await;
    let login = challenge(&c, &inbox).await;
    let signed_in = c.call(VERIFY, login.clone()).await.unwrap();
    c.k.shutdown().await;
    assert!(c.k.db().close(std::time::Duration::from_secs(5)));
    let open =
        |home| testkit::open(home, Clock::manual(testkit::START), vec![Box::new(ServerModule::default())]);
    let k = open(home);
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    assert_eq!(revision(&owner).await, configured);
    assert_eq!(owner.call(STATUS, json!({})).await.unwrap()["session"], signed_in);
    assert!(owner.call(VERIFY, login).await.is_err());
    let copy = testkit::temp_home();
    std::fs::create_dir_all(copy.root()).unwrap();
    k.db().backup_to(&copy.root().join("chausar.sqlite")).unwrap();
    k.shutdown().await;
    let restored = open(copy);
    restored.start().await.unwrap();
    assert!(restored.ctx(Actor::Owner, None).call(STATUS, json!({})).await.unwrap()["session"].is_null());
    restored.shutdown().await;
}

#[tokio::test]
async fn aliases_share_mailbox_limit_and_revocation_takes_effect_immediately() {
    let (c, inbox) = start().await;
    let other = phone(&c.k);
    let code = challenge(&c, &inbox).await;
    assert_eq!(
        other.call(REQUEST, request("reader+two@example.test")).await.unwrap_err().code,
        Code::RateLimited
    );
    c.call(VERIFY, code).await.unwrap();
    c.k.clock().advance(MINUTE);
    let next = challenge(&other, &inbox).await;
    c.call("devices.revoke", json!({"id":"phone"})).await.unwrap();
    assert_eq!(other.call(VERIFY, next).await.unwrap_err().code, Code::Denied);
    assert_eq!(other.call(STATUS, json!({})).await.unwrap_err().code, Code::Denied);
    assert_eq!(other.call(OUT, json!({})).await.unwrap_err().code, Code::Denied);
    assert_eq!(c.call(STATUS, json!({})).await.unwrap()["session"]["email"], EMAIL);
    c.k.shutdown().await;
}

#[tokio::test]
async fn restoring_a_role_does_not_restore_the_email_login() {
    let (c, inbox) = start().await;
    let other = phone(&c.k);
    let login = challenge(&other, &inbox).await;
    other.call(VERIFY, login).await.unwrap();
    for role in ["member", "owner"] {
        c.call("devices.set_role", json!({"id":"phone","role":role,"every":true})).await.unwrap();
    }
    assert!(other.call(STATUS, json!({})).await.unwrap()["session"].is_null());
    c.k.shutdown().await;
}
