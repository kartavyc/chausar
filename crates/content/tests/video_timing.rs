mod support;

use chausar_kernel::{Code, Ctx, testkit::owner};
use serde_json::{Value, json};
use support::*;

async fn film(c: &Ctx) -> Value {
    let source = import(c, "Source.jpg", &photo(240, 160, 8), json!({})).await;
    let source = &source["asset"]["id"];
    call(
        c,
        "content.project_save",
        json!({
            "title":"Samples","kind":"video","body":{
                "tracks":[{"id":"main","kind":"video","clips":[
                    {"id":"late","asset_id":source,"in_ms":45000,"out_ms":47000,"start_ms":0},
                    {"id":"early","asset_id":source,"in_ms":2000,"out_ms":4000,"start_ms":2000}
                ]}],
                "captions":{"language":"hi","burn_in":false,"style":{"look":"boxed"},"cues":[
                    {"start_ms":0,"end_ms":1000,"text":"Before"},
                    {"start_ms":1000,"end_ms":2000,"text":"Middle"},
                    {"start_ms":2000,"end_ms":4000,"text":"पहला दृश्य"}
                ]}
            }
        }),
    )
    .await
}
fn plan(project: &Value, edit: Value) -> Value {
    json!({"project_id":project["id"],"version":project["version"],"caption_track":"main","edits":[edit]})
}

#[tokio::test]
async fn linked_removal_is_reviewed_in_source_order_and_is_one_version() {
    let k = kernel().await;
    let c = owner(&k);
    let p = film(&c).await;
    let mut input = plan(&p, json!({"edit":"delete","clip_id":"late","ripple":true}));
    assert!(c.call("content.timeline_edit", input.clone()).await.is_err());
    let review = call(&c, "content.timeline_preview", input.clone()).await;
    assert_eq!(review["changes"].as_array().unwrap().len(), 3);
    assert_eq!(review["changes"][0]["after"], Value::Null);
    assert_eq!(review["changes"][2]["after"], json!({"start_ms":0,"end_ms":2000,"text":"पहला दृश्य"}));
    assert_eq!(call(&c, "content.project_get", json!({"id":p["id"]})).await, p);
    input["expected_review"] = review["review"].clone();
    let mut changed = input.clone();
    changed["edits"][0]["clip_id"] = json!("early");
    assert_eq!(c.call("content.timeline_edit", changed).await.unwrap_err().code, Code::Conflict);
    let saved = call(&c, "content.timeline_edit", input.clone()).await;
    assert_eq!(saved["version"], 2);
    assert_eq!(saved["body"]["tracks"][0]["clips"][0]["in_ms"], 2000);
    let caps = &saved["body"]["captions"];
    assert_eq!(caps["cues"], json!([review["changes"][2]["after"]]));
    assert_eq!(caps["style"]["look"], "boxed");
    assert_eq!(caps["burn_in"], false);
    assert_eq!(caps["language"], "hi");
    assert_eq!(c.call("content.timeline_edit", input).await.unwrap_err().code, Code::Conflict);
    let restored =
        call(&c, "content.project_restore", json!({"id":p["id"],"version":1,"expected_version":2})).await;
    assert_eq!(restored["body"], p["body"]);
}
#[tokio::test]
async fn speed_and_trim_follow_source_offsets_but_never_guess_partial_words() {
    let k = kernel().await;
    let c = owner(&k);
    let p = film(&c).await;
    let read = |edit| plan(&p, edit);
    for edit in [
        json!({"edit":"trim","clip_id":"late","out_ms":46500}),
        json!({"edit":"move","clip_id":"late","start_ms":1000}),
        json!({"edit":"speed","speed":1.5,"clip_id":"absent"}),
    ] {
        assert!(c.call("content.timeline_preview", read(edit)).await.is_err());
    }
    let trim =
        call(&c, "content.timeline_preview", read(json!({"edit":"trim","clip_id":"late","in_ms":46000})))
            .await;
    assert_eq!(trim["changes"][0]["after"], Value::Null);
    assert_eq!(trim["changes"][1]["after"]["start_ms"], 0);
    let mut speed = read(json!({"edit":"speed","clip_id":"late","speed":2.0}));
    let view = call(&c, "content.timeline_preview", speed.clone()).await;
    assert_eq!(view["changes"][0]["after"]["end_ms"], 500);
    assert_eq!(view["changes"][2]["after"]["start_ms"], 1000);
    speed["expected_review"] = view["review"].clone();
    call(&c, "content.timeline_edit", speed).await;
    let file = call(
        &c,
        "content.captions_export",
        json!({"project_id":p["id"],"expected_version":2,"format":"srt"}),
    )
    .await;
    assert!(file["text"].as_str().unwrap().contains("00:00:01,000 --> 00:00:03,000\nपहला दृश्य"));
}

