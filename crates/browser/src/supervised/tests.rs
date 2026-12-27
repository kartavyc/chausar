use super::*;
use crate::BrowserModule;
use crate::cdp::{Cdp, CdpEvent};
use chausar_kernel::{Actor, Module, testkit};
use serde_json::{Value, json};
use tokio::sync::broadcast;

const ORIGIN: &str = "https://catalog.test:8443";

struct FictionalChat;
#[async_trait::async_trait]
impl Module for FictionalChat {
    fn name(&self) -> &'static str {
        "fixture"
    }

    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(Conversations {
            agent: |_, _, id| if id == "reader" { Ok("Reader".into()) } else { Err(stale()) },
            recipient: |db, _, id, agent, run| {
                if id != "direct-chat" || agent != "reader" || run.is_some_and(|r| r != "selected-run") {
                    return Err(stale());
                }
                let revision = db.query_row("SELECT n FROM fixture WHERE key='chat'", [], |r| r.get(0))?;
                Ok(Recipient {
                    conversation_id: id.into(),
                    conversation_title: "Catalogue notes".into(),
                    agent_id: agent.into(),
                    agent_name: "Reader".into(),
                    revision: (revision, 0, 0),
                })
            },
            start: |_, _, _, _, _| Ok("selected-run".into()),
        }));
        s.provide(Arc::new(chausar_kernel::browser_excerpt::Audience(|db, _, _| {
            Ok(db.query_row("SELECT n FROM fixture WHERE key='audience'", [], |r| r.get(0))?)
        })));
    }
}

struct Page {
    events: broadcast::Sender<CdpEvent>,
    data: Mutex<(&'static str, &'static str)>,
}

#[async_trait::async_trait]
impl Cdp for Page {
    async fn call(&self, _: Option<&str>, method: &str, _: Value) -> Result<Value> {
        let &(site, words) = &*self.data.lock().unwrap();
        Ok(match method {
            "Page.getFrameTree" => json!({"frameTree":{"frame":{
                "id":"document", "loaderId":"fictional-loader", "url": format!("{site}/products"), "securityOrigin":site
            }}}),
            "Page.createIsolatedWorld" => json!({"executionContextId":1}),
            "Runtime.evaluate" => json!({"result":{"objectId":"visible-text"}}),
            "Runtime.getProperties" => {
                let entries = json!({"items":[{
                    "label":"A label", "destination":"", "rect":[0,0,1,1],
                    "excerpt":{"text":words,"nearby":"This extra text stays out"}
                }],"truncated":false});
                json!({"result":[
                    {"name":"0","value":{"value":entries.to_string()}},
                    {"name":"1","value":{"objectId":"synthetic-node"}}
                ]})
            }
            "DOM.describeNode" => json!({"node":{"backendNodeId":2}}),
            "Runtime.releaseObjectGroup" => json!({}),
            _ => panic!("Unexpected browser command: {method}"),
        })
    }
    fn events(&self) -> broadcast::Receiver<CdpEvent> {
        self.events.subscribe()
    }
    fn closed(&self) -> bool {
        false
    }
}

struct SetupSite {
    host: Ctx,
    page: Arc<Page>,
    profile: Value,
    assignment: Value,
}

impl SetupSite {
    async fn preview(&self) -> Result<Value> {
        self.host
            .call(
                "browser.supervised_review",
                json!({
                    "profile":self.profile, "assignment":self.assignment, "conversation":"direct-chat"
                }),
            )
            .await
    }

    async fn share(&self, review: &Value) -> Result<Value> {
        self.host.call("browser.supervised_share", json!({
            "review":review["review"], "stamp":review["excerpts"][0]["stamp"], "question":"What colour is it?"
        })).await
    }

    fn agent(&self, agent: &str, run: &str) -> Ctx {
        self.host
            .k
            .ctx(Actor::Agent { agent_id: agent.into(), run_id: run.into() }, self.host.workspace().ok())
    }

    async fn take(&self, c: &Ctx, key: &Value) -> Result<String> {
        self.host.k.ext::<Delivery>().unwrap().0.take(c, "selected-run", key.as_str().unwrap()).await
    }
}

async fn setup_site() -> SetupSite {
    let k = testkit::kernel(vec![Box::new(BrowserModule), Box::new(FictionalChat)]).await;
    k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TABLE fixture(key TEXT PRIMARY KEY, n INTEGER NOT NULL);
                         INSERT INTO fixture VALUES('chat',1),('audience',1);",
            )?;
            Ok(())
        })
        .unwrap();
    let host = testkit::owner(&k);
    let profile =
        host.call("browser.supervised_create", json!({"name":"Catalogue"})).await.unwrap()["id"].clone();
    let assignment = host
        .call(
            "browser.supervised_assign",
            json!({
                "profile":profile, "origin":ORIGIN, "agent":"reader"
            }),
        )
        .await
        .unwrap()["id"]
        .clone();
    let page = Arc::new(Page {
        events: broadcast::channel(64).0,
        data: Mutex::new((ORIGIN, "The sample mug is blue.")),
    });
    let window = Arc::new(Window::new(
        None,
        page.clone(),
        page.events(),
        host.workspace().unwrap(),
        "document".into(),
        "session".into(),
    ));
    k.ext::<Sessions>().unwrap().windows.lock().await.insert(profile.as_str().unwrap().into(), window);
    SetupSite { host, page, profile, assignment }
}

