use super::*;
use chausar_browser::{hub::Hub, page::eval};
use chausar_kernel::{Autonomy, Module, Setup};

const USE: &str = "browser.foreground";

async fn watch(k: &Kernel, c: &Ctx, tab: &str) -> Value {
    let mut signals = k.signals();
    c.call("browser.watch", json!({"tab":tab,"on":true})).await.unwrap();
    let mut document = Value::Null;
    while let Ok(s) = signals.try_recv() {
        if s.kind == "frame" && s.channel == tab {
            document = s.data["document"].clone();
        }
    }
    assert!(document.is_string());
    document
}

struct Level(Autonomy);

#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

#[tokio::test]
async fn agents_never_borrow_a_view_or_answer_location() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(BrowserModule), Box::new(Level(level))]).await;
        let agent = testkit::agent(&k, "sample");
        for (op, args) in [
            (USE, json!({"tab":"one","events":[{"kind":"key","type":"keyDown","key":"a"}]})),
            ("browser.location", json!({"tab":"one"})),
            (
                "browser.location_answer",
                json!({"tab":"one","origin":"https://example.invalid","choice":"remember","across_tabs":true,"request":"made-up","position":{"latitude":0,"longitude":0,"accuracy":10}}),
            ),
            (
                "browser.site_permission",
                json!({"origin":"https://example.invalid","permission":"geolocation","setting":"granted"}),
            ),
            ("browser.take", json!({"tab":"one"})),
            ("browser.hand_back", json!({"tab":"one"})),
        ] {
            assert_eq!(agent.call(op, args).await.unwrap_err().code, Code::Denied, "{level:?}: {op}");
        }
    }
}

