mod support;
use chausar_kernel::{Actor, Code, testkit::owner};
use serde_json::json;
use support::*;

#[tokio::test]
async fn exact_marks_only_on_the_chosen_version_and_export_has_no_notes() {
    let k = kernel().await;
    let c = owner(&k);
    let bytes = photo(400, 300, 14);
    let asset =
        import(&c, "Studio.jpg", &bytes, json!({})).await["asset"]["id"].as_str().unwrap().to_string();
    let opened = call(&c, "content.image_edit", json!({"asset_id":asset,"ops":[]})).await;
    let id = &opened["project"]["id"];
    let marks = json!([
      {"kind":"arrow","from":[0.2,0.6],"to":[0.4,0.45]},
      {"kind":"box","from":[0.6,0.1],"to":[0.9,0.38]},
      {"kind":"pin","from":[0.75,0.65],"to":[0.75,0.65],"note":"keep this note out of the PNG"},
      {"kind":"highlight","from":[0.7,0.8],"to":[0.92,0.9]},
      {"kind":"cover","from":[0.401,0.303],"to":[0.101,0.101]}
    ]);
    let draft = json!({"id":id,"version":1,"marks":marks});
    let other = k.ctx(Actor::Owner, Some("not-this-workspace"));
    assert!(other.call("content.picture_preview", draft.clone()).await.is_err());
    let preview = call(&c, "content.picture_preview", draft.clone()).await;
    assert_eq!(call(&c, "content.project_get", json!({"id":id})).await["version"], 1);
    assert_eq!(call(&c, "content.renders", json!({"id":id})).await, json!([]));
    let input = json!({"asset_id":asset,"project_id":id,"version":1,"ops":[{"op":"markup","marks":marks}],"export":"png"});
    let saved = call(&c, "content.image_edit", input.clone()).await;
    assert_eq!(saved["project"]["version"], 2);
    assert_eq!(saved["project"]["body"]["steps"][0]["marks"][2]["note"], "keep this note out of the PNG");
    assert_eq!(c.call("content.image_edit", input).await.unwrap_err().code, Code::Conflict);
    assert_eq!(c.call("content.picture_preview", draft).await.unwrap_err().code, Code::Conflict);
    let (_, result) = chausar_content::assets::bytes(&c, saved["asset"]["id"].as_str().unwrap()).unwrap();
    assert_eq!(result, b64d(preview["png_base64"].as_str().unwrap()));
    assert!(!String::from_utf8_lossy(&result).contains("keep this note"));
    let pixels = image::load_from_memory(&result).unwrap().into_rgba8();
    for (x, y) in [(40, 30), (160, 90), (105, 72)] {
        assert_eq!(pixels.get_pixel(x, y).0, [20, 22, 26, 255]);
    }
    assert_ne!(pixels.get_pixel(39, 30).0, [20, 22, 26, 255]);
    assert_eq!(bytes, chausar_content::assets::bytes(&c, &asset).unwrap().1);
    let underlying = call(&c, "content.picture_preview", json!({"id":id,"version":2,"marks":[]})).await;
    let raw = image::load_from_memory(&b64d(underlying["png_base64"].as_str().unwrap())).unwrap();
    assert_eq!(raw.into_rgba8(), image::load_from_memory(&bytes).unwrap().into_rgba8());
}

#[test]
fn malformed_marks_are_rejected_before_saving() {
    let good = json!({"kind":"pin","from":[0.4,0.5],"to":[0.4,0.5]});
    for marks in [
        json!([{"kind":"box","from":[0.4,0.5],"to":[0.4,0.9]}]),
        json!([{"kind":"cover","from":[-0.1,0.1],"to":[0.8,0.9]}]),
        json!([{"kind":"cover","from":[0.1,0.1],"to":[0.8,0.9],"opacity":0.2}]),
        json!([{"kind":"pin","from":[0.4,0.5],"to":[0.4,0.5],"note":"x".repeat(241)}]),
        json!(vec![good; 33]),
    ] {
        assert!(
            chausar_content::image::Doc::parse(&json!({"steps":[{"op":"markup","marks":marks}]})).is_err()
        );
    }
}
