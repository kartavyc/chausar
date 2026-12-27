//! "Always allow this button": a press reaches nobody who can be named, so the rule is about one
//! control in one place, and nothing else.

use chausar_kernel::approval::{self, Answer, ApprovalState, Remember};
use chausar_kernel::testkit::{self, agent, first_workspace, owner};
use chausar_kernel::{Code, Ctx, Effect, Error, Facts, Module, Money, Op, Setup, policy};
use serde_json::{Value, json};

struct Page;
#[async_trait::async_trait]
impl Module for Page {
    fn name(&self) -> &'static str {
        "page"
    }
    fn register(&self, s: &mut Setup) {
        for (name, effect) in
            [("page.press", Effect::Send), ("page.post", Effect::Publish), ("page.pay", Effect::Spend)]
        {
            s.ops.add(
                Op::new(effect, name, "Press a button").facts(|v| {
                    let t = |k: &str| v[k].as_str().map(str::to_string);
                    Facts { object_id: t("key"), place: t("place"), ..Default::default() }
                }),
                |_: Ctx, v: Value| async move { Ok::<Value, Error>(v) },
            );
        }
    }
}

const SEND: &str = r#""Send" on chat.example"#;
fn press(key: &str, place: Option<&str>) -> Value {
    json!({"key": key, "place": place})
}

#[tokio::test(flavor = "multi_thread")]
async fn always_covers_one_control_in_one_place() {
    let k = testkit::kernel(vec![Box::new(Page)]).await;
    let (a, b, o, ws) = (agent(&k, "agt_1"), agent(&k, "agt_2"), owner(&k), first_workspace(&k));
    let ask = async |c: &Ctx, op: &str, v: Value| {
        let e = c.call(op, v).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired, "{op}");
        e.data.unwrap()["approval_id"].as_str().unwrap().to_string()
    };
    let always = |id: &str| Answer {
        id: id.into(),
        approve: true,
        note: None,
        remember: Some(Remember::Same),
        limits: None,
        input: None,
        seen: Some(testkit::seen(id)),
    };
    let id = ask(&a, "page.press", press("browser:chat.example:send", Some(SEND))).await;
    approval::answer(&o, always(&id)).await.unwrap();
    let saved = k.db().read(|c| policy::list(c, &ws)).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].title, r#"Allow: Press a button, "Send" on chat.example"#);
    assert_eq!(saved[0].scope.object_ids, ["browser:chat.example:send"]);

    a.call("page.press", press("browser:chat.example:send", Some(SEND))).await.unwrap();
    // Another button, another site, another agent, another kind of press, or one nobody can tell.
    ask(&a, "page.press", press("browser:chat.example:delete", Some("x"))).await;
    ask(&a, "page.press", press("browser:other.example:send", Some("x"))).await;
    ask(&a, "page.press", json!({})).await;
    ask(&a, "page.post", press("browser:chat.example:send", Some(SEND))).await;
    ask(&b, "page.press", press("browser:chat.example:send", Some(SEND))).await;

    // A record alone is not a place, and what a page costs cannot be seen: neither is remembered.
    for (op, v) in [
        ("page.press", press("app_123", None)),
        ("page.pay", press("browser:chat.example:pay", Some("\"Pay\" on chat.example"))),
    ] {
        let id = ask(&a, op, v).await;
        assert_eq!(approval::answer(&o, always(&id)).await.unwrap_err().code, Code::InvalidInput, "{op}");
        assert_eq!(k.db().read(|c| approval::get(c, &id)).unwrap().state, ApprovalState::Pending);
    }
    assert_eq!(k.db().read(|c| policy::list(c, &ws)).unwrap().len(), 1);
}

/// A tool that usually only looks, and whose input can make it send, publish, spend or delete.
struct Web;
#[async_trait::async_trait]
impl Module for Web {
    fn name(&self) -> &'static str {
        "web"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(
            Op::new(Effect::Fetch, "web.call", "Call a web address").facts(|v| Facts {
                effect: match v["does"].as_str() {
                    Some("send") => Some(Effect::Send),
                    Some("publish") => Some(Effect::Publish),
                    Some("spend") => Some(Effect::Spend),
                    Some("delete") => Some(Effect::Delete),
                    _ => None,
                },
                amount: (v["does"] == "spend").then(|| Money::new(100, "INR").expect("money")),
                recipient: v["at"].as_str().map(str::to_string),
                quoted: !v["at"].is_null(),
                ..Default::default()
            }),
            |_: Ctx, v: Value| async move { Ok::<Value, Error>(v) },
        );
    }
}

