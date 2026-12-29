use super::*;
use chausar_kernel::{Ctx, testkit};
use tokio::sync::broadcast;

mod memory;

const URL: &str = "http://127.0.0.1:8000/sample";

#[derive(Default)]
struct Outline {
    loader: AtomicUsize,
    changed: AtomicBool,
    inputs: AtomicUsize,
}

fn ax(id: u32, role: &str, name: &str) -> Value {
    json!({"nodeId":id.to_string(), "backendDOMNodeId":id, "role":{"value":role},"name":{"value":name}})
}

#[async_trait::async_trait]
impl Cdp for Outline {
    async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        if method.starts_with("Input.") || method == "DOM.focus" {
            self.inputs.fetch_add(1, Ordering::SeqCst);
        }
        let loader = self.loader.load(Ordering::SeqCst).to_string();
        Ok(match method {
            "Target.closeTarget" => json!({"success":true}),
            "Target.attachToTarget" => json!({"sessionId":params["targetId"]}),
            "Target.getTargetInfo" => json!({"targetInfo":{"url":URL,"title":"Sample outline"}}),
            "Page.getFrameTree" => json!({"frameTree":{"frame":{"id":session,"loaderId":loader,"url":URL}}}),
            "Runtime.evaluate" if params["expression"] == "document.readyState" => {
                json!({"result":{"value":"complete"}})
            }
            "Accessibility.getFullAXTree" => {
                let changed = self.changed.load(Ordering::SeqCst);
                let mut root = ax(1, "RootWebArea", "Sample outline");
                let mut nodes = vec![ax(2, "button", "Keep this control")];
                if changed {
                    nodes.extend([ax(4, "button", "Add a control"), ax(5, "StaticText", "Current status")]);
                } else {
                    nodes.extend([
                        ax(3, "button", "Remove this control"),
                        ax(5, "StaticText", "Previous status"),
                    ]);
                }
                nodes.extend((10..32).map(|i| ax(i, "heading", &format!("Unchanged section {i}"))));
                root["childIds"] = Value::Array(nodes.iter().map(|node| node["nodeId"].clone()).collect());
                nodes.insert(0, root);
                json!({"nodes":nodes})
            }
            _ => json!({}),
        })
    }

    fn events(&self) -> broadcast::Receiver<CdpEvent> {
        broadcast::channel(1).1
    }

    fn closed(&self) -> bool {
        false
    }
}

async fn sample() -> (Kernel, Arc<Outline>, Arc<LiveTab>, Arc<LiveTab>) {
    let k = testkit::kernel(vec![Box::new(crate::BrowserModule)]).await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let profile = owner.call("browser.profile_create", json!({"name":"Sample"})).await.unwrap();
    let profile = profile["id"].as_str().unwrap();
    owner.call("browser.profile_agents", json!({"id":profile,"agents":["one","two"]})).await.unwrap();
    k.db()
        .write(|tx| {
            for id in ["first", "second"] {
                tx.execute(
                "INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,created_at,updated_at)
                 VALUES(?,?,?,?,'','agent',0,0)",
                params![id, ws, profile, URL],
            )?;
            }
            Ok(())
        })
        .unwrap();
    let hub = Hub::of(&k).unwrap();
    let outline = Arc::new(Outline::default());
    let a = hub.attach(&k, &ws, profile, "first", "first", None, false, outline.clone()).await.unwrap();
    let b = hub.attach(&k, &ws, profile, "second", "second", None, false, outline.clone()).await.unwrap();
    *lock(&a.url) = URL.into();
    *lock(&b.url) = URL.into();
    (k, outline, a, b)
}

async fn snapshot(c: &Ctx, t: &LiveTab, previous: &Value, full: bool) -> Value {
    c.call("browser.snapshot", json!({"tab":t.id,"since":previous["snapshot_id"],"full":full})).await.unwrap()
}

fn text(v: &Value) -> &str {
    v["snapshot"]["text"].as_str().unwrap()
}

fn reference<'a>(outline: &'a str, label: &str) -> &'a str {
    outline
        .lines()
        .find(|line| line.contains(label))
        .unwrap()
        .split_once('[')
        .unwrap()
        .1
        .trim_end_matches(']')
}

#[tokio::test]
async fn repeated_snapshot_reconstructs_the_outline_and_retires_removed_refs() {
    let (k, sample, tab, _) = sample().await;
    let agent = testkit::agent(&k, "one");
    let first = snapshot(&agent, &tab, &Value::Null, false).await;
    let keep = reference(text(&first), "Keep this control");
    let removed = reference(text(&first), "Remove this control");
    assert!(first["snapshot_id"].is_string());
    assert!(first["changes"].is_null());
    let unchanged = snapshot(&agent, &tab, &first, false).await;
    assert_eq!(unchanged["changes"]["since"], first["snapshot_id"]);
    assert_eq!(unchanged["changes"]["delete_lines"], 0);
    assert_eq!(text(&unchanged), "");

    sample.changed.store(true, Ordering::SeqCst);
    let delta = snapshot(&agent, &tab, &unchanged, false).await;
    assert_eq!(delta["snapshot"]["untrusted"], true);
    assert_eq!(delta["changes"]["since"], unchanged["snapshot_id"]);
    assert_eq!(delta["changes"]["removed_refs"], json!([removed]));
    assert!(text(&delta).contains("Add a control"));
    assert!(text(&delta).contains("Current status"));
    assert!(!delta.to_string().contains("Previous status"));
    assert!(crate::page::resolve(&tab, keep).is_ok());
    assert!(crate::page::resolve(&tab, removed).is_err());

    let start = delta["changes"]["start_line"].as_u64().unwrap() as usize;
    let delete = delta["changes"]["delete_lines"].as_u64().unwrap() as usize;
    let mut lines: Vec<_> = text(&first).split_inclusive('\n').collect();
    drop(lines.splice(start..start + delete, text(&delta).split_inclusive('\n')));
    let full = snapshot(&agent, &tab, &delta, true).await;
    assert!(full["changes"].is_null());
    assert_eq!(lines.concat(), text(&full));
    assert_eq!(reference(text(&full), "Keep this control"), keep);

    sample.changed.store(false, Ordering::SeqCst);
    let restored = snapshot(&agent, &tab, &full, true).await;
    assert_ne!(reference(text(&restored), "Remove this control"), removed);
}

