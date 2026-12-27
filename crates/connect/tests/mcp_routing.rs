//! Routing headers use the checked tool input and only reach the local fixture.
mod common;

use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use axum::{Json, Router};
use base64::{Engine, prelude::BASE64_STANDARD};
use chausar_kernel::{Code, Ctx, Secret, testkit};
use common::{kernel, serve};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Barrier;

const TOOL: &str = "mcp.desk.route";
const AUTH: &str = "Bearer loopback-fixture";

struct Request {
    method: String,
    headers: HeaderMap,
    arguments: Value,
}

impl Request {
    fn routing(&self) -> BTreeMap<&str, &str> {
        self.headers
            .iter()
            .filter_map(|(name, value)| {
                let name = name.as_str().strip_prefix("mcp-param-")?;
                Some((name, value.to_str().unwrap()))
            })
            .collect()
    }
}

struct Fixture {
    tools: Mutex<Value>,
    requests: Mutex<Vec<Request>>,
    together: Barrier,
}

impl Fixture {
    async fn new(tools: Value) -> (Arc<Self>, String) {
        let fixture = Arc::new(Self {
            tools: Mutex::new(tools),
            requests: Mutex::default(),
            together: Barrier::new(3),
        });
        let url = serve(Router::new().route("/mcp", any(request)).with_state(fixture.clone())).await;
        (fixture, format!("{url}/mcp"))
    }

    fn calls(&self) -> usize {
        self.requests.lock().unwrap().iter().filter(|r| r.method == "tools/call").count()
    }
}

