use super::*;
use chausar_browser::{hub::Hub, page::eval};
use chausar_kernel::MINUTE;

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
    let article = open(&agent, &format!("{base}/article")).await;
    let form = open(&agent, &format!("{base}/form")).await;
    let active = open(&agent, &format!("{base}/")).await;
    eval(&hub.live(&form).unwrap(), r#"document.querySelector("textarea").value="Unfinished";"#)
        .await
        .unwrap();
    let in_use = hub.live(&article).unwrap();
    k.clock().advance(16 * MINUTE);
    snap(&agent, &active).await;
    hub.sweep(&k, 10 * MINUTE).await;
    assert!(hub.is_live(&article));
    drop(in_use);
    hub.sweep(&k, 10 * MINUTE).await;
    assert!(!hub.is_live(&article));
    assert!(hub.is_live(&form) && hub.is_live(&active));
    let row = agent.call("browser.tab", json!({"tab":article})).await.unwrap();
    assert_eq!(row["state"], "agent");
    assert_eq!(row["live"], false);
    let doc = snap(&agent, &article).await;
    assert!(doc["snapshot"]["text"].as_str().unwrap().contains("Week one"));
    assert_eq!(
        eval(&hub.live(&form).unwrap(), r#"document.querySelector("textarea").value"#).await.unwrap(),
        "Unfinished"
    );
    stop(&k).await;
}