#[tokio::test]
async fn only_the_active_view_can_release_a_pause_and_never_an_explicit_takeover() {
    let Some(k) = kernel().await else { return };
    let (base, _, _) = fixture::serve().await;
    fixture::known(&k, &base);
    let a = testkit::agent(&k, "sample");
    let c = testkit::owner(&k);
    let one = open(&a, &format!("{base}/form")).await;
    let two = open(&a, &format!("{base}/article")).await;
    let live = Hub::of(&k).unwrap().live(&one).unwrap();
    let tab = json!({"tab":one});
    let mut key = json!({"tab":one,"events":[{"kind":"key","type":"keyDown","key":"x","text":"x"}]});
    assert!(c.call(USE, key.clone()).await.is_err());
    let document = watch(&k, &c, &one).await;
    assert!(c.call(USE, key.clone()).await.is_err());
    key["document"] = document.clone();
    for event in [json!({"kind":"mouse","type":"mouseMoved"}), json!({"kind":"key","type":"keyUp"})] {
        assert!(c.call(USE, json!({"tab":one,"document":document,"events":[event]})).await.is_err());
    }
    let old = find(&snap(&a, &one).await, "textbox", "Your name");
    eval(&live, "document.querySelector('input').focus();true").await.unwrap();
    let view = c.call(USE, key.clone()).await.unwrap();
    assert_eq!(eval(&live, "document.activeElement.value").await.unwrap(), "x");
    for op in ["browser.snapshot", "browser.reload", "browser.close", "browser.tab"] {
        assert_eq!(a.call(op, tab.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    }
    assert_eq!(
        a.call("browser.type", json!({"tab":one,"ref":old,"text":"overwritten"})).await.unwrap_err().code,
        Code::NotAllowedNow
    );
    assert_eq!(a.call("browser.tabs", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    assert_eq!(a.call("browser.history", tab.clone()).await.unwrap(), json!([]));
    assert!(
        a.call("browser.recordings", json!({}))
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["tab"] != one)
    );
    snap(&a, &two).await;
    assert!(c.call(USE, key).await.is_err());
    assert!(c.call(USE, json!({"tab":one,"lease":"another","release":true})).await.is_err());
    c.call(USE, json!({"tab":one,"lease":view["lease"],"document":document})).await.unwrap();
    let leave = json!({"tab":one,"lease":view["lease"],"release":true});
    c.call(USE, leave.clone()).await.unwrap();
    assert!(!live.with_owner());
    assert_ne!(find(&snap(&a, &one).await, "textbox", "Your name"), old);

    eval(&live, "window.clicks=0;document.addEventListener('mousedown',()=>clicks++);true").await.unwrap();
    let next = c.call(USE, json!({"tab":one,"document":document,"events":[{"kind":"mouse","type":"mousePressed","x":8,"y":8,"button":"left","clicks":1}]})).await.unwrap();
    assert_eq!(eval(&live, "clicks").await.unwrap(), 1);
    assert!(c.call(USE, leave).await.is_err());
    c.call("browser.take", tab.clone()).await.unwrap();
    assert!(c.call(USE, json!({"tab":one,"lease":next["lease"],"release":true})).await.is_err());
    c.call("browser.watch", json!({"tab":one,"on":false})).await.unwrap();
    assert_eq!(c.call("browser.tab", tab.clone()).await.unwrap()["state"], "person");
    c.call("browser.hand_back", tab.clone()).await.unwrap();
    a.call("browser.ask_person", json!({"tab":one,"reason":"Check the page"})).await.unwrap();
    assert!(c.call(USE, json!({"tab":one,"lease":next["lease"],"release":true})).await.is_err());
    assert_eq!(c.call("browser.tab", tab).await.unwrap()["state"], "asked");
    stop(&k).await;
}

#[tokio::test]
async fn a_press_on_a_displayed_form_cannot_submit_its_replacement() {
    let Some(k) = kernel().await else { return };
    let (base, _, seen) = fixture::serve().await;
    fixture::known(&k, &base);
    let c = testkit::owner(&k);
    let tab = open(&testkit::agent(&k, "sample"), &format!("{base}/form")).await;
    let t = Hub::of(&k).unwrap().live(&tab).unwrap();
    eval(
        &t,
        r#"document.body.innerHTML='<button style="width:250px;height:100px">View details</button>';true"#,
    )
    .await
    .unwrap();
    let document = watch(&k, &c, &tab).await;

    // The same address now has a submit button at the same coordinates.
    c.call("browser.reload", json!({"tab":tab})).await.unwrap();
    eval(&t, r#"
        document.body.innerHTML='<form action="/submit" method="post"><button style="width:250px;height:100px">Place order</button></form>';
        window.actions=[];
        for (const kind of ['mousedown','mouseup','keydown','submit']) document.addEventListener(kind,e=>{e.preventDefault();actions.push(kind)});
        document.querySelector('button').focus();true"#).await.unwrap();
    assert_eq!(eval(&t, "document.elementFromPoint(30,30).innerText").await.unwrap(), "Place order");
    let mouse = |kind| json!({"kind":"mouse","type":kind,"x":30,"y":30,"button":"left","clicks":1});
    for events in [
        json!([mouse("mousePressed"), mouse("mouseReleased")]),
        json!([{"kind":"key","type":"keyDown","key":"Enter","vk":13,"text":"\r"}]),
    ] {
        let press = json!({"tab":tab,"document":document,"events":events});
        assert_eq!(c.call(USE, press).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(eval(&t, "window.actions").await.unwrap(), json!([]));
    assert!(!t.with_owner());
    assert!(seen.all().is_empty(), "unexpected requests: {:?}", seen.all());
    stop(&k).await;
}

#[tokio::test]
async fn a_slow_connection_catches_up_after_wheel_input_and_cannot_resume_in_private_entry() {
    use chausar_kernel::kernel::ClientConnection;
    use tokio_util::sync::CancellationToken;
    let Some(k) = kernel().await else { return };
    let (base, _, _) = fixture::serve().await;
    fixture::known(&k, &base);
    let owner = testkit::owner(&k);
    let socket = || {
        testkit::owner(&k)
            .with_remote_origin(true)
            .with_client_connection(ClientConnection::new(CancellationToken::new()))
    };
    let remote = socket();
    let driver = socket();
    let tab = open(&testkit::agent(&k, "sample"), &format!("{base}/article")).await;
    let live = Hub::of(&k).unwrap().live(&tab).unwrap();
    eval(
        &live,
        "document.body.style.height='5000px';document.body.style.background='linear-gradient(red,blue)';true",
    )
    .await
    .unwrap();
    let start = |viewer: &str| json!({"tab":tab,"on":true,"viewer":viewer});
    let mut signals = k.signals();
    let initial = remote.call("browser.watch", start("slow")).await.unwrap();
    let first = driver.call("browser.watch", start("driver")).await.unwrap();
    assert!(initial["frame"]["data"].as_str().unwrap().len() > 1000);
    let wheel = json!({"tab":tab,"viewer":"driver","document":first["frame"]["document"],
        "events":[{"kind":"wheel","x":30,"y":30,"dx":0,"dy":640}]});
    let lease = driver.call(USE, wheel.clone()).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    assert!(eval(&live, "scrollY").await.unwrap().as_f64().unwrap() > 0.);
    let after = json!({"tab":tab,"viewer":"slow","on":true,"after":initial["serial"]});
    let current = remote.call("browser.watch", after.clone()).await.unwrap();
    assert_ne!(current["frame"]["data"], initial["frame"]["data"]);
    assert_eq!(current["frame"]["document"], initial["frame"]["document"]);
    assert!(current["frame"]["data"].is_string());
    assert!(!std::iter::from_fn(|| signals.try_recv().ok()).any(|s| s.kind == "frame"));
    driver.call(USE, json!({"tab":tab,"lease":lease["lease"],"release":true})).await.unwrap();
    owner.call("browser.ask_person", json!({"tab":tab,"reason":"Review this page"})).await.unwrap();
    owner.call("browser.take", json!({"tab":tab})).await.unwrap();
    assert!(remote.call("browser.watch", after).await.is_err());
    assert!(driver.call("browser.input", wheel).await.is_err());
    assert!(socket().call("browser.watch", start("new")).await.is_err());
    stop(&k).await;
}
