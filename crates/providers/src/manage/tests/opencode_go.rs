//! Exercise the owner door and real streaming model adapter. Only this test roster has a loopback URL.
use crate::manage::{
    Providers,
    opencode_go::{ID, OP},
    roster::{self, Make},
    store,
};
use crate::runtime::{Runtime, ToolHost};
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use chausar_kernel::{
    Autonomy, Ctx, Kernel, Module, Result, Setup, ToolSpec,
    testkit::{agent, eventually, kernel, owner},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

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

async fn shown(user: &Ctx) -> Value {
    user.call("providers.list", json!({})).await.unwrap()[0].clone()
}
fn connect(p: &Value, key: &str) -> Value {
    json!({"reviewed":p["work_revision"],"model":"kimi-k3","agreed":true,"key":key,"use_as_default":true})
}

#[tokio::test]
async fn only_the_direct_owner_can_enter_a_credential() {
    use Autonomy::*;
    for level in [Suggest, Prepare, WithinLimits, Autonomous] {
        let mut providers = Providers::known(&[ID]);
        Arc::make_mut(&mut providers.roster)[0].make = Make::Go("http://127.0.0.1:1".into());
        let k = kernel(vec![Box::new(providers), Box::new(Level(level))]).await;
        let user = owner(&k);
        let p = shown(&user).await;
        let request = connect(&p, "fictional-denied");
        for caller in [
            agent(&k, "fiction"),
            user.clone().with_remote_origin(true),
            user.clone().with_paired(true),
            user.clone().with_local_script(),
        ] {
            assert!(caller.call(OP, request.clone()).await.is_err());
        }
        let mut refused = request.clone();
        refused["agreed"] = false.into();
        assert!(user.call(OP, refused).await.is_err());
        let mut wrong = request;
        wrong["base_url"] = "http://127.0.0.1:1".into();
        assert!(user.call(OP, wrong).await.is_err());
        assert!(user.call("providers.connect", json!({"id":ID,"key":"fictional-denied"})).await.is_err());
        assert_eq!(shown(&user).await["connected"], false);
        assert_eq!(
            k.db()
                .read(|db| Ok(db.query_row("SELECT count(*) FROM approvals", [], |r| r.get::<_, i64>(0))?))
                .unwrap(),
            0
        );
        k.shutdown().await;
    }
}

struct Chat(&'static str);
#[async_trait::async_trait]
impl ToolHost for Chat {
    fn conversation_scope(&self) -> Option<(&str, &str)> {
        Some((self.0, "fictional-agent"))
    }
    async fn tools(&self) -> Result<Vec<ToolSpec>> {
        Ok(vec![])
    }
    async fn call(&self, _: &str, _: Value) -> Result<Value> {
        panic!("unexpected tool")
    }
}
async fn ask(k: &Kernel, runtime: &dyn Runtime, chat: &'static str) -> Result<String> {
    let (req, _sender) = crate::testkit::request("fictional message", k.home().root(), Arc::new(Chat(chat)));
    let (events, mut rx) = mpsc::channel(32);
    let result = runtime.turn(req, events).await;
    while let Ok(event) = rx.try_recv() {
        assert!(!format!("{event:?}").contains("fictional-key"));
    }
    result.map(|ended| ended.text)
}

#[tokio::test]
async fn verified_only_rotates_sessions_and_fails_closed_on_replacement_and_disconnect() {
    let sessions = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = sessions.clone();
    let echo = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reflect = echo.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/inference/go/openai/v1", listener.local_addr().unwrap());
    let waiting = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let hold = (waiting.clone(), release.clone());
    let respond = move |headers: HeaderMap, Json(body): Json<Value>| {
        let seen = seen.clone();
        let reflect = reflect.clone();
        let hold = hold.clone();
        async move {
            assert!(headers["user-agent"].to_str().unwrap().starts_with("Chausar/"));
            let key = headers["authorization"].to_str().unwrap().strip_prefix("Bearer ").unwrap();
            assert!(!body.to_string().contains(key));
            let session = headers["x-opencode-session"].to_str().unwrap();
            assert!(!session.contains("fictional"));
            seen.lock().unwrap().push(session.to_owned());
            if key == "fictional-key-declined" {
                return (StatusCode::UNAUTHORIZED, key.to_owned());
            }
            if key == "fictional-key-delayed" {
                hold.0.notify_one();
                hold.1.notified().await;
            }
            assert!(matches!(
                key,
                "fictional-key-first"
                    | "fictional-key-next"
                    | "fictional-key-wrong-model"
                    | "fictional-key-delayed"
            ));
            let model = if key.ends_with("wrong-model") { "other" } else { "kimi-k3" };
            let answer = if reflect.load(std::sync::atomic::Ordering::SeqCst) { key } else { "ready" };
            let (a, b) = answer.split_at(3);
            let token = |text, finish| {
                json!({
                    "model":model,
                    "choices":[{"index":0,"delta":{"content":text},"finish_reason":finish}]
                })
            };
            (
                StatusCode::OK,
                format!(
                    "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
                    token(a, Value::Null),
                    token(b, json!("stop"))
                ),
            )
        }
    };
    let router = Router::new().route("/inference/go/openai/v1/chat/completions", post(respond));
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut providers = Providers::known(&[ID]);
    Arc::make_mut(&mut providers.roster)[0].make = Make::Go(endpoint);
    let hub = providers.hub.clone();
    let k = kernel(vec![Box::new(providers)]).await;
    let user = owner(&k);
    let ws = user.workspace().unwrap();
    let saved = || k.db().read(|db| store::get(db, ID)).unwrap();
    eventually("glance", || saved().glanced_at.is_some()).await;
    let first = shown(&user).await;
    assert!(first["work_revision"].is_string());
    assert!(sessions.lock().unwrap().is_empty());
    for key in ["fictional-key-declined", "fictional-key-wrong-model"] {
        let failure = user.call(OP, connect(&first, key)).await.unwrap_err();
        assert!(!format!("{failure:?}").contains(key));
        assert!(!saved().connected && saved().reach.key_id.is_none());
    }
    let request = connect(&first, "fictional-key-first");
    let now = user.call(OP, request.clone()).await.unwrap();
    assert_eq!(now["state"], "ready");
    assert_eq!(now["works_here"], true);
    assert!(!now.to_string().contains("fictional-key"));
    assert!(user.call(OP, request).await.is_err());
    assert_eq!(sessions.lock().unwrap().len(), 3);
    let old_slot = roster::credential_name(ID, &saved().reach);
    assert!(k.vault().get(&old_slot).unwrap().is_some());
    let resolve = || hub.resolve(&k, ws, &Default::default()).unwrap().runtime;
    assert!(hub.resolve(&k, "wrong-workspace", &Default::default()).is_err());
    let old = resolve();
    for chat in ["one", "one", "two"] {
        assert_eq!(ask(&k, &*old, chat).await.unwrap(), "ready");
    }
    {
        let sessions = sessions.lock().unwrap();
        assert_ne!(sessions[2], sessions[3]);
        assert_eq!(sessions[3], sessions[4]);
        assert_ne!(sessions[3], sessions[5]);
    }
    echo.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(ask(&k, &*old, "one").await.is_err());
    echo.store(false, std::sync::atomic::Ordering::SeqCst);
    let failure = user.call(OP, connect(&now, "fictional-key-declined")).await.unwrap_err();
    assert!(!format!("{failure:?}").contains("fictional-key"));
    assert_eq!(ask(&k, &*old, "one").await.unwrap(), "ready");
    let new = user.call(OP, connect(&now, "fictional-key-next")).await.unwrap();
    assert!(k.vault().get(&old_slot).unwrap().is_none());
    assert!(ask(&k, &*old, "one").await.is_err());
    let runtime = resolve();
    assert_eq!(ask(&k, &*runtime, "one").await.unwrap(), "ready");
    {
        let all = sessions.lock().unwrap();
        assert_ne!(all[3], *all.last().unwrap());
    }
    let stop = |p: &Value| json!({"id":ID,"reviewed_connection":p["continuity"]["revision"]});
    assert!(user.call("providers.disconnect", stop(&now)).await.is_err());
    let slot = roster::credential_name(ID, &saved().reach);
    let grant =
        |account: &Value, allowed| json!({"id":ID,"allowed":allowed,"reviewed":account["work_revision"]});
    let off = user.call("providers.allow_work", grant(&new, false)).await.unwrap();
    assert!(ask(&k, &*runtime, "one").await.is_err());
    assert!(user.call("providers.allow_work", grant(&new, true)).await.is_err());
    let restored = user.call("providers.allow_work", grant(&off, true)).await.unwrap();
    let prior_session = sessions.lock().unwrap().last().unwrap().clone();
    assert_eq!(ask(&k, &*runtime, "one").await.unwrap(), "ready");
    assert_ne!(sessions.lock().unwrap().last().unwrap(), &prior_session);
    let mut retry = connect(&restored, "");
    retry.as_object_mut().unwrap().remove("key");
    let checked = user.call(OP, retry).await.unwrap();
    assert_eq!(slot, roster::credential_name(ID, &saved().reach));
    // Disconnect wins against an in-flight answer, including one that confirms the exact model.
    let still_testing = user.call(OP, connect(&checked, "fictional-key-delayed"));
    let disconnect = async {
        tokio::time::timeout(std::time::Duration::from_secs(5), waiting.notified()).await.unwrap();
        user.call("providers.disconnect", stop(&checked)).await.unwrap();
        release.notify_one();
    };
    let (late, ()) = tokio::join!(still_testing, disconnect);
    assert!(late.is_err());
    assert!(k.vault().get(&slot).unwrap().is_none());
    assert!(ask(&k, &*runtime, "one").await.is_err());
    assert!(!saved().connected);
    let copy = k.home().root().join("snapshot");
    k.db().backup_to(&copy).unwrap();
    let bytes = std::fs::read(copy).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("fictional-key"));
    k.shutdown().await;
    server.abort();
}
