//! No external services. Exercise the same documents, review decisions and
//! JPEG worker as a real carousel, then inspect the actual ZIP bytes.
mod support;

use chausar_content::{ContentModule, store};
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::{Code, Ctx};
use serde_json::{Value, json};
use std::io::{Cursor, Read};
use support::{call, kernel, wait_render};

const CREATE: &str = "content.carousel_create";
const PACK: &str = "content.campaign_pack";
const SIZE: &str = "instagram_portrait";
const CAPTION: &str = "बाहर मिलते हैं 🌱\nSamedi à 9 h";
const FIRST: &str = "पहाड़ियों के पीछे उगता सूरज";
const SECOND: &str = "Coquelicot rouge sur fond vert pâle";

fn request() -> Value {
    json!({
        "title":"Weekend walks", "preset":SIZE, "caption":CAPTION,
        "slides":[
            {"template":"horizon","headline":"Meet at the gate","alt":FIRST},
            {"template":"bloom","headline":"Bring a sketchbook","alt":SECOND}
        ]
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_brand_and_rejected_slides_leave_no_partial_designs_or_jobs() {
    // Leave workers asleep so even a single leaked job would remain visible.
    let k = testkit::open(testkit::temp_home(), chausar_kernel::Clock::System, vec![Box::new(ContentModule)]);
    let c = owner(&k);
    let kit = call(&c, "content.brand_save", json!({"kit":{"name":"Sunday walks"}})).await;
    let mut input = request();
    input["brand_id"] = kit["id"].clone();
    input["brand_version"] = kit["version"].clone();
    let changed = call(
        &c,
        "content.brand_save",
        json!({
            "id":kit["id"], "version":kit["version"], "kit":{"name":"Saturday walks"}
        }),
    )
    .await;
    assert_eq!(c.call(CREATE, input.clone()).await.unwrap_err().code, Code::Conflict);
    input["brand_version"] = changed["version"].clone();

    let mut bad = input.clone();
    bad["slides"][1]["template"] = json!("photo_headline");
    assert!(c.call(CREATE, bad).await.is_err());
    for count in [1, 11] {
        let mut bad = input.clone();
        bad["slides"] = Value::Array(vec![input["slides"][0].clone(); count]);
        assert!(c.call(CREATE, bad).await.is_err());
    }
    // Force a real late failure after one design and its job have been queued.
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER fail_second_slide BEFORE INSERT ON content_renders
            WHEN (SELECT count(*) FROM content_renders)=1
            BEGIN SELECT RAISE(ABORT, 'simulated second render failure'); END;",
        )?;
        Ok(())
    })
    .unwrap();
    assert!(c.call(CREATE, input.clone()).await.is_err());
    assert_eq!(call(&c, "content.projects", json!({})).await, json!([]));
    let left = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT (SELECT count(*) FROM content_project_versions)
              + (SELECT count(*) FROM content_renders)
              + (SELECT count(*) FROM jobs WHERE kind='content.render_picture')",
                [],
                |row| row.get::<_, i64>(0),
            )?)
        })
        .unwrap();
    assert_eq!(left, 0);
    c.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_second_slide")?;
        Ok(())
    })
    .unwrap();
    let made = call(&c, CREATE, input).await;
    assert_eq!(made["project"]["brand_id"], kit["id"]);
    let jobs = made["renders"].as_array().unwrap();
    assert_eq!(jobs.len(), 2);
    for job in jobs {
        assert_eq!(job["state"], "queued");
        let child = call(&c, "content.project_get", json!({"id":job["project_id"]})).await;
        assert_eq!(child["parent_id"], made["project"]["id"]);
        assert_eq!(child["brand_id"], kit["id"]);
        assert_eq!(child["kind"], "design");
    }
}

async fn bytes(c: &Ctx, id: &Value) -> Vec<u8> {
    let a = call(c, "content.asset_get", json!({"id":id})).await;
    std::fs::read(store::blob_path(&c.k, a["asset"]["sha256"].as_str().unwrap()).unwrap()).unwrap()
}

fn entry(zip: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
    bytes
}