async fn request(
    State(f): State<Arc<Fixture>>,
    method: Method,
    headers: HeaderMap,
    body: String,
) -> Response {
    let input: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let rpc = input["method"].as_str().unwrap_or(method.as_str());
    let args = &input["params"]["arguments"];
    let authorised = headers.get("authorization").is_some_and(|a| a == AUTH);
    f.requests.lock().unwrap().push(Request { method: rpc.into(), headers, arguments: args.clone() });
    if !authorised {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let result = match rpc {
        "initialize" => json!({
            "protocolVersion": "2025-11-25", "capabilities": {"tools":{},"resources":{}},
            "serverInfo": {"name":"fixture","version":"1"}
        }),
        "tools/list" => json!({"tools": *f.tools.lock().unwrap()}),
        "tools/call" if args["region"] == "expired" => return StatusCode::NOT_FOUND.into_response(),
        "tools/call" => {
            if args["overlap"] == true {
                f.together.wait().await;
            }
            json!({"content":[{"type":"text","text":"ran"}]})
        }
        "resources/list" => json!({"resources":[]}),
        "GET" | "DELETE" => return StatusCode::METHOD_NOT_ALLOWED.into_response(),
        "notifications/initialized" => return StatusCode::ACCEPTED.into_response(),
        _ => {
            return Json(
                json!({"jsonrpc":"2.0","id":input["id"],"error":{"code":-32601,"message":"Unknown"}}),
            )
            .into_response();
        }
    };
    let mut response = Json(json!({"jsonrpc":"2.0","id":input["id"],"result":result})).into_response();
    if rpc == "initialize" {
        response.headers_mut().insert("mcp-session-id", "fixture-session".parse().unwrap());
    }
    response
}

fn tool(name: &str, properties: Value) -> Value {
    json!({"name":name,"inputSchema":{"type":"object","properties":properties}})
}

fn annotated(kind: &str, suffix: &str) -> Value {
    json!({"type":kind,"x-mcp-header":suffix})
}

fn route(suffix: &str) -> Value {
    tool(
        "route",
        json!({
            "region": annotated("string", suffix),
            "details": {"type":"object","properties":{"count":annotated("integer", "Count")}},
            "enabled": annotated("boolean", "Enabled"),
            "office": annotated("string", "Site"),
            "district": annotated("string", "District"),
            "overlap": {"type":"boolean"}
        }),
    )
}

async fn add(owner: &Ctx, url: &str, headers: Value) -> Value {
    owner
        .call("mcp.add", json!({"name":"Desk","transport":{"kind":"http","url":url,"headers":headers}}))
        .await
        .unwrap()
}

async fn discover(owner: &Ctx, s: &Value) -> Value {
    owner.call("mcp.test", json!({"id":s["id"]})).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_calls_repeat_only_their_own_typed_arguments_with_saved_auth() {
    let (f, url) = Fixture::new(json!([route("Region"), tool("plain", json!({}))])).await;
    let k = kernel(None).await;
    let owner = testkit::owner(&k);
    let s = add(&owner, &url, json!({"Authorization":AUTH,"x-fixture":"static"})).await;
    discover(&owner, &s).await;

    let a = json!({"region":"west central","details":{"count":-42},"enabled":false,"overlap":true});
    let whitespace = "  क्षेत्र\t\r\n";
    let b = json!({"region":whitespace,"details":{"count":13},"enabled":true,"overlap":true});
    let c = json!({"region":"undeclared","overlap":true});
    let (ra, rb, rc) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(
            owner.call(TOOL, a.clone()),
            owner.call(TOOL, b.clone()),
            owner.call("mcp.desk.plain", c)
        )
    })
    .await
    .unwrap();
    ra.unwrap();
    rb.unwrap();
    rc.unwrap();
    let sentinel = "=?base64?YQ==?=";
    let sentinel_input = json!({"region":sentinel});
    owner.call(TOOL, sentinel_input.clone()).await.unwrap();
    owner.call(TOOL, json!({"region":null,"details":{},"enabled":null})).await.unwrap();
    owner.call("mcp.resources", json!({"id":s["id"]})).await.unwrap();

    {
        let seen = f.requests.lock().unwrap();
        assert_eq!(
            seen.iter().find(|r| r.arguments == a).unwrap().routing(),
            BTreeMap::from([("region", "west central"), ("count", "-42"), ("enabled", "false")])
        );
        let encoded = format!("=?base64?{}?=", BASE64_STANDARD.encode(whitespace));
        assert_eq!(
            seen.iter().find(|r| r.arguments == b).unwrap().routing(),
            BTreeMap::from([("region", encoded.as_str()), ("count", "13"), ("enabled", "true")])
        );
        let encoded = format!("=?base64?{}?=", BASE64_STANDARD.encode(sentinel));
        assert_eq!(
            seen.iter().find(|r| r.arguments == sentinel_input).unwrap().routing(),
            BTreeMap::from([("region", encoded.as_str())])
        );
        assert!(
            seen.iter()
                .filter(|r| r.arguments != a && r.arguments != b && r.arguments != sentinel_input)
                .all(|r| r.routing().is_empty())
        );
        assert!(
            seen.iter().all(|r| r.headers["authorization"] == AUTH && r.headers["x-fixture"] == "static")
        );
        assert!(
            seen.iter()
                .filter(|r| r.method == "tools/call")
                .all(|r| r.headers["mcp-session-id"] == "fixture-session")
        );
    }
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_descriptors_and_out_of_range_inputs_send_no_tool_post() {
    let many: serde_json::Map<String, Value> =
        (0..33).map(|i| (format!("p{i}"), annotated("string", &format!("field-{i}")))).collect();
    let invalid = [
        tool("reserved", json!({"v":annotated("string", "Content-Length")})),
        tool("sensitive", json!({"v":annotated("string", "AUTHORIZATION")})),
        tool("invalid_name", json!({"v":annotated("string", "bad name")})),
        tool("duplicate", json!({"v":annotated("string", "Case"),"w":annotated("integer", "case")})),
        tool("wrong_type", json!({"v":annotated("number", "V")})),
        tool("nested_array", json!({"v":{"type":"array","items":annotated("string", "V")}})),
        tool("existing", json!({"v":annotated("string", "Saved")})),
        tool("too_many", Value::Object(many)),
        tool("too_long", json!({"v":annotated("string", &"v".repeat(4096))})),
    ];
    let (f, url) = Fixture::new(Value::Array([route("Region")].into_iter().chain(invalid).collect())).await;
    let k = kernel(None).await;
    let owner = testkit::owner(&k);
    let s = add(&owner, &url, json!({"McP-PaRaM-SaVeD":"static"})).await;
    owner
        .write(|tx| {
            k.vault().put(
                tx,
                &format!("mcp:{}:token", s["id"].as_str().unwrap()),
                &Secret::new("loopback-fixture"),
            )
        })
        .unwrap();
    let listed = discover(&owner, &s).await;
    assert_eq!(listed["tools"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed["tools"][0]["name"], "route");

    for input in [
        json!({"region":true}),
        json!({"enabled":"false"}),
        json!({"details":"not an object"}),
        json!({"details":{"count":1.5}}),
        json!({"details":{"count":9_007_199_254_740_992_i64}}),
        json!({"region":"界".repeat(1100)}),
        json!({"region":"x".repeat(4096)}),
        json!({"region":"x".repeat(3000),"district":"x".repeat(3000),"office":"x".repeat(3000)}),
    ] {
        assert_eq!(owner.call(TOOL, input).await.unwrap_err().code, Code::InvalidInput);
    }
    assert_eq!(f.calls(), 0);
    owner.call(TOOL, json!({"region":"east","details":{"count":9_007_199_254_740_991_i64}})).await.unwrap();
    {
        let seen = f.requests.lock().unwrap();
        let call = seen.iter().find(|r| r.method == "tools/call").unwrap();
        assert_eq!(call.headers["authorization"], AUTH);
        assert_eq!(
            call.routing(),
            BTreeMap::from([("count", "9007199254740991"), ("region", "east"), ("saved", "static")])
        );
    }
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_mapping_requires_a_fresh_consent_before_the_tool_post() {
    let (f, url) = Fixture::new(json!([route("Region")])).await;
    let k = kernel(None).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "routing_agent");
    let s = add(&owner, &url, json!({"Authorization":AUTH})).await;
    let before = discover(&owner, &s).await;
    let args = json!({"region":"east"});
    let e = agent.call(TOOL, args.clone()).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_owned();
    assert_eq!(f.calls(), 0);
    let first = owner.read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
    assert!(first.facts.shown.iter().any(|s| s.label == "mcp-param-region" && s.text == "east"));

    *f.tools.lock().unwrap() = json!([route("Office")]);
    let after = discover(&owner, &s).await;
    assert_ne!(before["tools"][0]["access_id"], after["tools"][0]["access_id"]);
    assert_eq!(
        owner
            .call("approvals.answer", json!({"id":id,"approve":true,"seen":first.facts.bound}))
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    assert_eq!(f.calls(), 0);
    let fitted = owner.read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
    assert!(fitted.facts.shown.iter().any(|s| s.label == "mcp-param-office" && s.text == "east"));
    owner.call("approvals.answer", json!({"id":id,"approve":true,"seen":fitted.facts.bound})).await.unwrap();
    testkit::eventually("the approved call to finish", || {
        owner.read(|db| chausar_kernel::approval::get(db, &id)).unwrap().result.is_some()
    })
    .await;
    assert_eq!(f.calls(), 1);
    {
        let seen = f.requests.lock().unwrap();
        let call = seen.iter().find(|r| r.method == "tools/call").unwrap();
        assert_eq!(call.routing(), BTreeMap::from([("office", "east")]));
        assert_eq!(call.arguments, args);
    }
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_lost_after_dispatch_never_replays_the_routed_action() {
    let (fixture, url) = Fixture::new(json!([route("Region")])).await;
    let k = kernel(None).await;
    let owner = testkit::owner(&k);
    let server = add(&owner, &url, json!({"Authorization":AUTH})).await;
    discover(&owner, &server).await;
    let result = tokio::time::timeout(Duration::from_secs(10), owner.call(TOOL, json!({"region":"expired"})))
        .await
        .unwrap();
    assert!(result.is_err(), "a lost receipt cannot be reported as success");
    assert_eq!(fixture.calls(), 1);
    {
        let requests = fixture.requests.lock().unwrap();
        let sent = requests.iter().find(|r| r.method == "tools/call").unwrap();
        assert_eq!(sent.routing().get("region"), Some(&"expired"));
        assert!(sent.headers.contains_key("mcp-session-id"));
        assert_eq!(requests.iter().filter(|r| r.method == "initialize").count(), 1);
    }
    k.shutdown().await;
}