#[tokio::test]
async fn snapshot_bases_are_scoped_to_the_tab_agent_run_document_and_grant() {
    let (k, sample, first, second) = sample().await;
    let agent = testkit::agent(&k, "one");
    let other = testkit::agent(&k, "two");
    let owner = testkit::owner(&k);
    let next_run =
        agent.clone().with_actor(Actor::Agent { agent_id: "one".into(), run_id: "new-run".into() });

    let base = snapshot(&agent, &first, &Value::Null, false).await;
    let ref_first = reference(text(&base), "Keep this control");
    let other_tab = snapshot(&agent, &second, &base, false).await;
    assert!(other_tab["changes"].is_null());
    assert!(crate::page::resolve(&second, ref_first).is_err());

    let different = snapshot(&other, &first, &base, false).await;
    assert!(different["changes"].is_null());
    let base = snapshot(&agent, &first, &Value::Null, false).await;
    assert!(snapshot(&next_run, &first, &base, false).await["changes"].is_null());

    let base = snapshot(&agent, &first, &Value::Null, false).await;
    sample.loader.fetch_add(1, Ordering::SeqCst);
    let reloaded = snapshot(&agent, &first, &base, false).await;
    assert!(reloaded["changes"].is_null());
    assert!(crate::page::resolve(&first, ref_first).is_err());

    let ref_reloaded = reference(text(&reloaded), "Keep this control");
    let picker_id = lock(&first.refs).picker_id.get_or_init(|| new_id("document")).clone();
    owner
        .call("browser.profile_agents", json!({"id":first.profile_id,"agents":["one","two","three"]}))
        .await
        .unwrap();
    let added = snapshot(&agent, &first, &reloaded, false).await;
    assert!(added["changes"].is_null());
    assert_eq!(reference(text(&added), "Keep this control"), ref_reloaded);
    assert_eq!(lock(&first.refs).picker_id.get(), Some(&picker_id));

    owner.call("browser.profile_agents", json!({"id":first.profile_id,"agents":["two"]})).await.unwrap();
    let rejected = agent.call("browser.snapshot", json!({"tab":first.id,"since":added["snapshot_id"]})).await;
    assert!(rejected.is_err());
    assert!(crate::page::resolve(&first, ref_reloaded).is_err());
    assert!(lock(&first.refs).picker_id.get().is_none());
    owner
        .call("browser.profile_agents", json!({"id":first.profile_id,"agents":["one","two"]}))
        .await
        .unwrap();
    let permitted = snapshot(&agent, &first, &added, false).await;
    assert!(permitted["changes"].is_null());

    owner.call("browser.ask_person", json!({"tab":first.id,"reason":"Review the sample"})).await.unwrap();
    assert!(lock(&first.refs).delivered.is_none());
    let returned = owner.call("browser.hand_back", json!({"tab":first.id})).await.unwrap();
    assert_eq!(returned["url"], "about:blank");
    assert!(first.protected());
    let hub = Hub::of(&k).unwrap();
    assert!(hub.live(&first.id).is_none());
    // Private handoffs retire the target. Reopen the sample using the same logical tab.
    let fresh = hub
        .attach(&k, &first.workspace_id, &first.profile_id, &first.id, "reopened", None, false, sample)
        .await
        .unwrap();
    *lock(&fresh.url) = URL.into();
    assert!(snapshot(&agent, &fresh, &permitted, false).await["changes"].is_null());
}

#[tokio::test]
async fn click_and_type_reject_refs_from_another_tab_or_document_before_input() {
    let (k, cdp, first, second) = sample().await;
    let owner = testkit::owner(&k);
    let original = snapshot(&owner, &first, &Value::Null, false).await;
    let reference = reference(text(&original), "Keep this control");
    snapshot(&owner, &second, &Value::Null, false).await;
    cdp.loader.fetch_add(1, Ordering::SeqCst);
    snapshot(&owner, &first, &original, false).await;

    for tab in [&first.id, &second.id] {
        let click = owner.call("browser.click", json!({"tab":tab,"ref":reference})).await;
        let typed = owner.call("browser.type", json!({"tab":tab,"ref":reference,"text":"Sample"})).await;
        for result in [click, typed] {
            assert_eq!(result.unwrap_err().code, Code::NotFound);
        }
    }
    assert_eq!(cdp.inputs.load(Ordering::SeqCst), 0);
    k.shutdown().await;
}
