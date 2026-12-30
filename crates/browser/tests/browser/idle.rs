use super::*;
use chausar_browser::{hub::Hub, page::eval};
use chausar_kernel::{Actor, MINUTE, Role};

async fn expire(k: &Kernel) {
    k.clock().advance(11 * MINUTE);
    Hub::of(k).unwrap().sweep(k, 10 * MINUTE).await;
}

#[tokio::test]
async fn one_draft_keeps_sibling_tabs_alive_until_cleared() {
    let Some(k) = kernel().await else { return };
    let (base, _, seen) = fixture::serve().await;
    let owner = testkit::owner(&k);
    let hub = Hub::of(&k).unwrap();
    let first = open(&owner, &format!("{base}/form")).await;
    let other = open(&owner, &format!("{base}/")).await;
    let t = hub.live(&first).unwrap();

    // A site can't hide the edit by overriding getters in its own world.
    eval(
        &t,
        r#"
        document.querySelector("textarea").value = "Unfinished";
        for (const proto of [HTMLInputElement.prototype, HTMLTextAreaElement.prototype]) {
          Object.defineProperty(proto, "value", {get: () => "", set: Object.getOwnPropertyDescriptor(proto, "value").set});
        }
        true
    "#,
    )
    .await
    .unwrap();
    expire(&k).await;
    assert!(hub.is_live(&first) && hub.is_live(&other));
    eval(
        &t,
        r#"
        document.querySelector("textarea").value = "";
        document.querySelector("input").value = "Local draft";
        true
    "#,
    )
    .await
    .unwrap();
    expire(&k).await;
    assert!(hub.is_live(&first));
    eval(
        &t,
        r#"
        document.querySelector("input").value = "";
        document.body.insertAdjacentHTML("beforeend", '<select multiple><option>First</option></select>');
        document.querySelector("select[multiple]").options[0].selected = true;
        true
    "#,
    )
    .await
    .unwrap();
    expire(&k).await;
    assert!(hub.is_live(&first));
    eval(
        &t,
        r#"
        document.querySelector("select[multiple]").options[0].selected = false;
        document.body.insertAdjacentHTML("beforeend",
          '<input type=hidden value=fixture><input readonly value=fixture><input disabled value=fixture>');
        true
    "#,
    )
    .await
    .unwrap();
    expire(&k).await;
    assert!(hub.running_profiles().is_empty());
    assert!(seen.all().iter().all(|entry| !entry.starts_with("submit")));
}

