use super::*;
use chausar_kernel::testkit;
use tokio::sync::{Notify, broadcast};

const USE: &str = "browser.foreground";
const URL: &str = "http://127.0.0.1:8000/form";

#[derive(Default)]
struct Form {
    loader: AtomicUsize,
    capturing: Notify,
    finish: Notify,
    replace_on_press: AtomicBool,
    replace_on_capture: AtomicBool,
    hold_input: AtomicBool,
    sending_input: Notify,
    finish_input: Notify,
    input: Mutex<Vec<(usize, String)>>,
}

#[async_trait::async_trait]
impl Cdp for Form {
    async fn call(&self, _: Option<&str>, method: &str, params: Value) -> Result<Value> {
        let loader = self.loader.load(Ordering::SeqCst);
        match method {
            "Target.attachToTarget" => return Ok(json!({"sessionId":"session"})),
            "Page.getFrameTree" => {
                return Ok(json!({"frameTree":{"frame":{
                    "id":"target","loaderId":loader.to_string(),"url":URL
                }}}));
            }
            "Page.captureScreenshot" if params["format"] == "png" => {
                self.capturing.notify_one();
                self.finish.notified().await;
                return Ok(json!({"data":"cGljdHVyZQ=="}));
            }
            "Page.captureScreenshot" => {
                if self.replace_on_capture.swap(false, Ordering::SeqCst) {
                    self.loader.fetch_add(1, Ordering::SeqCst);
                }
                return Ok(json!({"data":"picture"}));
            }
            "Target.getTargetInfo" => return Ok(json!({"targetInfo":{"url":URL}})),
            m if m.starts_with("Input.") => {
                lock(&self.input).push((loader, params["type"].as_str().unwrap_or(m).into()));
                if self.hold_input.swap(false, Ordering::SeqCst) {
                    self.sending_input.notify_one();
                    self.finish_input.notified().await;
                }
                if self.replace_on_press.swap(false, Ordering::SeqCst) {
                    self.loader.fetch_add(1, Ordering::SeqCst);
                }
            }
            _ => {}
        }
        Ok(json!({}))
    }
    fn events(&self) -> broadcast::Receiver<CdpEvent> {
        broadcast::channel(1).1
    }
    fn closed(&self) -> bool {
        false
    }
}

async fn watched() -> (Kernel, Arc<Form>, Arc<LiveTab>, Value) {
    let k = testkit::kernel(vec![
        Box::new(crate::BrowserModule),
        Box::new(chausar_files::FilesModule::default()),
    ])
    .await;
    let ws = testkit::first_workspace(&k);
    let c = testkit::owner(&k);
    let profile = c.call("browser.profile_create", json!({"name":"Sample"})).await.unwrap();
    let id = profile["id"].as_str().unwrap();
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,created_at,updated_at)
             VALUES('one',?,?,?,'','agent',0,0)",
                params![ws, id, URL],
            )?;
            Ok(())
        })
        .unwrap();
    let page = Arc::new(Form::default());
    let t =
        Hub::of(&k).unwrap().attach(&k, &ws, id, "one", "target", None, false, page.clone()).await.unwrap();
    let mut signals = k.signals();
    c.call("browser.watch", json!({"tab":"one","on":true})).await.unwrap();
    let frame = signals.try_recv().unwrap();
    assert_eq!(frame.kind, "frame");
    assert!(frame.data["document"].is_string());
    (k, page, t, frame.data["document"].clone())
}

fn mouse(kind: &str) -> Value {
    json!({"kind":"mouse","type":kind,"x":25,"y":25,"button":"left","clicks":1})
}