fn approve(render: &Value) -> Value {
    json!({
        "id":render["project_id"], "action":"approve", "expected_version":render["project_version"],
        "expected_state":"draft", "expected_render_id":render["id"]
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn export_requires_all_current_proofs_and_preserves_the_reviewed_order_and_text() {
    let k = kernel().await;
    let c = owner(&k);
    let made = call(&c, CREATE, request()).await;
    let project = &made["project"];
    let id = &project["id"];
    let mut renders = Vec::new();
    for job in made["renders"].as_array().unwrap() {
        let r = wait_render(&c, job["id"].as_str().unwrap(), 120).await;
        assert_eq!(r["state"], "done", "{r}");
        assert_eq!(r["preset"], SIZE);
        renders.push(r);
    }
    let [first, second] = renders.as_slice() else { panic!("expected two renders") };
    let proofs = json!([first["id"], second["id"]]);
    let mut export = json!({"id":id,"expected_version":project["version"],"expected_render_ids":proofs});
    call(&c, "content.review", approve(first)).await;
    // Even a matching list of approved slides cannot export half a carousel.
    let partial = json!({"id":id,"expected_version":project["version"],"expected_render_ids":[first["id"]]});
    assert!(c.call(PACK, partial.clone()).await.is_err());
    let mut wrong = approve(second);
    wrong["expected_render_id"] = first["id"].clone();
    assert_eq!(c.call("content.review", wrong).await.unwrap_err().code, Code::Conflict);
    call(&c, "content.review", approve(second)).await;
    for stale in [
        partial,
        json!({"id":id,"expected_version":project["version"]}),
        json!({"id":id,"expected_render_ids":proofs}),
    ] {
        assert_eq!(c.call(PACK, stale).await.unwrap_err().code, Code::Conflict);
    }

    let original = call(&c, "content.campaign_calendar", json!({"id":id})).await;
    assert_eq!(original[0]["proofs"][SIZE]["render"]["id"], first["id"]);
    let mut duplicate = project["body"].clone();
    duplicate["pieces"][1]["projects"] = project["body"]["pieces"][0]["projects"].clone();
    assert!(
        c.call(
            "content.project_save",
            json!({
                "id":id,"version":project["version"],"body":duplicate
            })
        )
        .await
        .is_err()
    );

    // Move the slides without changing their old numbered titles or proofs.
    let mut body = project["body"].clone();
    body["pieces"].as_array_mut().unwrap().reverse();
    let moved = call(
        &c,
        "content.project_save",
        json!({
            "id":id,"body":body,"version":project["version"]
        }),
    )
    .await;
    assert_eq!(c.call(PACK, export.clone()).await.unwrap_err().code, Code::Conflict);
    export["expected_version"] = moved["version"].clone();
    let calendar = call(&c, "content.campaign_calendar", json!({"id":id})).await;
    for (row, render) in [second, first].into_iter().enumerate() {
        assert_eq!(calendar[row]["proofs"][SIZE]["render"]["id"], render["id"]);
    }

    let pack = call(&c, PACK, export.clone()).await;
    assert_eq!(pack["included"], json!(["01.jpg", "02.jpg"]));
    assert_eq!(pack["skipped"], json!([]));
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes(&c, &pack["asset"]["id"]).await)).unwrap();
    for (name, render) in [("01.jpg", second), ("02.jpg", first)] {
        let actual = entry(&mut zip, name);
        assert!(actual == bytes(&c, &render["asset_id"]).await, "wrong proof for {name}");
        assert_eq!(image::guess_format(&actual).unwrap(), image::ImageFormat::Jpeg);
        let image = image::load_from_memory(&actual).unwrap();
        assert_eq!((image.width(), image.height()), (1080, 1350));
    }
    assert_eq!(entry(&mut zip, "caption.txt"), CAPTION.as_bytes());
    let descriptions = String::from_utf8(entry(&mut zip, "alt-text.txt")).unwrap();
    assert_eq!(descriptions.trim(), format!("01.jpg\n{SECOND}\n\n02.jpg\n{FIRST}"));

    // A mismatched file must not be packed even when the render IDs match.
    let asset = second["asset_id"].as_str().unwrap();
    c.write(|tx| {
        tx.execute("UPDATE content_assets SET width=540 WHERE id=?", [asset])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(c.call(PACK, export.clone()).await.unwrap_err().code, Code::Conflict);
    c.write(|tx| {
        tx.execute("UPDATE content_assets SET width=1080 WHERE id=?", [asset])?;
        Ok(())
    })
    .unwrap();

    let child = call(&c, "content.project_get", json!({"id":first["project_id"]})).await;
    let mut design = child["body"].clone();
    design["slots"]["headline"] = json!("Meet at the bridge");
    let edited = call(
        &c,
        "content.project_save",
        json!({
            "id":child["id"],"version":child["version"],"body":design
        }),
    )
    .await;
    assert_eq!(edited["state"], "draft");
    assert_eq!(c.call("content.review", approve(first)).await.unwrap_err().code, Code::Conflict);
    assert_eq!(c.call(PACK, export).await.unwrap_err().code, Code::Conflict);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refresh_needs_a_new_review_even_when_only_the_brand_changed() {
    let k = kernel().await;
    let c = owner(&k);
    let kit = |hex: &str| json!({"name":"Walks","colours":[{"name":"Main","role":"primary","hex":hex}]});
    let brand = call(&c, "content.brand_save", json!({"kit":kit("#117751")})).await;
    let mut input = request();
    input["slides"][0]["template"] = json!("announcement");
    input["brand_id"] = brand["id"].clone();
    input["brand_version"] = brand["version"].clone();
    let made = call(&c, CREATE, input).await;
    let project = &made["project"];
    let id = &project["id"];
    let slide = &project["body"]["pieces"][0]["id"];
    let first = wait_render(&c, made["renders"][0]["id"].as_str().unwrap(), 120).await;
    let second = wait_render(&c, made["renders"][1]["id"].as_str().unwrap(), 120).await;
    let generic =
        json!({"id":first["project_id"],"action":"approve","expected_state":"draft","expected_version":1});
    assert_eq!(c.call("content.review", generic.clone()).await.unwrap_err().code, Code::Conflict);
    let square = call(
        &c,
        "content.render",
        json!({
            "project_id":first["project_id"],"format":"jpeg","preset":"instagram_square"
        }),
    )
    .await;
    assert_eq!(c.call("content.review", approve(&square)).await.unwrap_err().code, Code::Conflict);
    for proof in [&first, &second] {
        call(&c, "content.review", approve(proof)).await;
    }
    // An older project-level approval is insufficient even when every
    // declared version and render ID still matches.
    c.write(|tx| {
        tx.execute(
            "UPDATE content_renders SET info=json_remove(info,'$.carousel_review') WHERE id=?",
            [first["id"].as_str().unwrap()],
        )?;
        Ok(())
    })
    .unwrap();
    let calendar = call(&c, "content.campaign_calendar", json!({"id":id})).await;
    assert!(calendar[0]["proofs"][SIZE].is_null());
    assert!(calendar[0]["states"][SIZE].is_null());
    let old = json!({"id":id,"expected_version":project["version"],"expected_render_ids":[first["id"],second["id"]]});
    assert_eq!(c.call(PACK, old).await.unwrap_err().code, Code::Conflict);

    call(
        &c,
        "content.brand_save",
        json!({
            "id":brand["id"],"version":brand["version"],"kit":kit("#A05141")
        }),
    )
    .await;
    let refresh = call(&c, "content.campaign_produce", json!({"project_id":id,"piece_ids":[slide]})).await;
    let fresh = wait_render(&c, refresh["renders"][0]["id"].as_str().unwrap(), 120).await;
    assert_eq!(fresh["state"], "done", "{fresh}");
    assert_ne!(fresh["asset_id"], first["asset_id"]);
    assert_eq!(fresh["project_version"], first["project_version"]);
    let calendar = call(&c, "content.campaign_calendar", json!({"id":id})).await;
    assert_eq!(calendar[0]["proofs"][SIZE]["state"], "draft");
    assert_eq!(calendar[1]["proofs"][SIZE]["state"], "approved");
    let export = json!({"id":id,"expected_version":refresh["project"]["version"],"expected_render_ids":[fresh["id"],second["id"]]});
    assert_eq!(c.call(PACK, export.clone()).await.unwrap_err().code, Code::Conflict);
    for stale in [generic, approve(&first)] {
        assert_eq!(c.call("content.review", stale).await.unwrap_err().code, Code::Conflict);
    }
    call(&c, "content.review", approve(&fresh)).await;
    let pack = call(&c, PACK, export.clone()).await;
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes(&c, &pack["asset"]["id"]).await)).unwrap();
    assert!(entry(&mut zip, "01.jpg") == bytes(&c, &fresh["asset_id"]).await);

    // A separate export is harmless unless it replaces the reviewed proof.
    let render = |format: &str| json!({"project_id":first["project_id"],"format":format,"preset":SIZE});
    call(&c, "content.render", render("png")).await;
    call(&c, PACK, export.clone()).await;
    let latest = call(&c, "content.render", render("jpeg")).await;
    let mut attempted = export;
    attempted["expected_render_ids"][0] = latest["id"].clone();
    let calendar = call(&c, "content.campaign_calendar", json!({"id":id})).await;
    assert_eq!(calendar[0]["proofs"][SIZE]["state"], "draft");
    assert_eq!(c.call(PACK, attempted).await.unwrap_err().code, Code::Conflict);
    k.shutdown().await;
}
