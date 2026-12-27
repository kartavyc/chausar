use super::*;
use chausar_kernel::{Ctx, testkit};
use tokio::sync::broadcast;

const STATUS: &str = "browser.location";
const ANSWER: &str = "browser.location_answer";
const ORIGIN: &str = "https://location.example.invalid:8443";

struct Page {
    target: String,
    origin: String,
    deliveries: Mutex<Vec<Value>>,
}

#[async_trait::async_trait]
impl Cdp for Page {
    async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        match method {
            "Target.attachToTarget" => Ok(json!({"sessionId": self.target})),
            "Page.getFrameTree" => Ok(json!({
                "frameTree": {"frame": {"id": self.target, "loaderId": "document", "url": self.origin}}
            })),
            "Runtime.callFunctionOn" => {
                assert_eq!(session, Some(self.target.as_str()));
                assert_eq!(params["uniqueContextId"], format!("document-{}", self.target));
                assert_eq!(params["arguments"][2]["value"], self.origin);
                lock(&self.deliveries).push(params["arguments"][3]["value"].clone());
                Ok(json!({"result": {"value": true}}))
            }
            _ => Ok(json!({})),
        }
    }

    fn events(&self) -> broadcast::Receiver<CdpEvent> {
        broadcast::channel(1).1
    }

    fn closed(&self) -> bool {
        false
    }
}

async fn tab(
    c: &Ctx,
    profile: &str,
    id: &str,
    agent: Option<&str>,
    origin: &str,
) -> (Arc<LiveTab>, Arc<Page>) {
    let ws = c.workspace().unwrap();
    c.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO browser_tabs(id,workspace_id,profile_id,agent_id,url,title,state,created_at,updated_at)
                 VALUES(?,?,?,?,?,'','agent',0,0)",
                params![id, ws, profile, agent, origin],
            )?;
            Ok(())
        })
        .unwrap();
    let page = Arc::new(Page { target: id.into(), origin: origin.into(), deliveries: Mutex::default() });
    let t =
        Hub::of(&c.k).unwrap().attach(&c.k, ws, profile, id, id, None, false, page.clone()).await.unwrap();
    crate::location::event(
        &c.k,
        &t,
        "Runtime.executionContextCreated",
        &json!({"context": {
            "id": 123, "uniqueId": format!("document-{id}"), "origin": origin,
            "auxData": {"frameId": id, "isDefault": true},
        }}),
    );
    (t, page)
}

async fn profile(c: &Ctx) -> String {
    c.call("browser.profile_create", json!({"name":"Sample profile"})).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .into()
}

async fn status(c: &Ctx, t: &LiveTab) -> Value {
    c.call(STATUS, json!({"tab": t.id})).await.unwrap()
}

async fn request(c: &Ctx, t: &LiveTab, agent: Option<&str>) -> Value {
    let callback = uuid::Uuid::new_v4();
    crate::location::event(
        &c.k,
        t,
        "Runtime.bindingCalled",
        &json!({"name":"__chausarLocationRequest","executionContextId":123,
            "payload":format!("00000000-0000-4000-8000-000000000000:{callback}")}),
    );
    let state = status(c, t).await;
    assert!(state["request"].is_string());
    json!({
        "tab":t.id,"origin":state["origin"],"agent_id":agent,"request":state["request"],"choice":"remember",
        "position":{"latitude":-1.23456789,"longitude":2.34567891,"accuracy":7}
    })
}

fn phone(c: &Ctx, id: &str) -> Ctx {
    c.clone().with_device(Some(id), true).with_remote_origin(true)
}

