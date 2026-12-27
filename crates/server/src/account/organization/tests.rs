use super::*;
use crate::ServerModule;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::{
    Form, Json, Router,
    routing::{get, post},
};
use chausar_kernel::{Actor, Autonomy, Clock, Module, Reach, Role, testkit};
use chausar_net::Url;
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::sync::Notify;

const CONFIGURE: &str = "account.configure_organization";
const SETUP: &str = "account.organization_status";
const BEGIN: &str = "account.organization_begin";
const FINISH: &str = "account.organization_finish";
const CANCEL: &str = "account.organization_cancel";
const EMAIL_STATUS: &str = "account.status";
const DOMAIN: &str = "office.example.test";
const EMAIL: &str = "team@office.example.test";
const FAKE_CODE: &str = "synthetic-result";

struct Fixture {
    provider: provider::Provider,
    autonomy: Autonomy,
}

impl Module for Fixture {
    fn name(&self) -> &'static str {
        "organization_fixture"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(self.provider.clone()));
        let autonomy = self.autonomy;
        s.autonomy(move |_, _, _| Ok(autonomy));
    }
}

#[derive(Default)]
struct Google {
    expected: Mutex<(String, String, String)>,
    exchanges: AtomicUsize,
    identities: AtomicUsize,
    verified: AtomicBool,
    wrong_domain: AtomicBool,
    blocked: AtomicBool,
    entered: Notify,
    release: Notify,
}

async fn token(
    State(google): State<Arc<Google>>,
    Form(fields): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    google.exchanges.fetch_add(1, Ordering::Relaxed);
    let accepted = {
        let expected = google.expected.lock().unwrap();
        fields.get("code").is_some_and(|code| code == FAKE_CODE)
            && fields.get("grant_type").is_some_and(|grant| grant == "authorization_code")
            && fields.get("redirect_uri") == Some(&expected.0)
            && fields
                .get("code_verifier")
                .is_some_and(|v| provider::challenge(&Secret::new(v.as_str())) == expected.1)
            && fields.get("client_secret") == Some(&expected.2)
            && fields.get("client_id").is_some_and(|id| id == "fictional.apps.googleusercontent.com")
    };
    if !accepted {
        return (StatusCode::BAD_REQUEST, Json(json!({"error":"invalid_grant"})));
    }
    if google.blocked.load(Ordering::Relaxed) {
        google.entered.notify_one();
        google.release.notified().await;
    }
    (StatusCode::OK, Json(json!({"token_type":"Bearer","access_token":"synthetic-token"})))
}

async fn userinfo(State(google): State<Arc<Google>>, headers: HeaderMap) -> (StatusCode, Json<Value>) {
    google.identities.fetch_add(1, Ordering::Relaxed);
    assert_eq!(headers["authorization"], "Bearer synthetic-token");
    let domain = if google.wrong_domain.load(Ordering::Relaxed) { "another.example.test" } else { DOMAIN };
    (
        StatusCode::OK,
        Json(json!({
            "sub":"synthetic-subject", "email":EMAIL, "hd":domain,
            "email_verified":google.verified.load(Ordering::Relaxed)
        })),
    )
}

async fn fixture() -> (Ctx, Arc<Google>) {
    let google = Arc::new(Google::default());
    google.verified.store(true, Ordering::Relaxed);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new()
        .route("/token", post(token))
        .route("/userinfo", get(userinfo))
        .with_state(google.clone());
    let test = Fixture { provider: provider::Provider::local(&url), autonomy: Autonomy::Suggest };
    let k = testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(test)]).await;
    let stop = k.stopping();
    tokio::spawn(async move {
        axum::serve(listener, router).with_graceful_shutdown(stop.cancelled_owned()).await.unwrap();
    });
    let c = testkit::owner(&k);
    let registration = registration();
    google.expected.lock().unwrap().2 =
        registration["google_workspace"]["client_secret"].as_str().unwrap().to_owned();
    c.call(CONFIGURE, registration).await.unwrap();
    (c, google)
}

fn registration() -> Value {
    json!({"google_workspace":{
        "domain":DOMAIN, "client_id":"fictional.apps.googleusercontent.com", "client_secret":provider::random().unwrap()
    },"disable":false})
}

struct BrowserAttempt {
    selection: Value,
    redirect: Url,
    state: String,
}

