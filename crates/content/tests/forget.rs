//! Forgetting a person in the content library. Every column of every content table is searched
//! afterwards, so a place that was missed shows up by name. An invented person only.

mod support;

use chausar_kernel::testkit::{first_workspace, owner};
use chausar_kernel::{Forget, Kernel};
use serde_json::json;
use support::*;

const NAME: &str = "Zéphyrine Ødegård";
const EMAIL: &str = "zephyrine.odegard@example.test";
const PHONE: &str = "+91 98123 45670";
const SPACED: &str = "98123 45670";
const BYSTANDER: &str = "Ann Kowalczyk, kowalczyk@example.test";
const NEEDLES: &[&str] = &[NAME, "Zéphyrine", "Ødegård", EMAIL, SPACED, "9812345670"];

/// `table.column (rows)` for every needle found in any content table, ignoring case.
fn left(k: &Kernel) -> Vec<String> {
    k.db()
        .read(|c| {
            let tables: Vec<String> = c
                .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name LIKE 'content_%'")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut hits = vec![];
            for t in tables {
                let cols: Vec<String> = c
                    .prepare(&format!("SELECT name FROM pragma_table_info('{t}')"))?
                    .query_map([], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                for col in cols {
                    let vals: Vec<Option<String>> = c
                        .prepare(&format!("SELECT CAST(\"{col}\" AS TEXT) FROM \"{t}\""))?
                        .query_map([], |r| r.get(0))?
                        .filter_map(Result::ok)
                        .collect();
                    for n in NEEDLES {
                        let n = n.to_lowercase();
                        let found = vals.iter().flatten().filter(|v| v.to_lowercase().contains(&n)).count();
                        if found > 0 {
                            hits.push(format!("{t}.{col} has \"{n}\" ({found})"));
                        }
                    }
                }
            }
            Ok(hits)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_leaves_projects_versions_captions_file_names_and_prompts() {
    let k = kernel().await;
    let c = owner(&k);
    let ws = first_workspace(&k);
    let named = format!("{NAME} front door.jpg");
    let pic = import(
        &c,
        &named,
        &photo(300, 200, 1),
        json!({"tags": [NAME], "rights": {"licence": "owned", "owner": NAME, "notes": format!("Photographed for {EMAIL}")}}),
    )
    .await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let other = import(&c, "Garden.jpg", &photo(300, 200, 2), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // A design with the address as a JSON key, saved twice so there is a version before it.
    let d = call(&c, "content.project_save", json!({"kind": "design", "title": format!("Brochure for {NAME}"), "body": {EMAIL: {"note": "send the brochure"}}})).await;
    let did = d["id"].as_str().unwrap().to_string();
    call(&c, "content.project_save", json!({"id": did, "body": {EMAIL: {"note": format!("call {PHONE}")}, "to": NAME}, "note": format!("for {NAME}")})).await;

    // A video with a title, a text clip, and captions that say their name and number aloud.
    let v = call(
        &c,
        "content.video_create",
        json!({"title": format!("Reel for {NAME}"), "asset_ids": [pic, other], "seconds_per_picture": 2.0}),
    )
    .await;
    let vid = v["id"].as_str().unwrap().to_string();
    call(&c, "content.timeline_edit", json!({"project_id": vid, "edits": [
        {"edit": "add", "track_id": "titles", "kind": "text", "clip": {"id": "t1", "text": format!("Welcome {NAME}"), "start_ms": 0, "duration_ms": 1500}}
    ]})).await;
    call(&c, "content.captions_import", json!({"project_id": vid, "text": format!("1\n00:00:00,500 --> 00:00:03,000\nThis is {NAME}, on {SPACED}\n\n2\n00:00:03,200 --> 00:00:06,000\nmail {EMAIL}\n")})).await;
    // A bystander's project must not change.
    let b = call(
        &c,
        "content.project_save",
        json!({"kind": "design", "title": BYSTANDER, "body": {"note": BYSTANDER}}),
    )
    .await;
    let bid = b["id"].as_str().unwrap().to_string();

    // What was asked of a provider, and what came of it.
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO content_generations(id,workspace_id,kind,provider,model,prompt,input,quote,state,asset_ids,by,created_at,updated_at)
                 VALUES('gen_t',?1,'image','fal','m',?2,?3,'{}','failed','[]','test',1,1)",
                [&ws, &format!("A portrait of {NAME}"), &json!({"prompt": format!("A portrait of {NAME}"), "to": EMAIL}).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(left(&k).len() >= 8, "the person is in the library before: {:?}", left(&k));

    let out = k
        .forget(
            "owner",
            &Forget {
                workspace_id: ws.clone(),
                record_id: "rec_zephyrine".into(),
                addresses: vec![EMAIL.into(), PHONE.into()],
                names: vec![NAME.into()],
                ..Default::default()
            },
        )
        .unwrap();
    assert!(!out.not_covered.iter().any(|m| m == "content"), "content has a hook: {:?}", out.not_covered);
    assert_eq!(left(&k), Vec::<String>::new());

    // The library still works, and nobody else changed.
    let still = call(&c, "content.project_get", json!({"id": vid})).await;
    assert!(still["body"].to_string().contains("[forgotten]"), "{still}");
    let by = call(&c, "content.project_get", json!({"id": bid})).await;
    assert_eq!(by["title"], BYSTANDER);
    assert_eq!(by["body"]["note"], BYSTANDER);
    call(&c, "content.asset_get", json!({"id": pic})).await;
    assert!(
        out.kept.iter().any(|x| x.what.contains("pictures")),
        "the owner is told what stays: {:?}",
        out.kept
    );
}
