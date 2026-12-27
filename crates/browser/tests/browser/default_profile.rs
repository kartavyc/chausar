use super::*;

#[tokio::test]
async fn agent_browser_defaults_are_scoped_and_revocation_never_switches_accounts() {
    let Some(k) = kernel().await else { return };
    let (base, _, _) = fixture::serve().await;
    fixture::known(&k, &base);
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_finch");
    let other = testkit::agent(&k, "agt_tern");
    let req = json!({"url":format!("{base}/article")});
    let initial = agent.call("browser.open", req.clone()).await.unwrap();
    let shared = &initial["profile_id"];
    assert!(shared.is_string());
    let set = |choice: &str, expected: &str| json!({"agent":"agt_finch","choice":choice,"expected":expected});
    let pick = "browser.profile_default_set";
    let get = "browser.profile_default";
    let who = json!({"agent":"agt_finch"});
    assert_eq!(owner.call(get, who.clone()).await.unwrap(), json!({"choice":"shared","available":true}));
    owner.call(pick, set("own", "shared")).await.unwrap();
    let own = agent.call("browser.open", req.clone()).await.unwrap();
    assert_ne!(&own["profile_id"], shared);
    assert_eq!(&other.call("browser.open", req.clone()).await.unwrap()["profile_id"], shared);
    let profile = owner.call("browser.profile_create", json!({"name":"Bookshop"})).await.unwrap();
    let id = profile["id"].as_str().unwrap();
    assert_eq!(owner.call(pick, set(id, "own")).await.unwrap_err().code, Code::NotAllowedNow);
    owner.call("browser.profile_agents", json!({"id":id,"agents":["agt_finch"]})).await.unwrap();
    owner.call(pick, set(id, "own")).await.unwrap();
    assert_eq!(owner.call(pick, set("shared", "own")).await.unwrap_err().code, Code::NotAllowedNow);
    let named = agent.call("browser.open", req.clone()).await.unwrap();
    assert_eq!(named["profile_id"], id);
    // Explicit selections and tabs which are already open are not redirected.
    let explicit = agent.call("browser.open", json!({"url":req["url"],"profile":shared})).await.unwrap();
    assert_eq!(&explicit["profile_id"], shared);
    let earlier = agent.call("browser.tab", json!({"tab":own["id"]})).await.unwrap();
    assert_eq!(earlier["profile_id"], own["profile_id"]);
    owner.call("browser.profile_agents", json!({"id":id,"agents":[]})).await.unwrap();
    let before = owner.call("browser.tabs", json!({})).await.unwrap();
    assert_eq!(owner.call(get, who.clone()).await.unwrap(), json!({"choice":id,"available":false}));
    assert!(agent.call("browser.open", req.clone()).await.is_err());
    let after = owner.call("browser.tabs", json!({})).await.unwrap();
    assert_eq!(before.as_array().unwrap().len(), after.as_array().unwrap().len());
    owner.call("browser.profile_forget", json!({"id":id})).await.unwrap();
    assert!(!owner.call(get, who.clone()).await.unwrap()["available"].as_bool().unwrap());
    assert!(agent.call("browser.open", req.clone()).await.is_err());
    owner.call(pick, set("shared", id)).await.unwrap();
    assert_eq!(&agent.call("browser.open", req).await.unwrap()["profile_id"], shared);
    stop(&k).await;
}
