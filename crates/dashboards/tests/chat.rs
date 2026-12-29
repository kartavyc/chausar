//! The real chat module is covered by dashboard-pin.spec.ts. Here messages.get can
//! also return malformed data to exercise the limits at the dashboard boundary.
use chausar_dashboards::Dashboards;
use chausar_kernel::{
    Ctx, Migration, Module, Op, Setup,
    policy::Autonomy,
    testkit::{self, agent, owner},
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const REPORT: &str = r#"Private note about sample invoice INV-072

````markdown
```bar
Week,Secret
other,21
```
````

```chart
title: Leads
type: bar
unit: replies
Week,Answered
Mon,2
```

More private text
~~~line
title: Leads
unit: hours
Week,Booked
"East, ""West""",2.30
Tues <b>,1e2
~~~
"#;

struct Replies(Arc<AtomicBool>, Autonomy);

#[async_trait::async_trait]
impl Module for Replies {
    fn name(&self) -> &'static str {
        "sample_replies"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![]
    }
    fn register(&self, s: &mut Setup) {
        let level = self.1;
        s.autonomy(move |_, _, _| Ok(level));
        let deleted = self.0.clone();
        s.ops.add(Op::read("messages.get","Read a reply"),move |c:Ctx,i:Value| {
            let deleted=deleted.load(Ordering::SeqCst);
            async move {
                let mut m=json!({
                    "id":i["id"],"conversation_id":"chat_private","workspace_id":c.workspace()?,
                    "state":"complete","created_at":1_700_000_000_000_i64,"sender":{"kind":"agent"},
                    "parts":[{"type":"text","text":REPORT},{"type":"view","spec":{
                        "type":"stack","items":[
                            {"type":"button","press":{"op":"workspaces.create"}},
                            {"type":"row","items":[
                                {"type":"chart","kind":"area","x":"day","series":[{"key":"a","label":"Booked"}],
                                "data":[{"day":"Mon <script>","a":12,"memo":"private"}]},
                                {"type":"table","columns":[{"key":"count","label":"Total"}],"rows":[{"count":3,"client":"private"}]}
                            ]}
                        ]
                    }}]
                });
                let spec=&mut m["parts"][1]["spec"]["items"][1]["items"][0];
                match i["id"].as_str().unwrap() {
                    "pipeline" => {
                        spec["series"].as_array_mut().unwrap().push(json!({"key":"b","label":"Private margin"}));
                        spec["data"]=json!([
                            {"day":"Monday","a":1,"b":100},
                            {"day":"Tuesday","a":2,"b":200},
                            {"day":"Wednesday","a":3,"b":300}
                        ]);
                    }
                    "cross" => m["workspace_id"]=json!("different"),
                    "still" => m["state"]=json!("writing"),
                    "edited" => m["edited_at"]=json!(1),
                    "owner" => m["sender"]["kind"]=json!("owner"),
                    "other" => m["id"]=json!("different"),
                    "html" => *spec=json!({"type":"html","html":"<script>"}),
                    "bad" => spec["data"][0]["a"]=json!({"press":{"op":"workspaces.create"}}),
                    "long" => spec["data"]=json!(vec![json!({"day":"bad","a":1});1001]),
                    "unsafe" => spec["series"][0]["key"]=json!("__proto__"),
                    "large" => spec["data"][0]["day"]=json!("x".repeat(300_000)),
                    _=>{}
                }
                if deleted {m["state"]=json!("deleted");}
                Ok(m)
            }
        });
    }
}

fn input(id: &str) -> Value {
    json!({"message_id":id,"part":1,"path":[1,0]})
}

