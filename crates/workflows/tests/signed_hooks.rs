//! Synthetic deliveries through the live Axum route, vault, filters and durable trigger journal.
mod common;

use axum::body::{Body, to_bytes};
use axum::http::Request;
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_server::Routes;
use common::{Bench, lines, node};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use tower::ServiceExt;

type Headers = Vec<(&'static str, String)>;

struct Hook {
    app: axum::Router,
    path: String,
    secret: String,
}

impl Hook {
    async fn live(b: &Bench, config: Value) -> Self {
        let id = b
            .live(json!({
                "nodes":[node("in","trigger",config),node("done","end",json!({}))],
                "edges":lines("in>done")
            }))
            .await;
        let setup = b.op("workflows.hook_secret", json!({"workflow_id":id,"node_id":"in"})).await;
        Self {
            app: chausar_workflows::Hooks.routes(&b.k),
            path: setup["path"].as_str().unwrap().into(),
            secret: setup["secret"].as_str().unwrap().into(),
        }
    }

    async fn post(&self, headers: &[(&str, String)], body: &[u8]) -> (u16, Value) {
        let mut request = Request::post(&self.path);
        for (key, value) in headers {
            request = request.header(*key, value);
        }
        let response =
            self.app.clone().oneshot(request.body(Body::from(body.to_vec())).unwrap()).await.unwrap();
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    fn standard(&self, id: &str, at: i64, body: &[u8], svix: bool) -> Headers {
        let names = if svix {
            ["svix-id", "svix-timestamp", "svix-signature"]
        } else {
            ["webhook-id", "webhook-timestamp", "webhook-signature"]
        };
        let key = if svix {
            STANDARD.decode(self.secret.strip_prefix("whsec_").unwrap()).unwrap()
        } else {
            self.secret.as_bytes().to_vec()
        };
        let mut mac = Hmac::<Sha256>::new_from_slice(&key).unwrap();
        mac.update(format!("{id}.{at}.").as_bytes());
        mac.update(body);
        let tag = STANDARD.encode(mac.finalize().into_bytes());
        vec![
            (names[0], id.into()),
            (names[1], at.to_string()),
            (names[2], format!("v1,{} v1,{tag}", STANDARD.encode([0; 32]))),
        ]
    }

    async fn github(&self, payload: &Value, delivery: &str, form: bool) -> (u16, Value) {
        let (content, body) = if form {
            let url = reqwest::Url::parse_with_params(
                "https://example.invalid/",
                &[("payload", payload.to_string())],
            )
            .unwrap();
            ("application/x-www-form-urlencoded; charset=utf-8", url.query().unwrap().to_owned())
        } else {
            ("application/json", serde_json::to_string_pretty(payload).unwrap())
        };
        let mut mac = Hmac::<Sha256>::new_from_slice(self.secret.as_bytes()).unwrap();
        mac.update(body.as_bytes());
        let tag = hex::encode(mac.finalize().into_bytes());
        self.post(
            &[
                ("content-type", content.into()),
                ("x-github-event", "issues".into()),
                ("x-github-delivery", delivery.into()),
                ("x-hub-signature-256", format!("sha256={tag}")),
            ],
            body.as_bytes(),
        )
        .await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn standard_authenticates_raw_bytes_and_reserves_the_signed_id_across_retries() {
    let b = Bench::new().await;
    let hook =
        Hook::live(&b, json!({"on":"webhook","check":"signature","only":[{"path":"type","equals":"sale"}]}))
            .await;
    let now = b.k.now() / 1000;
    let body = b"{ \"type\": \"sale\" }\n";
    let mut headers = hook.standard("msg_1", now, body, false);
    headers.push(("x-chausar-delivery", "unsigned".into()));
    for drift in [-301, 301] {
        assert_eq!(hook.post(&hook.standard("msg_1", now + drift, body, false), body).await.0, 401);
    }
    for index in 0..3 {
        let mut missing = headers.clone();
        missing.remove(index);
        assert_eq!(hook.post(&missing, body).await.0, 401);
        let mut repeated = headers.clone();
        repeated.push(headers[index].clone());
        assert_eq!(hook.post(&repeated, body).await.0, 401);
        let mut changed = headers.clone();
        changed[index].1 = ["msg_2".into(), (now + 1).to_string(), "v1,invalid".into()][index].clone();
        assert_eq!(hook.post(&changed, body).await.0, 401);
    }
    for extra in [
        ("svix-id", "msg_1"),
        ("stripe-signature", "bad"),
        ("authorization", "Bearer bad"),
        ("x-hub-signature-256", "bad"),
        ("x-chausar-signature", "bad"),
    ] {
        let mut mixed = headers.clone();
        mixed.push((extra.0, extra.1.into()));
        assert_eq!(hook.post(&mixed, body).await.0, 401);
    }
    assert_eq!(hook.post(&headers, br#"{"type":"sale"}"#).await.0, 401);
    let other = br#"{"type":"return"}"#;
    assert_eq!(hook.post(&hook.standard("msg_1", now, other, false), other).await.1["filtered"], true);
    assert!(b.sql("SELECT key FROM workflow_fires").is_empty());
    let (first, second) = tokio::join!(hook.post(&headers, body), hook.post(&headers, body));
    assert!(matches!((first.0, second.0), (202, 200) | (200, 202)));
    let mut retry = hook.standard("msg_1", now + 1, body, true);
    retry.push(("idempotency-key", "different".into()));
    assert_eq!(hook.post(&retry, body).await.1["duplicate"], true);
    let mut next = hook.standard("msg_2", now - 300, body, true);
    next.push(("x-chausar-delivery", "unsigned".into()));
    assert_eq!(hook.post(&next, body).await.0, 202);
    let inputs = b.sql("SELECT input FROM workflow_runs");
    assert_eq!(inputs.len(), 2);
    for input in inputs {
        assert!(!input.contains("signature") && !input.contains(&hook.secret));
        assert_eq!(serde_json::from_str::<Value>(&input).unwrap()["body"]["type"], "sale");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_custom_key_cannot_replace_signed_identity_and_partial_proofs_never_downgrade() {
    let b = Bench::new().await;
    let hook =
        Hook::live(&b, json!({"on":"webhook","check":"signature","dedupe":"{{ trigger.body.order }}"})).await;
    let now = b.k.now() / 1000;
    for (id, order, status) in [("msg_a", "a", 202), ("msg_a", "b", 200), ("msg_b", "a", 200)] {
        let body = json!({"order":order}).to_string();
        assert_eq!(
            hook.post(&hook.standard(id, now, body.as_bytes(), false), body.as_bytes()).await.0,
            status
        );
    }
    let secret = Hook::live(&b, json!({"on":"webhook"})).await;
    let mut partial =
        vec![("authorization", format!("Bearer {}", secret.secret)), ("webhook-timestamp", now.to_string())];
    assert_eq!(secret.post(&partial, b"{}").await.0, 401);
    partial[1] = ("svix-signature", "bad".into());
    assert_eq!(secret.post(&partial, b"{}").await.0, 401);
    assert_eq!(b.sql("SELECT id FROM workflow_runs").len(), 1);

    // Lossy UTF-8 decoding produces the same text for these distinct byte strings.
    let signed = hook.standard("msg_raw", now, b"\xff", false);
    assert_eq!(hook.post(&signed, b"\xfe").await.0, 401);
    assert_eq!(hook.post(&signed, b"\xff").await.0, 202);
}

#[tokio::test(flavor = "multi_thread")]
async fn github_pull_request_filters_use_the_signed_head_and_keep_nested_fields() {
    let b = Bench::new().await;
    let hook = Hook::live(
        &b,
        json!({"on":"webhook","check":"body_signature","only":[
            {"path":"event","equals":"pull_request"},{"path":"repository","equals":"sample/shop"},
            {"path":"pull_request","equals":"42"},{"path":"branch","equals":"fix/shipping"},
            {"path":"from","equals":"jay"},{"path":"action","equals":"opened"},
            {"path":"sender.type","equals":"User"}
        ]}),
    )
    .await;
    let payload = json!({"action":"opened","repository":{"full_name":"sample/shop"},
        "sender":{"login":"jay","type":"User"},"pull_request":{"number":42,
            "head":{"ref":"fix/shipping"},"base":{"ref":"main"},"title":"Box + label & tape"}});
    for (path, value) in [
        ("/repository/full_name", json!("other/shop")),
        ("/pull_request/number", json!(142)),
        ("/pull_request/head/ref", json!("fix/shipping-old")),
        ("/sender/type", json!("Bot")),
    ] {
        let mut wrong = payload.clone();
        *wrong.pointer_mut(path).unwrap() = value;
        assert_eq!(hook.github(&wrong, "delivery", false).await.1["filtered"], true);
    }
    assert_eq!(hook.github(&payload, "delivery", true).await.0, 202);
    assert_eq!(hook.github(&payload, "renamed", true).await.1["duplicate"], true);
    let inputs = b.sql("SELECT input FROM workflow_runs");
    assert_eq!(inputs.len(), 1);
    assert_eq!(serde_json::from_str::<Value>(&inputs[0]).unwrap()["body"], payload);
}

#[tokio::test(flavor = "multi_thread")]
async fn github_ci_rejects_fork_branches_and_counts_each_workflow_attempt_once() {
    let b = Bench::new().await;
    let hook = Hook::live(
        &b,
        json!({"on":"webhook","check":"body_signature","only":[
            {"path":"event","equals":"workflow_run"},{"path":"repository","equals":"sample/shop"},
            {"path":"workflow","equals":".github/workflows/ci.yml"},{"path":"branch","equals":"main"},
            {"path":"trigger","equals":"push"},{"path":"result","equals":"failure"},
            {"path":"pull_request","equals":"9"}
        ]}),
    )
    .await;
    let mut payload = json!({"repository":{"id":5,"full_name":"sample/shop"},"action":"completed",
        "branch":"main","result":"failure","workflow_run":{"id":10,"run_attempt":1,
            "name":"Checks","path":".github/workflows/ci.yml","event":"push","conclusion":"failure",
            "head_branch":"main","head_repository":{"id":5},"pull_requests":[{"number":7},{"number":9}]}});
    for (field, wrong) in [
        ("head_repository", json!({"id":6})),
        ("head_repository", Value::Null),
        ("head_branch", json!("main-old")),
        ("conclusion", json!("success")),
        ("event", json!("pull_request")),
        ("path", json!("ci.yml")),
        ("pull_requests", json!([{"number":9,"head":{"repo":null}}])),
    ] {
        let mut bad = payload.clone();
        bad["workflow_run"][field] = wrong;
        assert_eq!(hook.github(&bad, "d1", false).await.1["filtered"], true, "{field}");
    }
    assert_eq!(hook.github(&payload, "d1", false).await.0, 202);
    payload["workflow_run"]["updated_at"] = json!("2026-01-01T12:00:00Z");
    assert_eq!(hook.github(&payload, "d2", false).await.1["duplicate"], true);
    payload["workflow_run"]["run_attempt"] = json!(2);
    assert_eq!(hook.github(&payload, "d3", false).await.0, 202);
    assert_eq!(b.sql("SELECT id FROM workflow_runs").len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn github_jobs_and_nested_check_suites_require_consistent_branch_provenance() {
    let b = Bench::new().await;
    let hook = Hook::live(
        &b,
        json!({"on":"webhook","check":"body_signature","only":[
            {"path":"branch","equals":"main"},{"path":"result","equals":"failure"},
            {"path":"repository","equals":"sample/shop"}
        ]}),
    )
    .await;
    let mut job = json!({"repository":{"full_name":"sample/shop"},
        "workflow_job":{"head_branch":"main","conclusion":"failure"}});
    assert_eq!(hook.github(&job, "job", false).await.1["filtered"], true);
    job["workflow_job"]["head_repository"] = json!({"full_name":"sample/SHOP"});
    assert_eq!(hook.github(&job, "job", false).await.0, 202);
    let mut check = json!({"repository":{"id":5,"full_name":"sample/shop"},
        "check_run":{"conclusion":"failure","check_suite":{"head_branch":"main",
            "pull_requests":[{"number":42,"head":{"repo":{"id":9}}}]}}});
    assert_eq!(hook.github(&check, "check", false).await.1["filtered"], true);
    check["check_run"]["check_suite"]["pull_requests"][0]["head"]["repo"]["id"] = json!(5);
    assert_eq!(hook.github(&check, "check", false).await.0, 202);
    assert_eq!(b.sql("SELECT id FROM workflow_runs").len(), 2);
}