#[tokio::test]
async fn first_manual_input_blocks_the_agent_and_old_dispatches_cannot_cross_hand_back() {
    for (event, kind) in [
        (mouse("mousePressed"), "mousePressed"),
        (json!({"kind":"key","type":"keyDown","key":"a"}), "keyDown"),
        (json!({"kind":"wheel","x":25,"y":25,"dy":10}), "mouseWheel"),
        (json!({"kind":"text","text":"sample"}), "Input.insertText"),
    ] {
        let (k, page, tab, doc) = watched().await;
        let owner = testkit::owner(&k);
        let agent = testkit::agent(&k, "sample");
        owner.call("browser.profile_agents", json!({"id":tab.profile_id,"agents":["sample"]})).await.unwrap();
        let row = json!({"tab":"one"});
        agent.call("browser.tab", row.clone()).await.unwrap();
        let generation = tab.control_generation.load(Ordering::SeqCst);

        page.hold_input.store(true, Ordering::SeqCst);
        let input = owner.call(USE, json!({"tab":"one","document":doc,"events":[event]}));
        tokio::pin!(input);
        tokio::select! {
            r = &mut input => panic!("manual input ended before dispatch: {r:?}"),
            () = page.sending_input.notified() => {}
        }
        let agent_key = json!({"tab":"one","key":"x"});
        assert_eq!(
            agent.call("browser.press", agent_key.clone()).await.unwrap_err().code,
            Code::NotAllowedNow
        );
        assert_eq!(*lock(&page.input), [(0, kind.into())]);
        page.finish_input.notify_one();
        let view = input.await.unwrap();

        owner.call("browser.take", row.clone()).await.unwrap();
        owner.call("browser.watch", json!({"tab":"one","on":false})).await.unwrap();
        owner.call("browser.watch", json!({"tab":"one","on":true})).await.unwrap();
        assert!(owner.call(USE, json!({"tab":"one","lease":view["lease"],"release":true})).await.is_err());
        assert_eq!(owner.call("browser.tab", row.clone()).await.unwrap()["state"], "person");
        assert_eq!(agent.call("browser.press", agent_key).await.unwrap_err().code, Code::NotAllowedNow);
        assert_eq!(*lock(&page.input), [(0, kind.into())]);

        owner.call("browser.hand_back", row).await.unwrap();
        // Navigation has no element reference. Its control generation must still match.
        let old = crate::foreground::dispatch(&agent, &tab, generation, None).await;
        assert!(matches!(old, Err(e) if e.code == Code::Conflict));
        let current = tab.control_generation.load(Ordering::SeqCst);
        assert!(crate::foreground::dispatch(&agent, &tab, current, None).await.is_ok());
    }
}

#[tokio::test]
async fn a_capture_that_spans_takeover_and_hand_back_does_not_return_a_picture() {
    let (k, page, tab, _) = watched().await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "sample");
    owner.call("browser.profile_agents", json!({"id":tab.profile_id,"agents":["sample"]})).await.unwrap();
    let row = json!({"tab":"one"});
    let capture = agent.call("browser.screenshot", row.clone());
    tokio::pin!(capture);
    tokio::select! {
        r = &mut capture => panic!("capture ended before takeover: {r:?}"),
        () = page.capturing.notified() => {}
    }
    owner.call("browser.take", row.clone()).await.unwrap();
    owner.call("browser.hand_back", row).await.unwrap();
    page.finish.notify_one();
    assert_eq!(capture.await.unwrap_err().code, Code::Conflict);
}

#[tokio::test]
async fn foreground_checks_the_displayed_loader_even_before_the_navigation_event_arrives() {
    let (k, page, t, doc) = watched().await;
    let c = testkit::owner(&k);
    let click = json!({"tab":"one","document":doc,"events":[mouse("mousePressed"),mouse("mouseReleased")]});
    let unbound = json!({"tab":"one","events":[mouse("mousePressed")]});
    assert_eq!(c.call(USE, unbound).await.unwrap_err().code, Code::Conflict);
    page.loader.store(1, Ordering::SeqCst);
    assert_eq!(c.call(USE, click.clone()).await.unwrap_err().code, Code::Conflict);
    assert!(!t.with_owner());
    assert!(lock(&page.input).is_empty());
    page.replace_on_capture.store(true, Ordering::SeqCst);
    assert!(t.view_picture().await.is_none());
    let replacement = t.view_picture().await.unwrap();
    assert_ne!(doc, replacement["document"]);
    assert!(c.call(USE, click).await.is_err());
    assert!(lock(&page.input).is_empty());

    let first = c
        .call(
            USE,
            json!({"tab":"one","document":replacement["document"],
        "events":[mouse("mousePressed")]}),
        )
        .await
        .unwrap();
    page.loader.store(3, Ordering::SeqCst);
    let release = json!({"tab":"one","lease":first["lease"],"document":replacement["document"],
        "events":[mouse("mouseReleased")]});
    assert_eq!(c.call(USE, release).await.unwrap_err().code, Code::Conflict);
    assert!(!t.with_owner());
    assert_eq!(*lock(&page.input), [(2, "mousePressed".into())]);
}

