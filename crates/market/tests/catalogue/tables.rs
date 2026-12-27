use super::common::{Desk, write};
use chausar_market::catalog::package;
use serde_json::{Value, json};

async fn schema(d: &Desk) {
    d.ok("objects.type_save",json!({"name":"prospect","title":"Prospect","plural":"Prospects","title_field":"name","fields":[
        {"key":"name","title":"Name","kind":"text","required":true},{"key":"reviewed","title":"Checked","kind":"boolean"},
        {"key":"step","title":"Step","kind":"select","options":["Open","Waiting"]},{"key":"note","title":"Details","kind":"text"}]})).await;
}
fn doc() -> Value {
    json!({"title":"Progress board","pages":[{"title":"People","id":"publisher_page","widgets":[
        {"id":"publisher_widget","kind":"records","title":"Prospects","query":{"records":{"type":"prospect","where":[{"field":"reviewed","op":"eq","value":false}]}},
            "options":{"columns":["reviewed","step"],"change":"reviewed"}}]}]})
}
#[tokio::test(flavor = "multi_thread")]
async fn live_tables_disclose_reads_actions_and_missing_fields_and_never_copy_rows() {
    let d = Desk::new().await;
    schema(&d).await;
    d.ok(
        "objects.create",
        json!({"type":"prospect","fields":{"name":"Private customer","reviewed":false,"note":"Secret text"}}),
    )
    .await;
    let board = d.ok("dashboards.save", doc()).await;
    let out = d.ok("market.export", json!({"kind":"dashboard","item":board["id"]})).await;
    let text = out["text"].as_str().unwrap();
    for private in [
        "Private customer",
        "Secret text",
        "publisher_page",
        "publisher_widget",
        board["id"].as_str().unwrap(),
    ] {
        assert!(!text.contains(private));
    }
    let p = package::from_file(text).unwrap();
    for op in ["objects.query", "objects.update", "objects.type_get"] {
        assert!(p.manifest.may.contains(&op.to_string()));
    }
    let other = Desk::new().await;
    let got = other.ok("market.import", json!({"text":text})).await;
    let id = got["id"].as_str().unwrap();
    let missing = other.get("dashboard", id, Some("imported")).await;
    assert_eq!(missing["needs"][0]["ready"], false, "{missing}");
    assert_ne!(missing["blocked"], json!([]));
    schema(&other).await;
    let checked = other.get("dashboard", id, Some("imported")).await;
    assert_eq!(checked["needs"][0]["ready"], true);
    assert!(checked["needs"][0]["title"].as_str().unwrap().contains("Checked"));
    let installed = other.install("dashboard", id, Some("imported"), json!({})).await;
    let title = json!({"id":installed["items"][0]["id"]});
    let board = other.ok("dashboards.get", title.clone()).await;
    let w = &board["pages"][0]["widgets"][0];
    assert_eq!(w["options"]["change"], "reviewed");
    let widget = w["id"].as_str().unwrap();
    assert_eq!(other.ok("dashboards.data", title.clone()).await[widget]["total"], 0);
    other
        .ok("objects.create", json!({"type":"prospect","fields":{"name":"Local contact","reviewed":false}}))
        .await;
    assert_eq!(other.ok("dashboards.data", title).await[widget]["total"], 1);
    // A legacy or modified file with undisclosed table powers must fail closed.
    let (src, path) = other.folder("old").await;
    let mut files = p.files;
    let mut m: Value = serde_norway::from_str(&files["package.yaml"]).unwrap();
    m["may"] = json!([]);
    files.insert("package.yaml".into(), serde_norway::to_string(&m).unwrap());
    write(&path, files, ("retail", "Retail"), "1.1.0", None);
    let hidden = other.get("dashboard", id, Some(&src)).await;
    assert!(hidden["blocked"].to_string().contains("objects.update"), "{hidden}");
}

#[tokio::test(flavor = "multi_thread")]
async fn dashboard_private_sources_and_filters_never_leave_through_download_or_community() {
    let d = Desk::new().await;
    schema(&d).await;
    for issue in ["search", "where", "link"] {
        let mut page = doc();
        let w = &mut page["pages"][0]["widgets"][0];
        match issue {
            "search" => w["query"]["records"]["search"] = json!("Private customer"),
            "where" => {
                w["query"]["records"]["where"] =
                    json!([{"field":"note","op":"eq","value":"Private customer"}])
            }
            _ => page["title"] = json!("https://private.example/account"),
        }
        let board = d.ok("dashboards.save", page).await;
        let draft =
            json!({"kind":"dashboard","item":board["id"],"version":"1.0.0","changes":"Initial release"});
        for (op, input) in [
            ("market.export", json!({"kind":"dashboard","item":board["id"]})),
            ("market.share_preview", draft.clone()),
            ("market.submit", json!({"draft":draft,"fingerprint":"previous"})),
        ] {
            let e = d.c.call(op, input).await.unwrap_err();
            assert!(e.message.contains("private links"), "{op} {e:?}");
            assert!(!e.message.contains("Private customer"));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn action_must_be_a_visible_supported_field() {
    let d = Desk::new().await;
    schema(&d).await;
    for change in [json!("name"), json!("note"), json!("hidden"), json!({"op":"objects.update"})] {
        let mut page = doc();
        page["pages"][0]["widgets"][0]["options"] = json!({"columns":["note"],"change":change});
        assert!(d.c.call("dashboards.save", page).await.is_err());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn earlier_installed_layouts_cannot_bypass_the_download_guard() {
    let d = Desk::new().await;
    for id in ["lead-sources", "cash-collection", "spending-watch"] {
        let installed = d.install("dashboard", id, None, json!({})).await;
        let download = json!({"installation":installed["installation"]});
        let original = d.ok("market.export", download.clone()).await;
        let own = d.ok("market.export", json!({"kind":"dashboard","item":installed["items"][0]["id"]})).await;
        assert!(own["text"].is_string());
        let mut files = package::from_file(original["text"].as_str().unwrap()).unwrap().files;
        let mut historical: Value = serde_json::from_str(&files["dashboard.json"]).unwrap();
        match id {
            "lead-sources" => {
                historical["pages"][0]["widgets"][0]["query"]["search"] = json!("Personal contents")
            }
            "cash-collection" => {
                historical["pages"][0]["widgets"][0]["query"] =
                    json!({"op":"dashboards.chat_data","input":{"message_id":"Personal contents"}})
            }
            _ => {
                historical["pages"][0]["widgets"][0]["options"] =
                    json!({"source":{"workspace_id":"Personal contents"}})
            }
        }
        files.insert("dashboard.json".into(), historical.to_string());
        let bytes = serde_json::to_string(&files).unwrap();
        d.c.write(|tx| {
            Ok(tx.execute(
                "UPDATE market_packages SET files=?1 WHERE id=?2",
                rusqlite::params![bytes, installed["installation"].as_str().unwrap()],
            )?)
        })
        .unwrap();
        let e = d.c.call("market.export", download).await.unwrap_err();
        assert!(e.message.contains("private links"), "{id}: {e:?}");
        assert!(!e.message.contains("Personal contents"));
    }
}