#[tokio::test]
async fn remembered_location_requires_the_exact_device_workspace_agent_and_origin() {
    let k = testkit::kernel(vec![Box::new(crate::BrowserModule)]).await;
    let host = testkit::owner(&k);
    let device = phone(&host, "sample-phone");
    let main = profile(&host).await;
    let (first, first_page) = tab(&host, &main, "one", Some("sample"), ORIGIN).await;
    let (second, second_page) = tab(&host, &main, "two", Some("sample"), ORIGIN).await;

    let local = device.call(ANSWER, request(&device, &first, Some("sample")).await).await.unwrap();
    assert!(local["grant"].is_string());
    assert!(status(&device, &second).await["grant"].is_null());
    assert!(status(&device, &second).await["origin_scope"]["grant"].is_null());

    let mut explicit = request(&device, &first, Some("sample")).await;
    explicit["across_tabs"] = json!(true);
    let remembered = device.call(ANSWER, explicit).await.unwrap();
    assert!(remembered["grant"].is_null());
    let grant = remembered["origin_scope"]["grant"].as_str().unwrap();
    assert_eq!(status(&device, &second).await["origin_scope"]["grant"], grant);
    assert!(lock(&second_page.deliveries).is_empty());

    let mut reuse = request(&device, &second, Some("sample")).await;
    reuse["choice"] = json!("reuse");
    reuse["grant"] = json!(grant);
    assert!(device.call(ANSWER, reuse.clone()).await.is_err());
    reuse["across_tabs"] = json!(true);
    for caller in [host.clone(), phone(&host, "another-phone")] {
        assert!(status(&caller, &second).await["origin_scope"]["grant"].is_null());
        assert!(caller.call(ANSWER, reuse.clone()).await.is_err());
    }
    let insecure = host.clone().with_device(Some("sample-phone"), false).with_remote_origin(true);
    assert_eq!(insecure.call(ANSWER, reuse.clone()).await.unwrap_err().code, Code::Denied);
    let mut missing = reuse.clone();
    missing["position"] = Value::Null;
    assert!(device.call(ANSWER, missing).await.is_err());

    let other =
        host.call("workspaces.create", json!({"name":"Other workspace","kind":"business"})).await.unwrap();
    let other_host = k.ctx(Actor::Owner, other["id"].as_str());
    let other_profile = profile(&other_host).await;
    for (id, agent, origin, caller, profile) in [
        ("other-agent", Some("other"), ORIGIN, device.clone(), &main),
        ("other-port", Some("sample"), "https://location.example.invalid:9443", device.clone(), &main),
        (
            "other-subdomain",
            Some("sample"),
            "https://other.location.example.invalid:8443",
            device.clone(),
            &main,
        ),
        ("other-workspace", Some("sample"), ORIGIN, phone(&other_host, "sample-phone"), &other_profile),
        ("ownerless", None, ORIGIN, device.clone(), &main),
    ] {
        let (tab, page) = tab(&caller, profile, id, agent, origin).await;
        let mut wrong_scope = request(&caller, &tab, agent).await;
        wrong_scope["across_tabs"] = json!(true);
        if agent.is_none() {
            assert!(status(&caller, &tab).await["origin_scope"].is_null());
            assert!(caller.call(ANSWER, wrong_scope.clone()).await.is_err());
        }
        assert!(status(&caller, &tab).await["origin_scope"]["grant"].is_null());
        wrong_scope["choice"] = json!("reuse");
        wrong_scope["grant"] = json!(grant);
        assert!(caller.call(ANSWER, wrong_scope).await.is_err());
        assert!(lock(&page.deliveries).is_empty());
    }

    // Only a fresh reading reaches the second callback, and the earlier choice
    // remains reviewable and revocable after the first tab's document is gone.
    crate::location::event(&k, &first, "Runtime.executionContextsCleared", &json!({}));
    let mut wrong_callback = reuse.clone();
    wrong_callback["request"] = json!("from-an-earlier-document");
    assert!(device.call(ANSWER, wrong_callback).await.is_err());
    reuse["position"]["latitude"] = json!(10);
    device.call(ANSWER, reuse).await.unwrap();
    assert_eq!(
        *lock(&second_page.deliveries),
        vec![json!({"latitude":10.0,"longitude":2.34567891,"accuracy":7.0})]
    );
    assert_eq!(lock(&first_page.deliveries).len(), 2);
    let mut outstanding = request(&device, &second, Some("sample")).await;
    let revoke = json!({"tab":second.id,"origin":ORIGIN,"agent_id":"sample","across_tabs":true,
        "choice":"revoke","grant":grant});
    let ended = device.call(ANSWER, revoke).await.unwrap();
    assert!(ended["origin_scope"]["grant"].is_null());
    outstanding["choice"] = json!("reuse");
    outstanding["across_tabs"] = json!(true);
    outstanding["grant"] = json!(grant);
    assert!(device.call(ANSWER, outstanding).await.is_err());
    assert_eq!(lock(&second_page.deliveries).len(), 1);

    for entry in std::fs::read_dir(k.home().root()).unwrap().flatten() {
        if entry.file_type().unwrap().is_file() {
            let bytes = std::fs::read(entry.path()).unwrap();
            for marker in ["1.23456789", "2.34567891", grant] {
                assert!(!bytes.windows(marker.len()).any(|window| window == marker.as_bytes()));
            }
        }
    }
}

#[tokio::test]
async fn location_choice_expiry_does_not_authorize_a_fresh_callback() {
    let k = testkit::kernel(vec![Box::new(crate::BrowserModule)]).await;
    let owner = testkit::owner(&k);
    let profile = profile(&owner).await;
    let (first, _) = tab(&owner, &profile, "first", Some("sample"), ORIGIN).await;
    let (second, page) = tab(&owner, &profile, "second", Some("sample"), ORIGIN).await;
    let mut explicit = request(&owner, &first, Some("sample")).await;
    explicit["across_tabs"] = json!(true);
    let grant = owner.call(ANSWER, explicit).await.unwrap()["origin_scope"]["grant"].clone();
    assert!(grant.is_string());
    k.clock().advance(5 * MINUTE);

    let mut reuse = request(&owner, &second, Some("sample")).await;
    reuse["choice"] = json!("reuse");
    reuse["across_tabs"] = json!(true);
    reuse["grant"] = grant;
    assert!(owner.call(ANSWER, reuse).await.is_err());
    assert!(lock(&page.deliveries).is_empty());
}