#[tokio::test]
async fn only_a_complete_visible_result_can_be_read_at_any_autonomy() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(Dashboards), Box::new(Replies(Arc::default(), level))]).await;
        for c in [owner(&k), agent(&k, "test")] {
            let chart = c.call("dashboards.chat_data", input("answer")).await.unwrap();
            assert_eq!(chart["spec"]["data"], json!([{"day":"Mon <script>","a":12}]));
            let table = c
                .call("dashboards.chat_data", json!({"message_id":"answer","part":1,"path":[1,1]}))
                .await
                .unwrap();
            assert_eq!(table["spec"]["rows"], json!([{"count":3}]));
            for id in ["cross", "still", "edited", "owner", "other", "html", "bad", "long", "unsafe", "large"]
            {
                assert!(c.call("dashboards.chat_data", input(id)).await.is_err(), "{id}");
                if matches!(id, "cross" | "still" | "edited" | "owner" | "other") {
                    let query = json!({"message_id":id,"part":0,"path":[10]});
                    assert!(c.call("dashboards.chat_data", query).await.is_err(), "{id}");
                }
            }
            for forbidden in [
                json!({"message_id":"answer","part":0}),
                json!({"message_id":"answer","part":1,"path":[0]}),
                json!({"message_id":"answer","part":1,"path":[1,0],"fingerprint":"stale"}),
                json!({"message_id":"answer","part":1,"path":[1,0],"spec":{"type":"button"}}),
            ] {
                assert!(c.call("dashboards.chat_data", forbidden).await.is_err());
            }
        }
    }
}

#[tokio::test]
async fn pin_tracks_source_access_without_copying_the_reply_or_publishing_by_default() {
    let deleted = Arc::new(AtomicBool::new(false));
    let k =
        testkit::kernel(vec![Box::new(Dashboards), Box::new(Replies(deleted.clone(), Autonomy::Prepare))])
            .await;
    let c = owner(&k);
    let chart = c.call("dashboards.chat_data", input("answer")).await.unwrap();
    let mut board = json!({"title":"Weekly","pages":[{"title":"First","widgets":[{
        "id":"first","kind":"area","title":"By day","options":{"unit":"Jobs & leads"},
        "query":{"op":"dashboards.chat_data","input":input("answer")}
    }]}]});
    assert!(c.call("dashboards.save", board.clone()).await.is_err());
    board["pages"][0]["widgets"][0]["query"]["input"]["fingerprint"] = chart["fingerprint"].clone();
    let d = c.call("dashboards.save", board.clone()).await.unwrap();
    let id = json!({"id":d["id"]});
    assert_eq!(d["published"], false);
    assert!(!d.to_string().contains("Booked"));
    let live = c.call("dashboards.data", id.clone()).await.unwrap();
    assert_eq!(live["first"], chart);
    let mut stale = board.clone();
    stale["id"] = id["id"].clone();
    stale["version"] = json!(0);
    assert!(c.call("dashboards.save", stale).await.is_err());
    let mut second = board["pages"][0]["widgets"][0].clone();
    second["id"] = json!("second");
    board["pages"][0]["widgets"].as_array_mut().unwrap().push(second);
    assert!(c.call("dashboards.save", board).await.is_err());
    let snap = c.call("dashboards.snapshot", id.clone()).await.unwrap();
    assert_eq!(snap["data"], json!({}));
    assert!(
        c.call(
            "dashboards.alert_save",
            json!({"id":d["id"],"alert":{"widget_id":"first","title":"Limit","op":"gt","value":2}})
        )
        .await
        .is_err()
    );
    let preview = c.call("dashboards.publish_preview", id.clone()).await.unwrap();
    let html = preview["html"].as_str().unwrap();
    for show in ["Booked", "Mon &lt;script&gt;", "Jobs &amp; leads"] {
        assert!(html.contains(show), "{show}");
    }
    // The shared reader adds one fixed script. Even a second copy, or a script
    // with attributes supplied by the widget, must fail this check.
    assert_eq!(html.to_ascii_lowercase().matches("<script").count(), 1);
    assert!(html.contains(concat!("<script>", include_str!("../src/reader_state.js"), "</script>")));
    for hide in ["chat_private", "memo", "workspaces.create", chart["fingerprint"].as_str().unwrap()] {
        assert!(!html.contains(hide), "{hide}");
    }
    deleted.store(true, Ordering::SeqCst);
    let live = c.call("dashboards.data", id.clone()).await.unwrap();
    assert!(live["first"]["error"].is_string());
    assert!(live["first"].get("spec").is_none());
    assert!(c.call("dashboards.publish", json!({"id":d["id"],"content":preview["content"]})).await.is_err());
    let latest = c.call("dashboards.publish_preview", id).await.unwrap();
    assert!(!latest["html"].as_str().unwrap().contains("Booked"));
}