#[test]
fn assignment_addresses_are_exact() {
    assert_eq!(exact("https://CATALOG.test:8443/").unwrap(), ORIGIN);
    assert_eq!(exact("https://catalog.test:443").unwrap(), "https://catalog.test");
    for invalid in [
        "https:catalog.test",
        "https://*.test",
        "http://catalog.test",
        "https://catalog.test/a/..",
        "https://catalog.test?key=value",
        "https://catalog.test/#area",
        "https://name@catalog.test",
        "https://cata\tlog.test",
        "https://catalog.test//",
        "https://catalog.test:0/path",
    ] {
        assert!(exact(invalid).is_err(), "{invalid}");
    }
    assert_ne!(origin("https://catalog.test:9443/products").as_deref(), Some(ORIGIN));
    assert_ne!(origin("https://sub.catalog.test:8443").as_deref(), Some(ORIGIN));
}

#[tokio::test]
async fn only_the_host_can_review_and_only_the_exact_run_can_receive_once() {
    let site = setup_site().await;
    for c in [
        site.host.clone().with_remote_origin(true),
        site.host.clone().with_device(Some("paired-owner"), true),
        site.agent("reader", "selected-run"),
    ] {
        assert!(
            c.call(
                "browser.supervised_review",
                json!({
                    "profile":site.profile, "assignment":site.assignment, "conversation":"direct-chat"
                })
            )
            .await
            .is_err()
        );
    }
    // Even a host owner cannot use the dedicated profile in the ordinary browser.
    assert!(
        !site
            .host
            .call("browser.profiles", json!({}))
            .await
            .unwrap()
            .to_string()
            .contains(site.profile.as_str().unwrap())
    );
    assert!(
        site.host
            .call("browser.profile_agents", json!({"id":site.profile,"agents":["reader"]}))
            .await
            .is_err()
    );

    let review = site.preview().await.unwrap();
    assert_eq!(review["origin"], ORIGIN);
    assert_eq!(review["excerpts"][0]["text"], "The sample mug is blue.");
    assert!(!review.to_string().contains("This extra text stays out"));
    assert!(!review.to_string().contains("/products"));

    let recipient = site.agent("reader", "selected-run");
    assert!(site.take(&recipient, &review["review"]).await.is_err());
    assert_eq!(site.share(&review).await.unwrap()["run_id"], "selected-run");
    assert!(site.take(&site.agent("reader", "other-run"), &review["review"]).await.is_err());
    assert!(site.take(&site.agent("other-agent", "selected-run"), &review["review"]).await.is_err());
    assert_eq!(site.take(&recipient, &review["review"]).await.unwrap(), "The sample mug is blue.");
    assert!(site.take(&recipient, &review["review"]).await.is_err());
    assert!(site.share(&review).await.is_err());
}

#[tokio::test]
async fn navigation_content_recipient_or_authority_changes_withdraw_the_review() {
    let site = setup_site().await;
    let review = site.preview().await.unwrap();
    // Going away and back within the same document leaves the same URL and loader.
    let _ = site.page.events.send(CdpEvent {
        method: "Page.navigatedWithinDocument".into(),
        session: Some("session".into()),
        params: json!({"frameId":"document","url":"https://catalog.test:8443/products#another"}),
    });
    assert!(site.share(&review).await.is_err());

    let review = site.preview().await.unwrap();
    site.share(&review).await.unwrap();
    *site.page.data.lock().unwrap() = (ORIGIN, "The sample mug is red.");
    let recipient = site.agent("reader", "selected-run");
    assert!(site.take(&recipient, &review["review"]).await.is_err());

    for key in ["chat", "audience"] {
        let review = site.preview().await.unwrap();
        site.share(&review).await.unwrap();
        site.host
            .k
            .db()
            .write(|tx| {
                tx.execute("UPDATE fixture SET n=n+1 WHERE key=?", [key])?;
                Ok(())
            })
            .unwrap();
        assert!(site.take(&recipient, &review["review"]).await.is_err());
    }

    *site.page.data.lock().unwrap() = ("https://catalog.test:9443", "The sample mug is blue.");
    assert!(site.preview().await.is_err());
}

#[tokio::test]
async fn revoking_and_reassigning_a_site_never_revives_a_pending_share() {
    let site = setup_site().await;
    let review = site.preview().await.unwrap();
    site.share(&review).await.unwrap();
    site.host
        .call(
            "browser.supervised_revoke",
            json!({
                "profile":site.profile, "assignment":site.assignment
            }),
        )
        .await
        .unwrap();
    let fresh = site
        .host
        .call(
            "browser.supervised_assign",
            json!({
                "profile":site.profile, "origin":ORIGIN, "agent":"reader"
            }),
        )
        .await
        .unwrap();
    assert_ne!(fresh["id"], site.assignment);
    assert!(site.take(&site.agent("reader", "selected-run"), &review["review"]).await.is_err());
}