#[tokio::test]
async fn foreground_rechecks_each_event_in_one_packet() {
    let (k, page, t, doc) = watched().await;
    page.replace_on_press.store(true, Ordering::SeqCst);
    let events = json!([mouse("mousePressed"),mouse("mouseReleased"),{"kind":"text","text":"sample"}]);
    let call = json!({"tab":"one","document":doc,"events":events});
    assert_eq!(testkit::owner(&k).call(USE, call).await.unwrap_err().code, Code::Conflict);
    assert!(!t.with_owner());
    assert_eq!(*lock(&page.input), [(0, "mousePressed".into())]);
}

#[tokio::test]
async fn foreground_discards_old_frames_and_leases_on_same_document_navigation() {
    let (k, page, t, doc) = watched().await;
    let c = testkit::owner(&k);
    let key = json!({"kind":"key","type":"keyDown","key":"Enter"});
    let press = json!({"tab":"one","document":doc,"events":[key]});
    let first = c.call(USE, press.clone()).await.unwrap();
    let mut signals = k.signals();
    let h = Hub::of(&k).unwrap();
    let event = CdpEvent {
        session: Some(t.session.clone()),
        method: "Page.navigatedWithinDocument".into(),
        params: json!({"frameId":"target","url":URL}),
    };
    handle(
        &k,
        &h,
        &t.profile_id,
        &t.workspace_id,
        &t.cdp,
        std::path::Path::new("."),
        &mut HashMap::new(),
        event,
    )
    .await
    .unwrap();
    assert_eq!(signals.try_recv().unwrap().kind, "navigated");
    let frame =
        tokio::time::timeout(std::time::Duration::from_secs(1), signals.recv()).await.unwrap().unwrap();
    let new = &frame.data["document"];
    assert!(new.is_string());
    assert_ne!(new, &doc);
    assert!(t.screencast_document(&json!({"timestamp":1})).is_none());
    assert_eq!(t.screencast_document(&json!({"timestamp":wall() / 1000 + 1})).as_deref(), new.as_str());
    let queued = json!({"tab":"one","lease":first["lease"],"document":new,"events":[key]});
    assert!(c.call(USE, queued).await.is_err());
    assert!(c.call(USE, press).await.is_err());
    assert_eq!(*lock(&page.input), [(0, "keyDown".into())]);
    c.call(USE, json!({"tab":"one","document":new,"events":[key]})).await.unwrap();
    assert_eq!(lock(&page.input).len(), 2);
}

#[tokio::test]
async fn explicit_takeover_also_checks_the_displayed_document_when_supplied() {
    let (k, page, t, doc) = watched().await;
    let c = testkit::owner(&k);
    k.db()
        .write(|tx| {
            tx.advance::<HandoffMachine>("one", TabEvent::Take, None)?;
            Ok(())
        })
        .unwrap();
    t.person.store(true, Ordering::SeqCst);
    page.loader.store(1, Ordering::SeqCst);
    let press = json!({"tab":"one","document":doc,"events":[mouse("mousePressed")]});
    assert_eq!(c.call("browser.input", press).await.unwrap_err().code, Code::Conflict);
    assert!(lock(&page.input).is_empty());
    assert!(t.with_owner());
}

#[tokio::test]
async fn annotation_blocks_takeover_during_capture_and_rechecks_access_before_saving() {
    let (k, page, tab, _) = watched().await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "sample");
    let grant =
        |agents: Value| owner.call("browser.profile_agents", json!({"id":tab.profile_id,"agents":agents}));
    grant(json!(["sample"])).await.unwrap();
    let annotate =
        agent.call("browser.annotate", json!({"tab":"one","note":"Check here","rect":[2,3,10,12]}));
    tokio::pin!(annotate);
    tokio::select! {
        r = &mut annotate => panic!("annotation ended before capture: {r:?}"),
        () = page.capturing.notified() => {}
    }
    let take = owner.call("browser.take", json!({"tab":"one"}));
    tokio::pin!(take);
    assert!(futures::poll!(&mut take).is_pending());
    assert_eq!(load(&k, &tab.workspace_id, "one").unwrap().state, crate::model::TabState::Agent);
    // A profile grant can be withdrawn independently of the tab lock.
    grant(json!([])).await.unwrap();
    page.finish.notify_one();
    assert_eq!(annotate.await.unwrap_err().code, Code::Conflict);
    assert_eq!(take.await.unwrap()["state"], "person");
    assert_eq!(owner.call("browser.annotations", json!({"tab":"one"})).await.unwrap(), json!([]));
    let files: i64 =
        k.db().read(|db| Ok(db.query_row("SELECT count(*) FROM files", [], |r| r.get(0))?)).unwrap();
    assert_eq!(files, 0);
}