#[tokio::test]
async fn another_save_invalidates_timing_review_and_stale_caption_requests() {
    let k = kernel().await;
    let c = owner(&k);
    let p = film(&c).await;
    let id = &p["id"];
    let mut input = plan(&p, json!({"edit":"delete","clip_id":"late","ripple":true}));
    input["expected_review"] = call(&c, "content.timeline_preview", input.clone()).await["review"].clone();
    let before = json!({"project_id":id,"expected_version":1,"text":"1\n00:00:00,000 --> 00:00:01,000\nReplacement\n"});
    let saved = call(&c, "content.captions_import", before.clone()).await;
    for (op, args) in [
        ("content.captions_import", before),
        ("content.captions_export", json!({"project_id":id,"expected_version":1,"format":"srt"})),
        ("content.timeline_preview", input.clone()),
        ("content.timeline_edit", input),
        ("content.timeline_edit", json!({"project_id":id,"version":3,"edits":[]})),
    ] {
        assert_eq!(c.call(op, args).await.unwrap_err().code, Code::Conflict, "{op}");
    }
    assert_eq!(call(&c, "content.project_get", json!({"id":id})).await, saved);
    assert_eq!(call(&c, "content.assets", json!({"kind":"document"})).await["total"], 0);
    // Legacy edits leave independent caption timings alone.
    let cut = call(
        &c,
        "content.timeline_edit",
        json!({"project_id":id,"edits":[{"edit":"delete","clip_id":"late","ripple":true}]}),
    )
    .await;
    assert_eq!(cut["body"]["captions"], saved["body"]["captions"]);
}

#[tokio::test]
async fn a_split_inside_an_untouched_caption_does_not_block_an_edit_elsewhere() {
    let k = kernel().await;
    let c = owner(&k);
    let p = film(&c).await;
    let split = call(
        &c,
        "content.timeline_edit",
        json!({
            "project_id":p["id"],"version":1,
            "edits":[{"edit":"split","clip_id":"late","at_ms":500}]
        }),
    )
    .await;
    let cut = |id| plan(&split, json!({"edit":"delete","clip_id":id,"ripple":true}));
    for id in ["late", "late-b"] {
        assert!(c.call("content.timeline_preview", cut(id)).await.is_err());
    }
    let mut later = cut("early");
    let preview = call(&c, "content.timeline_preview", later.clone()).await;
    assert_eq!(preview["changes"].as_array().unwrap().len(), 1);
    assert_eq!(preview["changes"][0]["line"], 3);
    later["expected_review"] = preview["review"].clone();
    let saved = call(&c, "content.timeline_edit", later).await;
    assert_eq!(
        saved["body"]["captions"]["cues"],
        json!([p["body"]["captions"]["cues"][0], p["body"]["captions"]["cues"][1]])
    );
}

#[tokio::test]
async fn a_long_cut_moves_every_line_once_and_checks_the_last_one() {
    let k = kernel().await;
    let c = owner(&k);
    let a = import(&c, "Still.jpg", &photo(100, 60, 2), json!({})).await;
    let clips = (0..240)
        .map(|n| {
            json!({
                "id":format!("shot-{n}"),"asset_id":a["asset"]["id"],
                "duration_ms":25_000, "start_ms":n*25_000
            })
        })
        .collect::<Vec<_>>();
    let cues = (0..6000)
        .map(|n| {
            json!({
                "start_ms":n*1000,"end_ms":n*1000+900,"text":format!("Line {n}")
            })
        })
        .collect::<Vec<_>>();
    let p = call(
        &c,
        "content.project_save",
        json!({
            "title":"Long session","kind":"video","body":{
                "tracks":[{"id":"main","kind":"video","clips":clips}],
                "captions":{"cues":cues}
            }
        }),
    )
    .await;
    let mut input = plan(&p, json!({"edit":"delete","clip_id":"shot-0","ripple":true}));
    let view = call(&c, "content.timeline_preview", input.clone()).await;
    let changes = view["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 6000);
    assert!(changes.iter().take(25).all(|r| r["after"].is_null()));
    input["expected_review"] = view["review"].clone();
    let saved = call(&c, "content.timeline_edit", input).await;
    let captions = saved["body"]["captions"]["cues"].as_array().unwrap();
    assert_eq!(captions.len(), 5975);
    assert_eq!(captions[0], json!({"start_ms":0,"end_ms":900,"text":"Line 25"}));
    assert_eq!(captions[5974], json!({"start_ms":5_974_000,"end_ms":5_974_900,"text":"Line 5999"}));
}

#[tokio::test]
async fn caption_export_does_not_offer_an_archived_copy_as_a_new_file() {
    let k = kernel().await;
    let c = owner(&k);
    let p = film(&c).await;
    let args = json!({"project_id":p["id"],"expected_version":1,"format":"vtt"});
    let file = call(&c, "content.captions_export", args.clone()).await;
    assert_eq!(call(&c, "content.captions_export", args.clone()).await["asset"]["id"], file["asset"]["id"]);
    call(&c, "content.asset_archive", json!({"id":file["asset"]["id"]})).await;
    assert_eq!(c.call("content.captions_export", args).await.unwrap_err().code, Code::Conflict);
}
