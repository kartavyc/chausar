use super::*;

const COPY: &str = "pageapp_00000000000000000000000000000001";

async fn review(c: &Ctx, target: &Value) -> chausar_kernel::Result<Value> {
    c.call("dashboards.desktop_page", json!({"target": target, "render":false, "review_launcher":COPY})).await
}

async fn edit(c: &Ctx, installed: &Value) -> Value {
    let board = c.call("dashboards.get", json!({"id":installed["id"]})).await.unwrap();
    let mut pages = board["pages"].clone();
    pages[0]["title"] = json!("New <b>title</b>");
    let saved = c
        .call(
            "dashboards.save",
            json!({
                "id":board["id"], "version":board["version"], "title":"After", "pages":pages,
            }),
        )
        .await
        .unwrap();
    json!({"id":saved["id"],"page":"first","version":saved["version"]})
}

#[tokio::test]
async fn only_an_owned_continuous_page_keeps_access_and_the_review_never_runs_it() {
    let (k, c, mut old) = start().await;
    host_login(&k, "owner", "first");
    grant(&c, &mut old).await;
    install_question_grant(&c, &old);
    let next = edit(&c, &old).await;
    assert!(view(&c, &old, true).await.is_err());
    let check = review(&c, &next).await.unwrap();
    assert!(check.get("html").is_none() && check.get("launcher").is_none());
    assert_eq!(check["title"], "New <b>title</b>");
    assert_eq!(check["upgrade"]["from"], 1);
    assert_eq!(check["upgrade"]["keep_ask"], true);
    assert_eq!(check["upgrade"]["keep_notify"], false);
    assert_eq!(check["ask_available"], true);
    let again = review(&c, &next).await.unwrap();
    assert_eq!(check["upgrade"]["seen"], again["upgrade"]["seen"]);
    assert_ne!(check["upgrade"]["revision"], again["upgrade"]["revision"]);
    assert!(
        c.call("dashboards.desktop_page", json!({"target":next,"render":true,"review_launcher":COPY}))
            .await
            .is_err()
    );
    let mut other = next.clone();
    other["page"] = json!("second");
    assert!(review(&c, &other).await.is_err());
    for caller in [
        agent(&k, "sample"),
        c.clone().with_local_script(),
        c.clone().with_paired(true),
        c.clone().with_remote_origin(true),
    ] {
        assert!(review(&caller, &next).await.is_err());
    }
    let file = k.home().dir("desktop-pages").unwrap().join(format!("{COPY}.json"));
    let mut stored: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(stored["scope"], old["scope"]);
    stored["approved"] = json!(["notify"]);
    std::fs::write(&file, stored.to_string()).unwrap();
    let changed = review(&c, &next).await.unwrap();
    assert_ne!(changed["upgrade"]["seen"], check["upgrade"]["seen"]);
    assert_eq!(changed["upgrade"]["keep_notify"], true);
    assert_eq!(changed["upgrade"]["keep_ask"], false);
    host_login(&k, "owner", "second");
    let signed_in = review(&c, &next).await.unwrap();
    assert_ne!(signed_in["upgrade"]["seen"], changed["upgrade"]["seen"]);
    assert_eq!(signed_in["upgrade"]["keep_notify"], false);
    host_login(&k, "another", "third");
    assert!(review(&c, &next).await.is_err());
    host_login(&k, "owner", "fourth");
    let last = edit(&c, &next).await;
    assert!(review(&c, &next).await.is_err());
    std::fs::remove_file(file).unwrap();
    assert!(review(&c, &last).await.is_err());
    assert!(c.read(|db| base::setting(db, "desktop_test_question")).unwrap().is_none());
}

#[tokio::test]
async fn a_changed_audience_or_withdrawn_seat_invalidates_a_review() {
    let (k, c, mut old) = authored(true).await;
    grant(&c, &mut old).await;
    install_question_grant(&c, &old);
    let next = edit(&c, &old).await;
    let first = review(&c, &next).await.unwrap();
    assert_eq!(first["audience"], json!({"group":true,"chat":"Paper","agent":"Ira"}));
    assert_eq!(first["upgrade"]["keep_ask"], true);
    k.db()
        .write(|tx| {
            Ok(tx.execute("UPDATE conversations SET channel_revision='next' WHERE id='cnv_room'", [])?)
        })
        .unwrap();
    let changed = review(&c, &next).await.unwrap();
    assert_eq!(changed["upgrade"]["keep_ask"], false);
    assert_ne!(changed["upgrade"]["seen"], first["upgrade"]["seen"]);
    k.db().write(|tx| Ok(tx.execute("DELETE FROM conversation_agents", [])?)).unwrap();
    let unavailable = review(&c, &next).await.unwrap();
    assert_eq!(unavailable["ask_available"], false);
    assert_eq!(unavailable["upgrade"]["keep_ask"], false);
    assert_ne!(changed["upgrade"]["seen"], unavailable["upgrade"]["seen"]);
    assert!(unavailable.get("audience").is_none());
}