#[tokio::test]
async fn a_remote_frame_keeps_its_draft_after_a_local_sibling_disappears() {
    let Some(k) = kernel().await else { return };
    let (base, _, _) = fixture::serve().await;
    let owner = testkit::owner(&k);
    let hub = Hub::of(&k).unwrap();
    let tab = open(&owner, &format!("{base}/frames")).await;
    let t = hub.live(&tab).unwrap();
    testkit::eventually("remote frame attached", || !t.frames.lock().unwrap().is_empty()).await;
    let far = t.frames.lock().unwrap().first().unwrap().session.clone();
    eval(
        &t,
        r#"
        const near = document.querySelector("iframe").contentDocument;
        near.body.innerHTML = '<textarea>Notes</textarea>';
        true
    "#,
    )
    .await
    .unwrap();
    expire(&k).await;
    assert!(hub.is_live(&tab));

    // The other site lives in a different renderer. Its open shadow tree
    // contains the only editor left when we discard the first frame.
    let remote = |expression: &str| {
        t.cdp.call(Some(&far), "Runtime.evaluate", json!({"expression": expression, "returnByValue": true}))
    };
    let result = remote(
        r#"
        const root = document.body.attachShadow({mode:"open"});
        root.innerHTML = '<div contenteditable><b>Unfinished</b></div>';
        true
    "#,
    )
    .await
    .unwrap();
    assert_eq!(result["result"]["value"], true);
    eval(&t, r#"document.querySelector("iframe").remove(); true"#).await.unwrap();
    expire(&k).await;
    assert!(hub.is_live(&tab));
    let result = remote("root.replaceChildren(); true").await.unwrap();
    assert_eq!(result["result"]["value"], true);
    expire(&k).await;
    assert!(!hub.is_live(&tab), "a removed frame cannot pin a clean tab");
}

#[tokio::test]
async fn idle_guards_do_not_override_explicit_close_or_stop() {
    let Some(k) = kernel().await else { return };
    let (base, _, _) = fixture::serve().await;
    let owner = testkit::owner(&k);
    let hub = Hub::of(&k).unwrap();
    let first = open(&owner, &format!("{base}/chat")).await;
    let request = json!({"tab":first});
    owner.call("browser.watch", json!({"tab":first,"on":true})).await.unwrap();
    expire(&k).await;
    assert!(hub.is_live(&first));
    owner.call("browser.watch", json!({"tab":first,"on":false})).await.unwrap();
    owner.call("browser.take", request.clone()).await.unwrap();
    expire(&k).await;
    assert!(hub.is_live(&first));
    owner.call("browser.hand_back", request.clone()).await.unwrap();

    let second = open(&owner, &format!("{base}/chat")).await;
    for tab in [&first, &second] {
        eval(&hub.live(tab).unwrap(), "document.querySelector('textarea').value = 'Draft'; true")
            .await
            .unwrap();
    }
    owner.call("browser.close", request).await.unwrap();
    assert!(!hub.is_live(&first));
    assert!(hub.is_live(&second));
    owner.call("browser.stop", json!({})).await.unwrap();
    assert!(hub.running_profiles().is_empty());
}

#[tokio::test]
async fn reopening_one_page_after_stop_never_loads_its_siblings() {
    let Some(k) = kernel().await else { return };
    let (base, _, _) = fixture::serve().await;
    fixture::known(&k, &base);
    let owner = testkit::owner(&k);
    let hub = Hub::of(&k).unwrap();
    let first = open(&owner, &format!("{base}/article")).await;
    let second = open(&owner, &format!("{base}/form")).await;
    let profile = hub.live(&first).unwrap().profile_id.clone();
    assert_eq!(hub.live(&second).unwrap().profile_id, profile);
    hub.stop_profile(&profile).await;
    assert!(!hub.is_live(&first) && !hub.is_live(&second));
    let third = open(&owner, &format!("{base}/")).await;
    assert!(hub.is_live(&third));
    assert!(!hub.is_live(&first) && !hub.is_live(&second));
    let doc = snap(&owner, &first).await;
    assert!(doc["snapshot"]["text"].as_str().unwrap().contains("Week one"));
    assert!(!hub.is_live(&second));
    hub.stop_profile(&profile).await;
    let doc = snap(&owner, &first).await;
    assert!(doc["snapshot"]["text"].as_str().unwrap().contains("Week one"));
    assert!(!hub.is_live(&second) && !hub.is_live(&third));
    stop(&k).await;
}

#[tokio::test]
async fn a_picked_file_survives_both_kinds_of_cleanup() {
    let Some(k) = kernel().await else { return };
    let (base, _, _) = fixture::serve().await;
    fixture::known(&k, &base);
    let agent = testkit::agent(&k, "agent_a");
    let hub = Hub::of(&k).unwrap();
    let tab = open(&agent, &format!("{base}/upload")).await;
    assert_eq!(
        eval(
            &hub.live(&tab).unwrap(),
            r#"(() => {
        const input = document.querySelector("input[type=file]");
        const batch = new DataTransfer();
        batch.items.add(new File(["local fixture"], "example.txt"));
        input.files = batch.files;
        return input.files.length;
    })()"#
        )
        .await
        .unwrap(),
        1
    );
    k.clock().advance(16 * MINUTE);
    hub.sweep(&k, 10 * MINUTE).await;
    assert!(hub.is_live(&tab));
    assert_eq!(
        eval(&hub.live(&tab).unwrap(), r#"document.querySelector("input").files.length"#).await.unwrap(),
        1
    );
    eval(&hub.live(&tab).unwrap(), r#"document.querySelector("input").value = "";"#).await.unwrap();
    expire(&k).await;
    assert!(hub.running_profiles().is_empty());
}

#[tokio::test]
async fn an_idle_agent_page_sleeps_and_resumes_alongside_active_work() {
    let Some(k) = kernel().await else { return };
    let (base, _, _) = fixture::serve().await;
    fixture::known(&k, &base);
    let agent = testkit::agent(&k, "agent_a");
    let hub = Hub::of(&k).unwrap();
    let home = open(&agent, &format!("{base}/")).await;
    let form = open(&agent, &format!("{base}/form")).await;
    let active = open(&agent, &format!("{base}/article")).await;
    eval(&hub.live(&form).unwrap(), r#"document.querySelector("textarea").value="Unfinished";"#)
        .await
        .unwrap();
    let in_use = hub.live(&home).unwrap();
    k.clock().advance(16 * MINUTE);
    snap(&agent, &active).await;
    hub.sweep(&k, 10 * MINUTE).await;
    assert!(hub.is_live(&home));
    drop(in_use);
    hub.sweep(&k, 10 * MINUTE).await;
    assert!(!hub.is_live(&home));
    assert!(hub.is_live(&form) && hub.is_live(&active));
    let row = agent.call("browser.tab", json!({"tab":home})).await.unwrap();
    assert_eq!(row["state"], "agent");
    assert_eq!(row["live"], false);
    let doc = snap(&agent, &home).await;
    assert!(doc["snapshot"]["text"].as_str().unwrap().contains("Fixture home"));
    assert_eq!(
        eval(&hub.live(&form).unwrap(), r#"document.querySelector("textarea").value"#).await.unwrap(),
        "Unfinished"
    );
    stop(&k).await;
}

struct Chats;

#[async_trait::async_trait]
impl chausar_kernel::Module for Chats {
    fn name(&self) -> &'static str {
        "test_chats"
    }

    fn register(&self, s: &mut chausar_kernel::Setup) {
        use chausar_kernel::kernel::{BrowserChatOrigin, BrowserRunBusy};
        s.provide(std::sync::Arc::new(BrowserRunBusy(|_, _, _, agent| Ok(agent == "active_agent"))));
        s.provide(std::sync::Arc::new(BrowserChatOrigin(|_, _, _, agent| Ok(Some(format!("chat-{agent}"))))));
        s.provide(std::sync::Arc::new(chausar_kernel::kernel::BrowserAgentBusy(|_, _, agent| {
            Ok(agent == "active_agent")
        })));
    }
}

#[tokio::test]
async fn only_an_untouched_sleeping_agent_tab_expires() {
    if chausar_browser::chrome::find().is_none() {
        return;
    }
    let k = testkit::kernel(vec![
        Box::new(FilesModule::default()),
        Box::new(BrowserModule),
        Box::new(fixture::Net),
        Box::new(Chats),
    ])
    .await;
    let (base, _, _) = fixture::serve().await;
    fixture::known(&k, &base);
    let agent = testkit::agent(&k, "agent_a");
    let active = testkit::agent(&k, "active_agent");
    let owner = testkit::owner(&k);
    let hub = Hub::of(&k).unwrap();
    let url = format!("{base}/");
    let untouched = open(&agent, &url).await;
    let used_again = open(&agent, &url).await;
    let busy = open(&active, &url).await;
    let manual = open(&owner, &url).await;
    let kept = agent.call("browser.open", json!({"url":url,"keep":true})).await.unwrap();
    k.clock().advance(15 * MINUTE);
    hub.sweep(&k, 10 * MINUTE).await;
    assert!(hub.is_live(&busy));
    assert!(!hub.is_live(&untouched) && !hub.is_live(&used_again));
    k.clock().advance(44 * MINUTE);
    hub.sweep(&k, 10 * MINUTE).await;
    assert_eq!(agent.call("browser.tab", json!({"tab":untouched})).await.unwrap()["state"], "agent");
    snap(&agent, &used_again).await;
    k.clock().advance(MINUTE);
    hub.sweep(&k, 10 * MINUTE).await;
    let error = agent.call("browser.snapshot", json!({"tab":untouched})).await.unwrap_err();
    assert_eq!(error.code, Code::NotAllowedNow);
    assert!(error.message.contains("an hour"), "{error:?}");
    assert!(!hub.is_live(&untouched));
    for id in [busy.as_str(), manual.as_str(), used_again.as_str(), kept["id"].as_str().unwrap()] {
        assert_eq!(owner.call("browser.tab", json!({"tab":id})).await.unwrap()["state"], "agent");
    }
    stop(&k).await;
}

#[tokio::test]
async fn recent_tab_hints_are_owner_only_and_expire_unless_the_turn_is_active() {
    if chausar_browser::chrome::find().is_none() {
        return;
    }
    let k = testkit::kernel(vec![
        Box::new(FilesModule::default()),
        Box::new(BrowserModule),
        Box::new(fixture::Net),
        Box::new(Chats),
    ])
    .await;
    let (base, _, _) = fixture::serve().await;
    fixture::known(&k, &base);
    let agent = testkit::agent(&k, "agent_a");
    let owner = testkit::owner(&k);
    let url = format!("{base}/");
    let first = open(&agent, &url).await;
    open(&owner, &url).await;
    let op = "browser.recent_use";
    let here = json!({"conversation_id":"chat-agent_a"});
    let other = json!({"conversation_id":"another"});
    let row = owner.call(op, here.clone()).await.unwrap();
    assert_eq!(row, json!([{"tab":first,"agent_id":"agent_a","age_ms":0,"chat":"this"}]));
    assert_eq!(owner.call(op, other.clone()).await.unwrap()[0]["chat"], "other");
    assert!(owner.call(op, json!({})).await.unwrap()[0]["chat"].is_null());
    let ws = testkit::first_workspace(&k);
    for role in [Role::Member, Role::Viewer] {
        let c = k.ctx(Actor::Person { device_id: "test".into(), role }, Some(&ws));
        assert!(c.call(op, here.clone()).await.is_err());
    }
    assert!(agent.call(op, here.clone()).await.is_err());
    let busy = open(&testkit::agent(&k, "active_agent"), &url).await;
    k.clock().advance(2 * MINUTE);
    assert_eq!(
        owner.call(op, other.clone()).await.unwrap(),
        json!([{"tab":busy,"agent_id":"active_agent","age_ms":0,"chat":"other"}])
    );
    snap(&agent, &first).await;
    assert_eq!(owner.call(op, here.clone()).await.unwrap().as_array().unwrap().len(), 2);
    stop(&k).await;
    assert_eq!(owner.call(op, here).await.unwrap(), json!([]));
}