/// Safety review seven, finding 68: "allow web.call" was read as looking things up and covered
/// sending customers' details out. What a tool does beyond its usual is covered only when the rule
/// says so, and the question for such a rule says that it is not.
#[tokio::test(flavor = "multi_thread")]
async fn permission_for_a_tool_covers_what_it_usually_does_and_no_more() {
    for tools in [vec!["web.call"], vec!["web.*"], vec!["*"]] {
        let k = testkit::kernel(vec![Box::new(Web)]).await;
        let (a, o) = (agent(&k, "agt_1"), owner(&k));
        let allow = |effects: Value, limits: Value| {
            json!({"policy": {"title": "Web", "rule": "allow", "scope": {"tools": tools, "effects": effects},
                "limits": limits, "enabled": true}})
        };
        let shown =
            |v: Value| async { k.ctx(a.actor.clone(), a.workspace().ok()).call("permissions.save", v).await };
        let e = shown(allow(json!([]), json!({}))).await.unwrap_err();
        let asked =
            k.db().read(|c| approval::get(c, e.data.as_ref().unwrap()["approval_id"].as_str().unwrap()));
        let says = asked.unwrap().facts.shown.iter().any(|s| s.label == "Still asks");
        assert!(says, "{tools:?}: the question says what stays asked");

        o.call("permissions.save", allow(json!([]), json!({}))).await.unwrap();
        a.call("web.call", json!({"does": "look"})).await.unwrap();
        for does in ["send", "publish", "spend", "delete"] {
            let e = a.call("web.call", json!({"does": does})).await.unwrap_err();
            assert_eq!(e.code, Code::ApprovalRequired, "{tools:?} {does}");
        }
        // Named, or for money a limit in money, it is covered.
        let money = json!({"max_each": {"minor": 1000, "currency": "INR"}});
        for (does, effects, limits) in [
            ("send", json!([Effect::Send]), json!({})),
            ("publish", json!([Effect::Publish]), json!({})),
            ("spend", json!([]), money),
        ] {
            o.call("permissions.save", allow(effects, limits)).await.unwrap();
            a.call("web.call", json!({"does": does}))
                .await
                .unwrap_or_else(|e| panic!("{tools:?} {does}: {e:?}"));
        }
    }
}

/// "Always allow" on a call that did more than usual covers that call, and nothing beyond it.
#[tokio::test(flavor = "multi_thread")]
async fn always_from_a_call_that_sends_names_the_sending() {
    let k = testkit::kernel(vec![Box::new(Web)]).await;
    let (a, o, ws) = (agent(&k, "agt_1"), owner(&k), first_workspace(&k));
    let e = a.call("web.call", json!({"does": "send"})).await.unwrap_err();
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let yes = json!({"id": id, "seen": testkit::seen(&id), "approve": true, "remember": "tool"});
    o.call("approvals.answer", yes).await.unwrap();
    let saved = k.db().read(|c| policy::list(c, &ws)).unwrap();
    assert_eq!(saved[0].scope.effects, [Effect::Fetch, Effect::Send]);
    a.call("web.call", json!({"does": "send"})).await.unwrap();
    for more in ["publish", "spend", "delete"] {
        let e = a.call("web.call", json!({"does": more})).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired, "{more}");
    }
}

/// Safety finding 81: a payment on a web page is asked about every time, whatever a rule says and
/// whether or not it names the shop; "always allow" is refused for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_payment_on_a_web_page_is_always_asked() {
    let k = testkit::kernel(vec![Box::new(Web)]).await;
    let (a, o) = (agent(&k, "agt_1"), owner(&k));
    let limits = json!({"max_each": {"minor": 1000, "currency": "INR"}});
    let buy = |at: &str| json!({"does": "spend", "at": at});
    for to in [json!([]), json!(["shop.example"])] {
        o.call(
            "permissions.save",
            json!({"policy": {"title": "Small buys", "rule": "allow", "limits": limits, "enabled": true,
                "scope": {"tools": ["web.call"], "recipients": to}}}),
        )
        .await
        .unwrap();
        for at in ["shop.example", "other.example"] {
            let e = a.call("web.call", buy(at)).await.unwrap_err();
            assert_eq!(e.code, Code::ApprovalRequired, "{to}: {at}");
            let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
            let because = k.db().read(|c| approval::get(c, &id)).unwrap().because;
            assert!(because.contains("asks about every one"), "{because}");
            let yes = json!({"id": id, "seen": testkit::seen(&id), "approve": true, "remember": "tool", "limits": limits});
            let e = o.call("approvals.answer", yes).await.unwrap_err();
            assert!(e.message.contains("every payment on a web page"), "{}", e.message);
        }
        // What Chausar works out itself stays under the limit.
        a.call("web.call", json!({"does": "spend"})).await.unwrap();
    }
}
