//! Report sources stay out of listings and ordinary edits. Only the server-rendered
//! static page, with exactly the reviewed revision, can enter exported HTML.
use chausar_dashboards::Dashboards;
use chausar_kernel::{
    Code, Ctx, Kernel,
    testkit::{self, agent, owner},
};
use serde_json::{Value, json};

async fn ok(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}
async fn start() -> (Kernel, Ctx, Value) {
    let k = testkit::kernel(vec![Box::new(Dashboards)]).await;
    let c = owner(&k);
    let board = ok(
        &c,
        "dashboards.save",
        json!({"title":"Weekly results","pages":[{"title":"Summary","widgets":[
            {"title":"Latest","kind":"text","options":{"text":"Monday"}}
        ]}]}),
    )
    .await;
    (k, c, board["id"].clone())
}
fn add(id: &Value) -> Value {
    json!({"id":id,"version":1,"title":"Findings","format":"markdown","body":"## What changed\n\nA purple sample."})
}

#[tokio::test]
async fn only_the_owner_and_the_writer_can_edit_with_the_version_they_saw() {
    let (k, c, id) = start().await;
    let a = agent(&k, "one");
    let b = agent(&k, "two");
    let saved = ok(&a, "dashboards.report_save", add(&id)).await;
    let page = &saved["pages"][1];
    let w = &page["widgets"][0];
    assert_eq!(w["options"]["author"], "agent:one");
    let data = ok(&c, "dashboards.data", json!({"id":id,"page":page["id"]})).await;
    let result = &data[w["id"].as_str().unwrap()];
    assert_eq!(result["version"], 2);
    assert!(result["html"].as_str().unwrap().contains("A purple sample."));
    let edit = json!({"id":id,"page":page["id"],"version":2,"title":"New results","format":"html","body":"<p>Checked</p>"});
    let del = json!({"id":id,"version":2,"page":page["id"]});
    assert!(b.call("dashboards.report_save", edit.clone()).await.is_err());
    assert!(b.call("dashboards.report_remove", del.clone()).await.is_err());
    ok(&c, "dashboards.hold", json!({"id":id,"take":true})).await;
    assert_eq!(a.call("dashboards.report_save", edit.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    let revised = ok(&c, "dashboards.report_save", edit.clone()).await;
    assert_eq!(revised["pages"][1]["widgets"][0]["id"], w["id"]);
    assert_eq!(revised["pages"][1]["widgets"][0]["options"]["author"], "agent:one");
    assert_eq!(c.call("dashboards.report_save", edit).await.unwrap_err().code, Code::Conflict);
    assert!(c.call("dashboards.report_remove", del).await.is_err());
    let removed = ok(&c, "dashboards.report_remove", json!({"id":id,"version":3,"page":page["id"]})).await;
    assert_eq!(removed["version"], 4);
    assert_eq!(removed["pages"].as_array().unwrap().len(), 1);
    assert!(b.call("dashboards.restore", json!({"id":id,"version":2})).await.is_err());
    let recovered = ok(&c, "dashboards.restore", json!({"id":id,"version":2,"current":4})).await;
    assert_eq!(recovered["pages"][1], *page);
}

#[tokio::test]
async fn layout_changes_do_not_copy_rewrite_or_erase_sources() {
    let (k, c, id) = start().await;
    let a = agent(&k, "one");
    let saved = ok(&c, "dashboards.report_save", add(&id)).await;
    let list = ok(&c, "dashboards.list", json!({})).await;
    assert!(list[0]["pages"][1]["widgets"][0]["options"].get("body").is_none());
    assert!(!list.to_string().contains("purple sample"));
    let general = json!({"id":id,"version":2,"title":"Renamed","pages":list[0]["pages"]});
    let updated = ok(&c, "dashboards.save", general).await;
    assert_eq!(saved["pages"], updated["pages"]);
    assert!(a.call("dashboards.archive", json!({"id":id})).await.is_err());
    for key in ["format", "body", "author"] {
        let mut pages = updated["pages"].clone();
        pages[1]["widgets"][0]["options"][key] = json!("changed");
        assert!(
            c.call("dashboards.save", json!({"id":id,"version":3,"title":"Replace","pages":pages}))
                .await
                .is_err()
        );
    }
    assert!(
        c.call("dashboards.save", json!({"id":id,"title":"Old client","pages":[{"title":"Another"}]}))
            .await
            .is_err()
    );
    assert!(c.call("dashboards.save", json!({"title":"Copy","pages":updated["pages"]})).await.is_err());
    assert!(a.call("dashboards.restore", json!({"id":id,"version":1})).await.is_err());
    assert!(c.call("dashboards.restore", json!({"id":id,"version":1,"current":2})).await.is_err());
    assert_eq!(ok(&c, "dashboards.get", json!({"id":id})).await["version"], 3);
    let prior = ok(&c, "dashboards.restore", json!({"id":id,"version":1,"current":3})).await;
    assert_eq!(prior["pages"].as_array().unwrap().len(), 1);
    assert!(a.call("dashboards.restore", json!({"id":id,"version":2})).await.is_err());
    let back = ok(&c, "dashboards.restore", json!({"id":id,"version":2,"current":4})).await;
    assert_eq!(saved["pages"], back["pages"]);
    assert_eq!(back["version"], 5);
}

#[tokio::test]
async fn preview_does_not_save_and_export_rebuilds_inert_markup() {
    let (_k, c, id) = start().await;
    for body in ["<script>1</script>", "<iframe src='https://example.test'></iframe>", "<form><input></form>"]
    {
        let mut input = add(&id);
        input["format"] = json!("html");
        input["body"] = json!(body);
        assert!(c.call("dashboards.report_save", input).await.is_err());
        assert!(c.call("dashboards.report_preview", json!({"body":body,"format":"html"})).await.is_err());
    }
    let doc =
        "<h2 style='display:none'>Actual results</h2><p onclick='alter()'>Three meetings &amp; one lead</p>";
    let preview = ok(&c, "dashboards.report_preview", json!({"format":"html","body":doc})).await;
    assert!(preview["html"].as_str().unwrap().contains("Actual results"));
    assert_eq!(ok(&c, "dashboards.get", json!({"id":id})).await["version"], 1);
    let before = ok(&c, "dashboards.publish_preview", json!({"id":id})).await;
    ok(
        &c,
        "dashboards.report_save",
        json!({"id":id,"version":1,"title":"Summary of work","format":"html","body":doc}),
    )
    .await;
    let after = ok(&c, "dashboards.publish_preview", json!({"id":id})).await;
    assert_ne!(before["content"], after["content"]);
    let report = ok(&c, "dashboards.export", json!({"id":id})).await;
    let export = report["html"].as_str().unwrap();
    let notice = "Its figures stay as written.";
    assert!(export.find(notice).unwrap() < export.find("<h2>Actual results</h2>").unwrap());
    assert!(!preview["html"].as_str().unwrap().contains(notice));
    for page in [&report, &after, &preview] {
        let html = page["html"].as_str().unwrap();
        assert!(html.contains("<h2>Actual results</h2>") && html.contains("Three meetings &amp; one lead"));
        assert!(
            !html.contains("alter()") && !html.contains("onclick") && !html.contains("style='display:none'")
        );
    }
}

#[tokio::test]
async fn agent_can_correct_a_rejected_shop_report_and_save_two_tabs_without_rewriting_it() {
    let (k, c, id) = start().await;
    let writer = agent(&k, "shop");
    let source = include_str!("shop-week.html");
    let broken = source.replace("font-size: 32px", "background: url(https://example.test/private)");
    let mut save = json!({"id":id,"version":1,"title":"Stock for Monday","format":"html","body":broken});
    for (op, input) in [
        ("dashboards.report_preview", json!({"format":"html","body":broken})),
        ("dashboards.report_save", save.clone()),
    ] {
        let error = writer.call(op, input).await.unwrap_err();
        assert_eq!(error.code, Code::InvalidInput);
        assert!(error.message.contains("style rule 5"), "{error:?}");
        assert!(error.recovery.as_deref().unwrap().contains("Remove imports"));
        assert!(!error.message.contains("example.test"));
    }
    assert_eq!(ok(&c, "dashboards.get", json!({"id":id})).await["version"], 1);
    let preview = ok(&writer, "dashboards.report_preview", json!({"format":"html","body":source})).await;
    save["body"] = json!(source);
    let board = ok(&writer, "dashboards.report_save", save.clone()).await;
    let report = &board["pages"][1];
    let widget = &report["widgets"][0];
    save["version"] = json!(2);
    save["page"] = report["id"].clone();
    assert_eq!(ok(&writer, "dashboards.report_save", save).await, board);
    let notes = ok(&writer,"dashboards.report_save",json!({"id":id,"version":2,"title":"Checklist","format":"markdown","body":"- [ ] Check for unopened cartons"})).await;
    assert_eq!(notes["version"], 3);
    assert_eq!(notes["pages"][1], *report);
    let result = ok(&c, "dashboards.data", json!({"id":id,"page":report["id"]})).await;
    assert_eq!(result[widget["id"].as_str().unwrap()]["html"], preview["html"]);
}

#[tokio::test]
async fn omissions_are_counts_outside_the_frame_and_follow_the_exact_revision() {
    let (_, c, id) = start().await;
    let body =
        r#"<p style="display:none; background:url(private); color:green" onclick="private()">₹१,२०,०००</p>"#;
    let first = ok(&c, "dashboards.report_preview", json!({"format":"html","body":body})).await;
    assert_eq!(first["omitted_styles"], 2);
    assert_eq!(first["omitted_actions"], 1);
    assert!(!first.to_string().contains("private"));
    assert!(first["html"].as_str().unwrap().contains("color:green;"));
    let saved = ok(
        &c,
        "dashboards.report_save",
        json!({"id":id,"version":1,"title":"बिक्री","format":"html","body":body}),
    )
    .await;
    let page = &saved["pages"][1];
    let widget = page["widgets"][0]["id"].as_str().unwrap();
    let target = json!({"id":id,"page":page["id"]});
    let data = ok(&c, "dashboards.data", target.clone()).await;
    assert_eq!(data[widget]["omitted_styles"], 2);
    assert_eq!(data[widget]["omitted_actions"], 1);
    ok(&c, "dashboards.report_save", json!({"id":id,"page":page["id"],"version":2,"title":"बिक्री","format":"html","body":"<p style='color:green'>₹१,२०,०००</p>"})).await;
    let next = ok(&c, "dashboards.data", target).await;
    assert_eq!(next[widget]["version"], 3);
    assert_eq!(next[widget]["html"], first["html"]);
    assert_eq!(next[widget]["omitted_styles"], 0);
    assert_eq!(next[widget]["omitted_actions"], 0);
}

#[tokio::test]
async fn local_owner_can_read_one_report_revision_without_restoring_the_board() {
    let (k, c, id) = start().await;
    let saved = ok(&c, "dashboards.report_save", add(&id)).await;
    let page = &saved["pages"][1];
    let input = json!({"id":id,"page":page["id"],"version":2});
    let read = "dashboards.page_review";
    let newer = ok(&c, "dashboards.report_save", json!({"id":id,"page":page["id"],"version":2,"title":"Revised","format":"markdown","body":"New figures"})).await;
    let old = ok(&c, read, input.clone()).await;
    assert_eq!(old["page"], *page);
    assert_eq!(old["first_version"], 2);
    assert_eq!(old["current"], 3);
    assert!(!old.to_string().contains("Monday"));
    for caller in [agent(&k, "writer"), c.clone().with_remote_origin(true), c.clone().with_local_script()] {
        assert!(caller.call(read, input.clone()).await.is_err());
    }
    for v in [1, 4] {
        assert!(c.call(read, json!({"id":id,"page":page["id"],"version":v})).await.is_err());
    }
    assert!(c.call(read, json!({"id":id,"page":saved["pages"][0]["id"],"version":2})).await.is_err());
    assert_eq!(ok(&c, "dashboards.get", json!({"id":id})).await, newer);
    ok(&c, "dashboards.report_remove", json!({"id":id,"version":3,"page":page["id"]})).await;
    assert!(c.call(read, input).await.is_err());
}

#[tokio::test]
async fn language_is_part_of_the_reviewed_copy_but_time_is_not() {
    let (k, c, id) = start().await;
    let saved = ok(&c, "dashboards.report_save", add(&id)).await;
    let preview = "dashboards.publish_preview";
    let publish = "dashboards.publish";
    let legacy = ok(&c, preview, json!({"id":id})).await;
    assert_eq!(legacy, ok(&c, preview, json!({"id":id,"language":"en"})).await);
    assert!(legacy["html"].as_str().unwrap().starts_with(r#"<!doctype html><html lang="en">"#));

    let hi = json!({"id":id,"language":"hi"});
    let seen = ok(&c, preview, hi.clone()).await;
    assert_ne!(seen["content"], legacy["content"]);
    assert_eq!(seen["audience"], legacy["audience"]);
    let export = ok(&c, "dashboards.export", hi.clone()).await;
    let html = export["html"].as_str().unwrap();
    assert!(html.starts_with(r#"<!doctype html><html lang="hi">"#));
    assert!(html.contains("तक के आँकड़े") && html.contains("सहेजी गई रिपोर्ट।"));
    assert!(html.contains("Monday") && html.contains("A purple sample."));
    assert!(!html.contains("Saved report.") && !html.contains("<script") && !html.contains("src="));
    assert!(seen["html"].as_str().unwrap().starts_with(html.split_once("</body>").unwrap().0));

    k.clock().advance(120_000);
    let later = ok(&c, preview, hi).await;
    assert_ne!(seen["html"], later["html"]);
    assert_eq!(seen["content"], later["content"]);
    let input = json!({"id":id,"language":"hi","content":seen["content"]});
    let bot = agent(&k, "writer");
    let (_, facts) = bot.facts(publish, &input).await.unwrap();
    assert_eq!(facts.content.as_deref(), seen["content"].as_str());
    assert!(facts.shown.iter().any(|s| s.label == "On the page"
        && s.text.contains("सहेजी गई रिपोर्ट।")
        && s.text.contains("A purple sample.")));
    for bad in [
        json!({"id":id,"content":seen["content"]}),
        json!({"id":id,"language":"hi","content":legacy["content"]}),
        json!({"id":id,"language":"hi","content":seen["content"],"protection":"week"}),
    ] {
        assert_eq!(c.call(publish, bad).await.unwrap_err().code, Code::Conflict);
    }
    assert!(c.call("dashboards.export", json!({"id":id,"language":"other"})).await.is_err());
    ok(&c, "dashboards.report_remove", json!({"id":id,"version":2,"page":saved["pages"][1]["id"]})).await;
    assert_eq!(c.call(publish, input.clone()).await.unwrap_err().code, Code::Conflict);
    assert!(bot.facts(publish, &input).await.unwrap().1.unread.is_some());
}

#[test]
fn hindi_labels_do_not_translate_or_interpret_the_data() {
    use chausar_dashboards::render::{ReportLanguage, report_in};
    let doc = serde_json::from_value(json!({"title":"Title & <Group>", "pages":[{
        "title":"State", "widgets":[
            {"id":"groups","kind":"bar","title":"Group"},
            {"id":"list","kind":"table","title":"Value"},
            {"id":"missing","kind":"stat","title":"Missing"},
            {"id":"failed","kind":"stat","title":"Error"},
            {"id":"bills","kind":"table","title":"Bills","query":{"op":"money.receivables"}},
            {"id":"chat","kind":"table","title":"Chat","query":{"op":"dashboards.chat_data"}},
            {"id":"unknown","kind":"stat","title":"Unknown"}
        ]
    }]}))
    .unwrap();
    let values = json!({
        "groups":{"groups":[{"key":{"place":null},"measures":{"sum":[]}},{"key":{"place":"None"},"measures":{"sum":10}}],"groups_total":3},
        "list":{"rows":[{"title":"Title","fields":{"Name":"<script> & Group"},"state":"State"}]},
        "failed":{"error":"<img>"},
        "bills":{"invoices":[{"invoice":"hidden"}]},
        "chat":{"spec":{"columns":[{"key":"col","label":"<Value>"}],"rows":[{"col":"No data."}]}},
        "unknown":{"private":"hidden"}
    });
    let html = report_in(ReportLanguage::Hi, &doc, values.as_object().unwrap(), "A & B", "");
    for word in [
        "Title &amp; &lt;Group&gt;",
        "A &amp; B",
        "<h3>Group</h3>",
        "समूह",
        "मान",
        "कोई नहीं",
        ">None<",
        "कोई मान दर्ज नहीं है",
        "3 में से 2 समूह",
        "शीर्षक",
        "स्थिति",
        "&lt;script&gt; &amp; Group",
        "कोई डेटा नहीं है",
        "डेटा लोड नहीं हुआ",
        "&lt;img&gt;",
        "बकाया राशि",
        "बिना नंबर का बिल",
        "तारीख नहीं है",
        "उपलब्ध नहीं",
        "चैट से लिए गए",
        "&lt;Value&gt;",
        ">No data.<",
        "सारांश",
    ] {
        assert!(html.contains(word), "{word}");
    }
    for forbidden in ["hidden</td>", "<script>", "<img>", "No recorded value", "तक के आँकड़े", "Fixed figures"]
    {
        assert!(!html.contains(forbidden), "{forbidden}");
    }
}