impl BrowserAttempt {
    async fn new(c: &Ctx, google: &Google) -> Self {
        let start = c.call(BEGIN, json!({"domain":DOMAIN})).await.unwrap();
        let authorization = Url::parse(start["authorization"].as_str().unwrap()).unwrap();
        let query: HashMap<_, _> = authorization.query_pairs().into_owned().collect();
        assert_eq!(authorization.host_str(), Some("accounts.google.com"));
        assert_eq!(query["hd"], DOMAIN);
        assert_eq!(query["code_challenge_method"], "S256");
        assert_eq!(query["code_challenge"].len(), 43);
        assert!(!query.contains_key("client_secret"));
        assert!(!query.contains_key("code_verifier"));
        let redirect = Url::parse(&query["redirect_uri"]).unwrap();
        assert_eq!(redirect.host_str(), Some("127.0.0.1"));
        assert_eq!(redirect.path(), callback::PATH);
        let mut expected = google.expected.lock().unwrap();
        expected.0 = query["redirect_uri"].clone();
        expected.1 = query["code_challenge"].clone();
        Self { selection: json!({"attempt":start["attempt"]}), redirect, state: query["state"].clone() }
    }

    fn callback(&self, state: &str, parameter: (&str, &str)) -> Url {
        let mut url = self.redirect.clone();
        url.query_pairs_mut().append_pair("state", state).append_pair(parameter.0, parameter.1);
        url
    }

    fn code(&self) -> Url {
        self.callback(&self.state, ("code", FAKE_CODE))
    }

    async fn finish(&self, c: &Ctx) -> Value {
        c.call(FINISH, self.selection.clone()).await.unwrap()["state"].clone()
    }

    async fn cancel(&self, c: &Ctx) -> Value {
        c.call(CANCEL, self.selection.clone()).await.unwrap()["state"].clone()
    }
}

fn local_browser() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build().unwrap()
}

