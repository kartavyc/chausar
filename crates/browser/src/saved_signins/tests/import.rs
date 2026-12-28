use super::*;

const PREPARE: &str = "browser.saved_signins_prepare_import";
const IMPORT: &str = "browser.saved_signins_import";

async fn selection(host: &Ctx, profile: &str, file: &str) -> Value {
    let ticket = invoke(host, PREPARE, json!({"profile":profile})).await;
    assert_eq!(ticket["ticket"].as_str().unwrap().len(), 32);
    json!({"profile":profile, "ticket":ticket["ticket"], "csv":file})
}

#[tokio::test]
async fn file_selection_is_single_use_and_bound_to_the_original_unlock_and_profile() {
    let f = Fixture::new();
    let k = f.open(Autonomy::Autonomous);
    let ws = testkit::first_workspace(&k);
    let host = testkit::owner(&k);
    for name in [PROFILE, OTHER] {
        profile(&k, &ws, name, "named");
        let p = json!({"profile":name});
        refuted(&host, PREPARE, p.clone(), Code::NotAllowedNow).await;
        invoke(&host, UNLOCK, p).await;
    }
    let csv = format!("username,password,url\n{USERNAME},{PASSWORD},{SITE}/login");
    let old = selection(&host, PROFILE, &csv).await;
    let selected = selection(&host, PROFILE, &csv).await;
    refuted(&host, IMPORT, old, Code::NotAllowedNow).await;
    let mut moved = selected.clone();
    moved["profile"] = json!(OTHER);
    refuted(&host, IMPORT, moved, Code::NotAllowedNow).await;
    let p = json!({"profile":PROFILE});
    invoke(&host, LOCK, p.clone()).await;
    invoke(&host, UNLOCK, p.clone()).await;
    refuted(&host, IMPORT, selected, Code::NotAllowedNow).await;
    assert_eq!(invoke(&host, LIST, p).await["entries"], json!([]));
    let selected = selection(&host, PROFILE, &csv).await;
    assert_eq!(invoke(&host, IMPORT, selected.clone()).await["imported"], 1);
    refuted(&host, IMPORT, selected, Code::NotAllowedNow).await;
    assert_eq!(invoke(&host, LIST, json!({"profile":OTHER})).await["entries"], json!([]));
    k.shutdown().await;
}

#[tokio::test]
async fn import_returns_only_counts_and_preserves_existing_and_ambiguous_sites() {
    let f = Fixture::new();
    let k = f.open(Autonomy::Autonomous);
    let ws = testkit::first_workspace(&k);
    profile(&k, &ws, PROFILE, "named");
    let host = testkit::owner(&k);
    let p = json!({"profile":PROFILE});
    invoke(&host, UNLOCK, p.clone()).await;
    let before = invoke(&host, CREATE, entry(PROFILE, SITE)).await;
    let csv = format!(
        "url,username,password\n{SITE}/login,x,y\nhttps://A.test,x,y\nhttps://a.test:443/z,b,c\nhttp://a.test,x,y\nhttps://b.test,,x\nhttps://a.test:9443/login,{USERNAME},{PASSWORD}"
    );
    let selected = selection(&host, PROFILE, &csv).await;
    assert_eq!(
        invoke(&host, IMPORT, selected).await,
        json!({"imported":1, "existing":1, "duplicate":2, "invalid":2, "full":0})
    );
    let list = invoke(&host, LIST, p.clone()).await;
    let rows = list["entries"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.contains(&before));
    assert!(rows.iter().any(|v| v["origin"] == "https://a.test:9443"));
    let broken = format!("url,username,password\nhttps://new.test,{USERNAME},{PASSWORD}\nx,y");
    let bad = selection(&host, PROFILE, &broken).await;
    refuted(&host, IMPORT, bad, Code::InvalidInput).await;
    f.sealing.refuse_credentials.store(true, Ordering::Relaxed);
    let error =
        selection(&host, PROFILE, &format!("url,username,password\nhttps://new.test,{USERNAME},{PASSWORD}"))
            .await;
    refuted(&host, IMPORT, error, Code::Unavailable).await;
    assert_eq!(invoke(&host, LIST, p).await, list);
    assert_eq!(f.sealing.credential_opens.load(Ordering::Relaxed), 0);
    k.shutdown().await;
}
