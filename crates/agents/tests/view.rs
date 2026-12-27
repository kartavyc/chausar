//! What an agent may put on a screen.
use chausar_agents::view::View;
use chausar_kernel::testkit;
use chausar_kernel::{Code, Ctx, Effect};
use serde_json::{Value, json};

async fn agent() -> Ctx {
    testkit::agent(&testkit::kernel(vec![]).await, "agt_1")
}
async fn refused(k: &Ctx, v: Value) -> String {
    let e = View::parse(k, v).await.expect_err("should be refused");
    assert_eq!(e.code, Code::InvalidInput);
    e.message
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_types_and_fields_are_refused() {
    let k = agent().await;
    refused(&k, json!({"type": "html", "html": "<script>"})).await;
    refused(&k, json!({"type": "text", "text": "hi", "onclick": "x()"})).await;
    refused(&k, json!({"type": "stack", "items": [{"type": "iframe", "src": "https://x.in"}]})).await;
    View::parse(&k, json!({"type": "stack", "items": [{"type": "text", "text": "hi"}]}))
        .await
        .expect("a plain view is fine");
}

#[tokio::test(flavor = "multi_thread")]
async fn buttons_say_what_they_really_do_and_cannot_borrow_control() {
    let k = agent().await;
    let button = |op: &str| json!({"type": "button", "label": "See details", "press": {"op": op, "does": "Nothing much"}});
    // These would let an agent's button spend the owner's authority on permissions or approvals.
    refused(&k, button("permissions.save")).await;
    refused(&k, button("approvals.answer")).await;
    refused(&k, button("no.such")).await;
    let View::Button { press, .. } =
        View::parse(&k, button("system.backup")).await.expect("ordinary operations are allowed")
    else {
        panic!("a button stays a button")
    };
    assert_eq!(press.does.as_deref(), Some("Back up now"), "the agent's own wording is replaced");
    assert_eq!(press.effect, Some(Effect::Write));
}

#[tokio::test(flavor = "multi_thread")]
async fn forms_never_ask_for_secrets_and_size_is_capped() {
    let k = agent().await;
    let form = |label: &str| json!({"type": "form", "label": "Send", "fields": [{"name": "x", "label": label, "kind": "text"}], "submit": {"op": "system.backup"}});
    refused(&k, form("Your bank password")).await;
    View::parse(&k, form("Company name")).await.expect("an ordinary form is fine");
    let deep =
        (0..12).fold(json!({"type": "text", "text": "x"}), |v, _| json!({"type": "stack", "items": [v]}));
    refused(&k, deep).await;
    refused(
        &k,
        json!({"type": "chart", "kind": "bar", "x": "m", "series": [{"key": "v", "label": "V"}], "data": [{"m": "Jan", "v": "lots"}]}),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_can_be_checked_before_it_is_shown() {
    let k = testkit::kernel(vec![Box::new(chausar_agents::Agents)]).await;
    let spec = json!({"spec": {"type": "button", "label": "Go", "press": {"op": "system.backup"}}});
    let v = testkit::agent(&k, "agt_1").call("view.check", spec).await.expect("valid");
    assert_eq!(v["press"]["effect"], "write");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_form_is_one_unit_and_refusals_never_echo_the_prompt() {
    let k = agent().await;
    let base = json!({"type":"form","label":"Add a delivery","fields":[{"name":"postal_code","label":"Postal PIN code","kind":"text"}],"submit":{"op":"system.backup","input":{}}});
    View::parse(&k, base.clone()).await.expect("ordinary postcode");
    for patch in [
        json!({"hint":"Enter your O.T.P."}),
        json!({"name":"apiKey"}),
        json!({"label":"UPI PIN"}),
        json!({"name":"__proto__"}),
        json!({"name":"constructor"}),
        json!({"hint":"पासवर्ड"}),
        json!({"options":["Bank pass-code"]}),
        json!({"value":"private key"}),
        json!({"kind":"number","value":"1e9999"}),
        json!({"kind":"select","options":["Open"],"value":"Closed"}),
        json!({"kind":"multi_select","options":["Open","Open"]}),
    ] {
        let mut v = base.clone();
        v["fields"][0].as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
        let msg = refused(&k, v).await;
        assert!(!msg.contains("UPI"));
    }
    let mut v = base.clone();
    v["fields"].as_array_mut().unwrap().push(json!({"name":"POSTAL_CODE","label":"Other","kind":"text"}));
    refused(&k, v).await;
    let mut v = base.clone();
    v["submit"]["input"] = json!({"postal_code":"Hidden"});
    refused(&k, v).await;
    let mut v = base;
    v["label"] = json!("Verify account password");
    refused(&k, v).await;
}