async fn ready(c: &Ctx) {
    let attempts = attempts(c).unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let pending = {
                let current = attempts.0.lock().unwrap();
                let phase = current.as_ref().unwrap().phase.lock().unwrap();
                matches!(*phase, Phase::Waiting | Phase::Checking)
            };
            if !pending {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

async fn email(c: &Ctx) -> Value {
    c.call(EMAIL_STATUS, json!({})).await.unwrap()["session"]["email"].clone()
}

#[tokio::test]
async fn only_a_verified_return_once_installs_the_host_session() {
    let (c, google) = fixture().await;
    let login = BrowserAttempt::new(&c, &google).await;
    let browser = local_browser();
    assert_eq!(login.finish(&c).await, "waiting");
    assert_eq!(c.call(BEGIN, json!({"domain":DOMAIN})).await.unwrap_err().code, Code::Conflict);
    assert_eq!(c.call(FINISH, json!({"attempt":"unrelated"})).await.unwrap()["state"], "expired");
    let wrong = browser.get(login.callback("wrong", ("code", FAKE_CODE))).send().await.unwrap();
    assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
    let wrong_host =
        browser.get(login.code()).header("Host", "not-this-host.example.test").send().await.unwrap();
    assert_eq!(wrong_host.status(), StatusCode::BAD_REQUEST);
    let wrong_method = browser.head(login.code()).send().await.unwrap();
    assert_eq!(wrong_method.status(), StatusCode::BAD_REQUEST);
    assert_eq!(google.exchanges.load(Ordering::Relaxed), 0);
    let reply = browser.get(login.code()).send().await.unwrap();
    assert_eq!(reply.status(), StatusCode::OK);
    assert_eq!(reply.headers()["cache-control"], "no-store");
    assert_eq!(reply.headers()["referrer-policy"], "no-referrer");
    assert!(!reply.text().await.unwrap().contains(FAKE_CODE));
    ready(&c).await;
    assert!(email(&c).await.is_null());
    let replay = browser.get(login.code()).send().await;
    assert!(!replay.is_ok_and(|r| r.status().is_success()));
    assert_eq!(google.exchanges.load(Ordering::Relaxed), 1);
    assert_eq!(google.identities.load(Ordering::Relaxed), 1);
    assert_eq!(login.finish(&c).await, "signed_in");
    assert_eq!(login.cancel(&c).await, "signed_in");
    assert_eq!(email(&c).await, EMAIL);
    c.call(CONFIGURE, json!({"disable":true})).await.unwrap();
    assert!(email(&c).await.is_null());
    assert!(c.call(SETUP, json!({})).await.unwrap()["domain"].is_null());
    c.k.shutdown().await;
}

#[tokio::test]
async fn cancellation_and_verification_failures_never_create_a_session() {
    let (c, google) = fixture().await;
    let browser = local_browser();
    let login = BrowserAttempt::new(&c, &google).await;
    let denied = login.callback(&login.state, ("error", "access_denied"));
    assert!(browser.get(denied).send().await.unwrap().status().is_success());
    ready(&c).await;
    assert_eq!(login.finish(&c).await, "cancelled");
    assert_eq!(google.exchanges.load(Ordering::Relaxed), 0);

    for (verified, wrong_domain) in [(false, false), (true, true)] {
        google.verified.store(verified, Ordering::Relaxed);
        google.wrong_domain.store(wrong_domain, Ordering::Relaxed);
        let login = BrowserAttempt::new(&c, &google).await;
        assert!(browser.get(login.code()).send().await.unwrap().status().is_success());
        ready(&c).await;
        assert_eq!(login.finish(&c).await, "rejected");
        assert!(email(&c).await.is_null());
    }

    let login = BrowserAttempt::new(&c, &google).await;
    let bad_code = login.callback(&login.state, ("code", "invalid"));
    assert!(browser.get(bad_code).send().await.unwrap().status().is_success());
    ready(&c).await;
    assert_eq!(login.finish(&c).await, "failed");

    google.wrong_domain.store(false, Ordering::Relaxed);
    google.blocked.store(true, Ordering::Relaxed);
    let login = BrowserAttempt::new(&c, &google).await;
    assert!(browser.get(login.code()).send().await.unwrap().status().is_success());
    tokio::time::timeout(Duration::from_secs(3), google.entered.notified()).await.unwrap();
    assert_eq!(login.finish(&c).await, "checking");
    assert_eq!(login.cancel(&c).await, "cancelled");
    google.release.notify_one();
    assert_eq!(login.finish(&c).await, "cancelled");
    assert!(email(&c).await.is_null());
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_new_configuration_and_an_expired_attempt_cannot_install() {
    let (c, google) = fixture().await;
    let browser = local_browser();
    assert_eq!(
        c.call(BEGIN, json!({"domain":"old.example.test"})).await.unwrap_err().code,
        Code::NotAllowedNow
    );
    for changed in ["expired", "sign_out", "configured"] {
        let login = BrowserAttempt::new(&c, &google).await;
        assert!(browser.get(login.code()).send().await.unwrap().status().is_success());
        ready(&c).await;
        match changed {
            "configured" => {
                c.call(CONFIGURE, registration()).await.unwrap();
            }
            "sign_out" => {
                c.call("account.sign_out", json!({})).await.unwrap();
            }
            _ => {
                attempts(&c).unwrap().0.lock().unwrap().as_mut().unwrap().expires = Instant::now();
            }
        }
        assert_eq!(login.finish(&c).await, "expired");
        assert!(email(&c).await.is_null());
    }
    c.k.shutdown().await;
}

#[tokio::test]
async fn remote_owners_and_automation_cannot_configure_or_use_the_host_login() {
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let fixture = Fixture { provider: provider::Provider::local("http://127.0.0.1:1"), autonomy };
        let k = testkit::open(
            testkit::temp_home(),
            Clock::manual(testkit::START),
            vec![Box::new(ServerModule::default()), Box::new(fixture)],
        );
        let ws = testkit::first_workspace(&k);
        let owner = testkit::owner(&k);
        for actor in [
            owner.clone().with_remote_origin(true),
            owner.clone().with_device(Some("paired"), true),
            k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, Some(&ws)),
            k.ctx(Actor::Person { device_id: "viewer".into(), role: Role::Viewer }, Some(&ws)),
            testkit::agent(&k, "fiction"),
            k.ctx(
                Actor::Workflow {
                    workflow_id: "fiction".into(),
                    run_id: "run".into(),
                    step: None,
                    reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
                },
                Some(&ws),
            ),
        ] {
            for (op, input) in [
                (CONFIGURE, registration()),
                (SETUP, json!({})),
                (BEGIN, json!({"domain":DOMAIN})),
                (FINISH, json!({"attempt":"fake"})),
                (CANCEL, json!({"attempt":"fake"})),
            ] {
                assert!(actor.call(op, input).await.is_err(), "{op}");
            }
        }
        let mut bad = registration();
        bad["google_workspace"]["authorization_url"] = json!("https://example.test/anything");
        assert!(owner.call(CONFIGURE, bad).await.is_err());
        assert!(owner.call(SETUP, json!({})).await.unwrap()["domain"].is_null());
        k.shutdown().await;
    }
}