#[tokio::test]
async fn losing_two_replies_does_not_block_removal_or_disclose_them_to_other_workspaces() {
    let deleted = Arc::new(AtomicBool::new(false));
    let k =
        testkit::kernel(vec![Box::new(Dashboards), Box::new(Replies(deleted.clone(), Autonomy::Prepare))])
            .await;
    let c = owner(&k);
    let mut widgets = vec![];
    for id in ["one", "two"] {
        let mut reference = input(id);
        reference["fingerprint"] =
            c.call("dashboards.chat_data", reference.clone()).await.unwrap()["fingerprint"].clone();
        widgets.push(json!({"id":id,"title":"Private title","kind":"area","query":{"op":"dashboards.chat_data","input":reference}}));
    }
    let d = c
        .call("dashboards.save", json!({"title":"Review","pages":[{"title":"Page","widgets":widgets}]}))
        .await
        .unwrap();
    deleted.store(true, Ordering::SeqCst);
    let other = c.call("workspaces.create", json!({"name":"Other","kind":"business"})).await.unwrap();
    let outside = k.ctx(chausar_kernel::Actor::Owner, other["id"].as_str());
    let e = outside.call("dashboards.restore", json!({"id":d["id"],"version":1})).await.unwrap_err();
    assert!(!format!("{e:?}").contains("Private title"));
    let mut edit = json!({"id":d["id"],"version":1,"title":d["title"],"pages":d["pages"]});
    edit["pages"][0]["widgets"].as_array_mut().unwrap().remove(0);
    let mut modified = edit.clone();
    modified["pages"][0]["widgets"][0]["title"] = json!("different");
    assert!(c.call("dashboards.save", modified).await.is_err());
    let saved = c.call("dashboards.save", edit).await.unwrap();
    assert_eq!(saved["version"], 2);
    assert_eq!(saved["pages"][0]["widgets"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn text_pins_follow_one_exact_block_even_when_titles_repeat() {
    let deleted = Arc::new(AtomicBool::new(false));
    let k =
        testkit::kernel(vec![Box::new(Dashboards), Box::new(Replies(deleted.clone(), Autonomy::Prepare))])
            .await;
    let c = owner(&k);
    let query = |path: Value| json!({"message_id":"answer","part":0,"path":path});
    for bad in [json!([0]), json!([4]), json!([10, 0]), json!([12]), json!([20]), json!([999])] {
        assert!(c.call("dashboards.chat_data", query(bad.clone())).await.is_err(), "{bad}");
    }
    let mut reference = query(json!([19]));
    let chart = c.call("dashboards.chat_data", reference.clone()).await.unwrap();
    assert_eq!(chart["spec"]["plot"]["unit"], "hours");
    assert_eq!(chart["spec"]["rows"][0], json!({"c0":"East, \"West\"","c1":"2.30"}));
    reference["fingerprint"] = chart["fingerprint"].clone();
    let mut other = reference.clone();
    other["path"] = json!([10]);
    assert!(c.call("dashboards.chat_data", other).await.is_err());
    let mut board = json!({"title":"Weekly","pages":[{"title":"First","widgets":[{
        "id":"first","kind":"bar","title":"Leads","options":{"unit":"hours"},
        "query":{"op":"dashboards.chat_data","input":reference}
    }]}]});
    assert!(c.call("dashboards.save", board.clone()).await.is_err());
    board["pages"][0]["widgets"][0]["kind"] = json!("line");
    let saved = c.call("dashboards.save", board).await.unwrap();
    assert!(!saved.to_string().contains("West"));
    assert_eq!(saved["published"], false);
    let id = json!({"id":saved["id"]});
    let preview = c.call("dashboards.publish_preview", id.clone()).await.unwrap();
    let html = preview["html"].as_str().unwrap();
    for visible in ["West", "Tues &lt;b&gt;", "hours", "2.30"] {
        assert!(html.contains(visible), "{visible}");
    }
    for hidden in
        ["<b>", "Private note about sample invoice", "INV-072", "Answered", "Secret", "chat_private"]
    {
        assert!(!html.contains(hidden), "{hidden}");
    }
    deleted.store(true, Ordering::SeqCst);
    assert!(c.call("dashboards.data", id).await.unwrap()["first"]["error"].is_string());
}

#[tokio::test]
async fn selected_data_stays_narrow_in_the_dashboard_and_the_public_preview() {
    let deleted = Arc::new(AtomicBool::new(false));
    let k =
        testkit::kernel(vec![Box::new(Dashboards), Box::new(Replies(deleted.clone(), Autonomy::Prepare))])
            .await;
    let c = owner(&k);
    let mut source = input("pipeline");
    let all = c.call("dashboards.chat_data", source.clone()).await.unwrap();
    source["selection"] = json!({"rows":[0,2],"columns":[0]});
    let result = c.call("dashboards.chat_data", source.clone()).await.unwrap();
    assert_eq!(result["selection"], source["selection"]);
    assert_eq!(result["spec"]["data"], json!([{"day":"Monday","a":1},{"day":"Wednesday","a":3}]));
    assert_eq!(result["spec"]["series"], json!([{"key":"a","label":"Booked"}]));
    assert_ne!(all["fingerprint"], result["fingerprint"]);
    for (rows, columns) in [
        (vec![], vec![0]),
        (vec![0], vec![]),
        (vec![0, 0], vec![0]),
        (vec![2, 0], vec![0]),
        (vec![0, 3], vec![1]),
        (vec![0], vec![2]),
        (vec![0, 1, 2], vec![0, 1]),
    ] {
        let mut invalid = source.clone();
        invalid["selection"] = json!({"rows":rows,"columns":columns});
        assert!(c.call("dashboards.chat_data", invalid).await.is_err());
    }
    source["fingerprint"] = result["fingerprint"].clone();
    let mut board = json!({"title":"Client review","pages":[{"title":"Week","widgets":[
        {"id":"chart","title":"By day","kind":"area","query":{"op":"dashboards.chat_data","input":source}}
    ]}]});
    let saved = c.call("dashboards.save", board.clone()).await.unwrap();
    for selection in
        [Value::Null, json!({"rows":[0,2],"columns":[0,1]}), json!({"rows":[0,1,2],"columns":[0]})]
    {
        board["pages"][0]["widgets"][0]["query"]["input"]["selection"] = selection;
        assert!(c.call("dashboards.save", board.clone()).await.is_err());
    }
    let id = json!({"id":saved["id"]});
    let data = c.call("dashboards.data", id.clone()).await.unwrap();
    assert_eq!(data["chart"], result);
    let preview = c.call("dashboards.publish_preview", id.clone()).await.unwrap();
    let html = preview["html"].as_str().unwrap();
    assert!(html.contains("Monday") && html.contains("Wednesday"));
    assert!(!html.contains("Tuesday") && !html.contains("Private margin"));
    deleted.store(true, Ordering::SeqCst);
    let data = c.call("dashboards.data", id).await.unwrap();
    assert!(data["chart"].get("spec").is_none());
}
