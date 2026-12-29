//! Every model API against a local server that speaks its wire format, good days and bad.

mod support;

use async_trait::async_trait;
use chausar_kernel::{Code, Error, Result, ToolSpec};
use chausar_providers::backend::*;
use chausar_providers::models::{Api, Kind};
use chausar_providers::runtime::*;
use chausar_providers::testkit::{Tools, request};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use support::api::*;
use support::{collect, streamed, until};

const ALL: [Kind; 4] = [Kind::OpenAi, Kind::OpenRouter, Kind::Anthropic, Kind::Gemini];
fn model(k: Kind) -> &'static str {
    match k {
        Kind::OpenAi => "gpt-6.2-sol",
        Kind::Anthropic => "claude-opus-5-5",
        Kind::Gemini => "gemini-4-neon",
        _ => "acme/large",
    }
}
/// The list of models as each provider sends it, under the path it is asked at.
fn with_models(s: Server, k: Kind) -> Server {
    let yes = || json!({ "supported": true });
    match k {
        Kind::OpenAi => s.page("/models", 200, json!({ "object": "list", "data": [
            { "id": "gpt-6.2-sol", "object": "model", "created": 3 }, { "id": "text-embedding-3-large", "object": "model", "created": 9 }
        ] })),
        Kind::Anthropic => s.page("/v1/models?limit=1000", 200, json!({ "has_more": false, "data": [{
            "id": "claude-opus-5-5", "display_name": "Claude Opus 5.5", "max_input_tokens": 1_000_000, "max_tokens": 128_000,
            "capabilities": {
                "image_input": yes(), "structured_outputs": yes(),
                "thinking": { "supported": true, "types": { "adaptive": yes(), "enabled": { "supported": false } } },
                "effort": { "supported": true, "low": yes(), "medium": yes(), "high": yes(), "xhigh": yes(), "max": yes() }
            }
        }] })),
        Kind::Gemini => s
            .page("/v1beta/models?pageSize=1000", 200, json!({ "nextPageToken": "p2", "models": [
                { "name": "models/gemini-embedding-2", "supportedGenerationMethods": ["embedContent"] }
            ] }))
            .page("/v1beta/models?pageSize=1000&pageToken=p2", 200, json!({ "models": [{
                "name": "models/gemini-4-neon", "displayName": "Gemini 4 Neon", "inputTokenLimit": 1_048_576,
                "outputTokenLimit": 65_536, "supportedGenerationMethods": ["generateContent"], "thinking": true
            }] })),
        _ => s.page("/key", 200, json!({ "data": { "label": "x", "limit_remaining": 3 } })).page("/models", 200, json!({ "data": [{
            "id": "acme/large", "name": "Acme: Large", "context_length": 200_000,
            "architecture": { "input_modalities": ["text", "image"] }, "top_provider": { "max_completion_tokens": 8000 },
            "supported_parameters": ["tools", "reasoning", "structured_outputs"]
        }] })),
    }
}
async fn server(k: Kind, turns: &[Turn<'_>]) -> Server {
    with_models(Server::start(turns.iter().map(|t| Say::Stream(speak(k, t))).collect()).await, k)
}
/// The part of a request that holds the conversation.
fn talk(k: Kind, body: &Value) -> Vec<Value> {
    let key = if matches!(k, Kind::OpenAi | Kind::Gemini) { "input" } else { "messages" };
    body[key].as_array().cloned().unwrap_or_default()
}

/// Two tools that only finish when both are running.
struct Together(tokio::sync::Barrier);
#[async_trait]
impl ToolHost for Together {
    async fn tools(&self) -> Result<Vec<ToolSpec>> {
        let city =
            json!({ "type": "object", "properties": { "city": { "type": "string" } }, "required": ["city"] });
        Tools::default()
            .with("weather.today", "Weather in a city.", city.clone(), |_| Ok(Value::Null))
            .with("city.people", "People in a city.", city, |_| Ok(Value::Null))
            .tools()
            .await
    }
    async fn call(&self, name: &str, input: Value) -> Result<Value> {
        let both = tokio::time::timeout(Duration::from_secs(5), self.0.wait()).await;
        both.map_err(|_| Error::internal("the calls did not run side by side"))?;
        match name {
            "weather.today" => Ok(json!({ "sky": "violet drizzle", "city": input["city"] })),
            _ => Err(Error::not_found("city", "Xyz").recovery("Check the name.")),
        }
    }
}

#[tokio::test]
async fn every_provider_streams_thinks_and_runs_tools_side_by_side() {
    let dir = tempfile::tempdir().unwrap();
    // By hand from the published prices, request by request. OpenRouter says it itself.
    let costs = [2340, 600, 4680, 3510];
    for (k, cost) in ALL.into_iter().zip(costs) {
        let round = calls(
            "Checking both, één moment.",
            &[("c1", "weather__today", r#"{"city":"Zürich"}"#), ("c2", "city__people", r#"{"city":"Xyz"}"#)],
        );
        let s = server(k, &[round, says("Violet drizzle in Zürich.")]).await;
        let api = s.api(k).as_official();
        let (req, _steer) =
            request("How is Zürich?", dir.path(), Arc::new(Together(tokio::sync::Barrier::new(2))));
        let (tx, seen) = collect();
        let end = api.turn(req, tx).await.unwrap_or_else(|e| panic!("{k:?}: {e:?}"));

        assert_eq!(end.text, "Violet drizzle in Zürich.", "{k:?}");
        assert_eq!(end.model.as_deref(), Some(model(k)));
        assert_eq!(
            (end.usage.input_tokens, end.usage.cached_tokens, end.usage.output_tokens),
            (2200, 1400, 60),
            "{k:?}"
        );
        assert_eq!(end.usage.context_tokens, Some(1210), "{k:?}");
        assert_eq!(end.usage.cost_micros, Some(cost), "{k:?}");

        tokio::task::yield_now().await;
        let seen = seen.lock().unwrap().clone();
        assert_eq!(streamed(&seen), "Checking both, één moment.Violet drizzle in Zürich.", "{k:?}");
        assert!(
            seen.iter().any(|e| matches!(e, TurnEvent::Thinking { text, .. } if text.starts_with("Let me"))),
            "{k:?}"
        );
        let started: Vec<_> = seen
            .iter()
            .filter_map(|e| {
                if let TurnEvent::ToolStarted { name, input, .. } = e {
                    Some((name.as_str(), input.clone()))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(started[0], ("weather.today", json!({ "city": "Zürich" })), "{k:?}");
        let ended: Vec<_> = seen
            .iter()
            .filter_map(|e| {
                if let TurnEvent::ToolEnded { call, ok, .. } = e { Some((call.as_str(), *ok)) } else { None }
            })
            .collect();
        assert!(ended.contains(&("c1", true)) && ended.contains(&("c2", false)), "{k:?}: {ended:?}");
        let whole: Vec<_> = seen
            .iter()
            .filter_map(|e| {
                if let TurnEvent::Text { text, last, .. } = e { Some((text.as_str(), *last)) } else { None }
            })
            .collect();
        assert_eq!(
            whole,
            [("Checking both, één moment.", false), ("Violet drizzle in Zürich.", true)],
            "{k:?}"
        );

        // The second request is the first one, then the model's reply exactly as it came, then both
        // results in the order asked.
        let requests = s.bodies();
        let (a, b) = (talk(k, &requests[0]), talk(k, &requests[1]));
        assert_eq!(a, b[..a.len()], "{k:?}: the conversation may only grow");
        let added = serde_json::to_string(&b[a.len()..]).unwrap();
        assert!(added.contains("sealed=="), "{k:?}: signed thinking has to go back: {added}");
        let (one, two) = (added.find("violet drizzle").unwrap(), added.find("Check the name.").unwrap());
        assert!(one < two, "{k:?}");
        assert_eq!(requests[0]["tools"], requests[1]["tools"], "{k:?}");
        let names = requests[0]["tools"].to_string();
        assert!(
            names.contains("weather__today") && !names.contains("weather.today"),
            "{k:?}: dots are not allowed"
        );
    }
}

#[tokio::test]
async fn each_request_follows_its_providers_rules() {
    let dir = tempfile::tempdir().unwrap();
    for k in ALL {
        let round = calls("", &[("c1", "ping", "{}")]);
        let s = server(k, &[round, says("ok")]).await;
        let tools =
            Tools::default().with("ping", "Ping.", json!({ "type": "object" }), |_| Ok(json!("pong")));
        let (mut req, _steer) = request("Ping it", dir.path(), Arc::new(tools));
        req.history = vec![
            Past { from_agent: true, text: "Good morning.".into() },
            Past { from_agent: false, text: "Morning".into() },
        ];
        req.effort = Some(Effort::Max);
        s.api(k).as_official().turn(req, collect().0).await.unwrap();
        let seen = s.seen.lock().unwrap().clone();
        let (h, b, b2) = (&seen[0].headers, &seen[0].body, &seen[1].body);
        assert_eq!(b["stream"], true);
        if k != Kind::Anthropic {
            assert!(b.get("cache_control").is_none());
            assert!(b.get("prompt_cache_retention").is_none());
            assert!(b.get("cachedContent").is_none());
        }
        match k {
            Kind::OpenAi => {
                assert_eq!(seen[0].path, "/responses");
                assert_eq!(h["authorization"], format!("Bearer {KEY}"));
                assert_eq!(b["store"], false);
                assert_eq!(b["include"], json!(["reasoning.encrypted_content"]));
                assert_eq!(b["reasoning"], json!({ "effort": "xhigh", "summary": "auto" }));
                assert_eq!(b["input"][0]["role"], "developer");
                assert_eq!(
                    b["input"][2]["content"][0],
                    json!({ "type": "output_text", "text": "Good morning." })
                );
                assert_eq!(b["tools"][0]["parameters"]["properties"], json!({}));
                assert_eq!(b2["input"][6]["phase"], Value::Null, "no text was said");
                assert_eq!(
                    b2["input"][7],
                    json!({ "type": "function_call_output", "call_id": "c1", "output": "pong" })
                );
            }
            Kind::Anthropic => {
                assert_eq!(seen[0].path, "/v1/messages");
                assert_eq!((h["x-api-key"].as_str(), h["anthropic-version"].as_str()), (KEY, "2026-10-21"));
                assert_eq!(b["max_tokens"], 64_000);
                assert_eq!(b["thinking"], json!({ "type": "adaptive", "display": "summarized" }));
                assert_eq!(b["output_config"]["effort"], "max");
                assert_eq!(b["cache_control"], json!({ "type": "ephemeral" }));
                assert_eq!(b["tools"][0]["eager_input_streaming"], true);
                assert_eq!(b["messages"][0]["role"], "user", "a conversation starts with the user");
                for gone in ["temperature", "top_p", "top_k", "tool_choice"] {
                    assert!(b[gone].is_null(), "{gone}");
                }
                let last = b2["messages"].as_array().unwrap().last().unwrap();
                assert_eq!(
                    last["content"][0],
                    json!({ "type": "tool_result", "tool_use_id": "c1", "content": "pong", "is_error": false })
                );
            }
            Kind::Gemini => {
                assert_eq!(seen[0].path, "/v1beta/interactions?alt=sse");
                assert_eq!(h["x-goog-api-key"], KEY);
                assert_eq!(b["store"], false);
                assert_eq!(
                    b["generation_config"],
                    json!({ "thinking_level": "high", "thinking_summaries": "auto" })
                );
                assert!(b["system_instruction"].as_str().unwrap().contains("test assistant"));
                assert_eq!(
                    b["input"][1],
                    json!({ "type": "model_output", "content": [{ "type": "text", "text": "Good morning." }] })
                );
                let steps = b2["input"].as_array().unwrap();
                assert_eq!(
                    steps[4],
                    json!({ "type": "thought", "signature": "sealed==", "summary": [{ "type": "text", "text": "Let me see" }] })
                );
                assert_eq!(steps[6]["result"], json!([{ "type": "text", "text": "pong" }]));
            }
            _ => {
                assert_eq!(seen[0].path, "/chat/completions");
                assert_eq!(b["messages"][0]["role"], "system");
                assert_eq!(b["reasoning"], json!({ "effort": "xhigh" }));
                let m = &b2["messages"][5];
                assert_eq!(
                    m["reasoning_details"],
                    json!([{ "type": "reasoning.text", "index": 0, "text": "Let me see", "signature": "sealed==" }])
                );
                assert_eq!(
                    b2["messages"][6],
                    json!({ "role": "tool", "tool_call_id": "c1", "content": "pong" })
                );
            }
        }
    }
}

#[tokio::test]
async fn pictures_and_documents_are_sent_the_way_each_provider_wants() {
    let dir = tempfile::tempdir().unwrap();
    let put = |n: &str, b: &[u8]| {
        let p = dir.path().join(n);
        std::fs::write(&p, b).unwrap();
        p
    };
    let (png, pdf, csv) =
        (put("a.png", b"PNGDATA"), put("b.pdf", b"PDFDATA"), put("c.csv", b"name,sum\nAda,3\n"));
    for k in ALL {
        let s = server(k, &[says("Seen.")]).await;
        let (mut req, _steer) = request("Look", dir.path(), Tools::none());
        req.input.push(Input::Image { path: png.clone(), mime: "image/png".into() });
        req.input.push(Input::File {
            path: pdf.clone(),
            name: "b.pdf".into(),
            mime: "application/pdf".into(),
        });
        req.input.push(Input::File { path: csv.clone(), name: "c.csv".into(), mime: "text/csv".into() });
        s.api(k).turn(req, collect().0).await.unwrap();
        let c = talk(k, &s.bodies()[0]).pop().unwrap()["content"].clone();
        let (img, doc) = ("UE5HREFUQQ==", "UERGREFUQQ==");
        match k {
            Kind::OpenAi => {
                assert_eq!(
                    c[1],
                    json!({ "type": "input_image", "image_url": format!("data:image/png;base64,{img}") })
                );
                assert_eq!(c[2]["file_data"], format!("data:application/pdf;base64,{doc}"));
            }
            Kind::Anthropic => {
                assert_eq!(
                    c[1]["source"],
                    json!({ "type": "base64", "media_type": "image/png", "data": img })
                );
                assert_eq!((&c[2]["type"], &c[2]["source"]["data"]), (&json!("document"), &json!(doc)));
            }
            Kind::Gemini => {
                assert_eq!(c[1], json!({ "type": "image", "mime_type": "image/png", "data": img }));
                assert_eq!(c[2], json!({ "type": "document", "mime_type": "application/pdf", "data": doc }));
            }
            _ => {
                assert_eq!(c[1]["image_url"]["url"], format!("data:image/png;base64,{img}"));
                assert_eq!(c[2]["file"]["filename"], "b.pdf");
            }
        }
        assert!(c[3]["text"].as_str().unwrap().contains("Ada,3"), "{k:?}");
    }
}

/// Provider, status, body, then the code and reason it becomes and how many requests it took.
type Failure = (Kind, u16, Value, Code, Option<&'static str>, usize);

#[tokio::test]
async fn each_failure_is_named_and_only_passing_ones_are_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let oai = |code: &str, m: &str| json!({ "error": { "message": m, "type": "invalid_request_error", "code": code } });
    let ant = |t: &str, m: &str| json!({ "type": "error", "error": { "type": t, "message": m } });
    let goo = |c: &str, m: &str| json!({ "error": { "code": c, "message": m } });
    use Kind::*;
    let cases: Vec<Failure> = vec![
        (
            OpenAi,
            401,
            oai("invalid_api_key", "Incorrect API key provided: sk-proj-abcdefghijklmnop1234"),
            Code::AuthRequired,
            None,
            1,
        ),
        (
            OpenAi,
            404,
            oai("model_not_found", "The model `x` does not exist"),
            Code::NotFound,
            Some("model"),
            1,
        ),
        (
            OpenAi,
            429,
            oai("insufficient_quota", "You exceeded your current quota"),
            Code::BudgetExceeded,
            None,
            1,
        ),
        (OpenAi, 429, oai("project_spend_limit_exceeded", "Limit"), Code::BudgetExceeded, None, 1),
        (
            OpenAi,
            400,
            oai("context_length_exceeded", "Your input exceeds the context window"),
            Code::InvalidInput,
            Some("context_full"),
            1,
        ),
        (OpenAi, 503, oai("server_is_overloaded", "Busy"), Code::Unavailable, None, 4),
        (OpenAi, 400, oai("invalid_value", "Invalid value for 'input'"), Code::InvalidInput, None, 1),
        (Anthropic, 401, ant("authentication_error", "invalid x-api-key"), Code::AuthRequired, None, 1),
        (
            Anthropic,
            400,
            ant("invalid_request_error", "prompt is too long: 1000001 tokens > 1000000 maximum"),
            Code::InvalidInput,
            Some("context_full"),
            1,
        ),
        (
            Anthropic,
            400,
            ant("invalid_request_error", "Your credit balance is too low to access the Anthropic API."),
            Code::BudgetExceeded,
            None,
            1,
        ),
        (Anthropic, 529, ant("overloaded_error", "Overloaded"), Code::Unavailable, None, 4),
        (Anthropic, 404, ant("not_found_error", "model: claude-x"), Code::NotFound, Some("model"), 1),
        (
            Anthropic,
            413,
            ant("request_too_large", "Request exceeds the maximum size"),
            Code::InvalidInput,
            Some("context_full"),
            1,
        ),
        (
            Gemini,
            400,
            json!([goo("INVALID_ARGUMENT", "API key not valid. Please pass a valid API key.")]),
            Code::AuthRequired,
            None,
            1,
        ),
        (Gemini, 402, goo("payment_required", "Add billing"), Code::BudgetExceeded, None, 1),
        (Gemini, 404, goo("model_not_found", "models/x is not found"), Code::NotFound, Some("model"), 1),
        (Gemini, 500, goo("api_error", "Internal"), Code::Unavailable, None, 4),
        (
            OpenRouter,
            402,
            json!({ "error": { "code": 402, "message": "Insufficient credits" } }),
            Code::BudgetExceeded,
            None,
            1,
        ),
        (
            OpenRouter,
            400,
            json!({ "error": { "code": 400, "message": "acme/x is not a valid model ID" } }),
            Code::NotFound,
            Some("model"),
            1,
        ),
        (
            OpenRouter,
            502,
            json!({ "error": { "code": 502, "message": "Provider returned error" } }),
            Code::Unavailable,
            None,
            4,
        ),
    ];
    let mut jobs = tokio::task::JoinSet::new();
    for (k, status, body, code, reason, tries) in cases {
        let dir = dir.path().to_path_buf();
        let reason = reason.map(str::to_string);
        jobs.spawn(async move {
            let s =
                with_models(Server::start(vec![]).await, k).always(Say::Fail(status, vec![], body.clone()));
            let (req, _steer) = request("Hi", &dir, Tools::none());
            let e = s.api(k).turn(req, collect().0).await.unwrap_err();
            let about = format!("{k:?} {status} {body} gave {e:?}");
            assert_eq!(e.code, code, "{about}");
            assert_eq!(e.data.as_ref().and_then(|d| d["reason"].as_str()), reason.as_deref(), "{about}");
            assert_eq!(e.data.as_ref().unwrap()["provider"], "fixture");
            assert!(e.recovery.is_some(), "{about}");
            assert!(!format!("{e:?}").contains("sk-proj"), "{about}");
            assert_eq!(s.count(), tries, "{about}");
        });
    }
    while let Some(r) = jobs.join_next().await {
        r.unwrap();
    }
}

#[tokio::test]
async fn a_short_limit_is_waited_out_and_a_long_one_is_reported_with_its_end() {
    let dir = tempfile::tempdir().unwrap();
    for k in ALL {
        let limit = |secs: &str| {
            let body = json!({ "error": { "type": "rate_limit_error", "code": "rate_limit_exceeded", "message": "Slow down" } });
            Say::Fail(429, vec![("retry-after", secs.to_string())], body)
        };
        let s =
            with_models(Server::start(vec![limit("0.2"), Say::Stream(speak(k, &says("Back.")))]).await, k);
        let (req, _steer) = request("Hi", dir.path(), Tools::none());
        assert_eq!(s.api(k).turn(req, collect().0).await.unwrap().text, "Back.", "{k:?}");

        let s = with_models(Server::start(vec![limit("3600")]).await, k);
        let (req, _steer) = request("Hi", dir.path(), Tools::none());
        let e = s.api(k).turn(req, collect().0).await.unwrap_err();
        assert_eq!((e.code, s.count()), (Code::RateLimited, 1), "{k:?}");
        let now =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let wait = e.data.unwrap()["retry_at"].as_i64().unwrap() - now;
        assert!((3_590_000..=3_600_000).contains(&wait), "{k:?}: {wait}");
    }
}

#[tokio::test]
async fn a_cut_stream_is_never_taken_for_an_answer() {
    let dir = tempfile::tempdir().unwrap();
    for k in ALL {
        // Cut right after the first half of the text: nobody sees it twice, and the whole text wins.
        let whole = speak(k, &says("The answer is four."));
        let half = whole.split("is four").next().unwrap().to_string();
        let s = with_models(Server::start(vec![Say::Cut(half.clone()), Say::Stream(whole.clone())]).await, k);
        let (req, _steer) = request("2+2", dir.path(), Tools::none());
        let (tx, seen) = collect();
        assert_eq!(s.api(k).turn(req, tx).await.unwrap().text, "The answer is four.", "{k:?}");
        tokio::task::yield_now().await;
        let seen = seen.lock().unwrap().clone();
        assert_eq!(streamed(&seen).matches("The ans").count(), 1, "{k:?}");
        assert!(
            seen.iter().any(
                |e| matches!(e, TurnEvent::Text { text, last: true, .. } if text == "The answer is four.")
            )
        );

        // A clean end of the connection without the provider's own end is just as incomplete.
        let s = with_models(Server::start(vec![]).await, k).always(Say::Stream(half));
        let (req, _steer) = request("2+2", dir.path(), Tools::none());
        let e = s.api(k).turn(req, collect().0).await.unwrap_err();
        assert_eq!((e.code, s.count()), (Code::Unavailable, 4), "{k:?}");
        assert_eq!(e.data.unwrap()["reason"], "lost", "{k:?}");
    }
}

#[tokio::test]
async fn errors_inside_a_stream_count_too() {
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        (
            Kind::OpenAi,
            json!({ "type": "response.failed", "response": { "status": "failed", "error": { "code": "context_length_exceeded", "message": "too long" } } }),
            Code::InvalidInput,
        ),
        (
            Kind::OpenAi,
            json!({ "type": "error", "error": { "type": "invalid_request_error", "code": "insufficient_quota", "message": "no" } }),
            Code::BudgetExceeded,
        ),
        (
            Kind::Anthropic,
            json!({ "type": "error", "error": { "type": "authentication_error", "message": "revoked" } }),
            Code::AuthRequired,
        ),
        (
            Kind::Gemini,
            json!({ "event_type": "error", "error": { "code": "safety", "message": "Blocked" } }),
            Code::Denied,
        ),
        (
            Kind::OpenRouter,
            json!({ "error": { "code": 402, "message": "Insufficient credits" }, "choices": [{ "delta": { "content": "" }, "finish_reason": "error" }] }),
            Code::BudgetExceeded,
        ),
    ];
    for (k, event, code) in cases {
        let s = with_models(Server::start(vec![Say::Stream(sse(&[event]))]).await, k);
        let (req, _steer) = request("Hi", dir.path(), Tools::none());
        assert_eq!(s.api(k).turn(req, collect().0).await.unwrap_err().code, code, "{k:?}");
    }
    // Overload in the middle passes: the next try gets through.
    let busy =
        sse(&[json!({ "type": "error", "error": { "type": "overloaded_error", "message": "Overloaded" } })]);
    let s = with_models(
        Server::start(vec![Say::Stream(busy), Say::Stream(speak(Kind::Anthropic, &says("Here.")))]).await,
        Kind::Anthropic,
    );
    let (req, _steer) = request("Hi", dir.path(), Tools::none());
    assert_eq!(s.api(Kind::Anthropic).turn(req, collect().0).await.unwrap().text, "Here.");
}

#[tokio::test]
async fn stopping_is_immediate_while_waiting_streaming_and_running_a_tool() {
    let dir = tempfile::tempdir().unwrap();
    struct Slow;
    #[async_trait]
    impl ToolHost for Slow {
        async fn tools(&self) -> Result<Vec<ToolSpec>> {
            Tools::default()
                .with("slow", "Slow.", json!({ "type": "object" }), |_| Ok(Value::Null))
                .tools()
                .await
        }
        async fn call(&self, _: &str, _: Value) -> Result<Value> {
            std::future::pending().await
        }
    }
    for k in ALL {
        let half = speak(k, &says("Partly there")).split("there").next().unwrap().to_string();
        let tool = Say::Stream(speak(k, &calls("On it", &[("c1", "slow", "{}")])));
        for say in [Say::Hang(String::new()), Say::Hang(half), tool] {
            let s = with_models(Server::start(vec![say]).await, k);
            let api = Arc::new(s.api(k));
            let (req, _steer) = request("Go", dir.path(), Arc::new(Slow));
            let cancel = req.cancel.clone();
            let run = tokio::spawn(async move { api.turn(req, collect().0).await });
            until("the request", 5, || s.count() == 1).await;
            tokio::time::sleep(Duration::from_millis(60)).await;
            let start = std::time::Instant::now();
            cancel.cancel();
            assert_eq!(run.await.unwrap().unwrap_err().code, Code::Cancelled, "{k:?}");
            assert!(start.elapsed() < Duration::from_millis(500), "{k:?}");
        }
    }
}

#[tokio::test]
async fn steering_goes_in_between_rounds_and_is_never_lost() {
    let dir = tempfile::tempdir().unwrap();
    for k in ALL {
        let s =
            server(k, &[calls("", &[("c1", "look", "{}")]), says("Green then."), says("And small.")]).await;
        let (steer, rx) = tokio::sync::mpsc::channel(8);
        let first = steer.clone();
        // Arrives while the tool runs.
        let tools = Tools::default().with("look", "Look.", json!({ "type": "object" }), move |_| {
            first.try_send(vec![Input::Text { text: "Make it green".into() }]).unwrap();
            Ok(json!("seen"))
        });
        let (mut req, _) = request("Paint it", dir.path(), Arc::new(tools));
        req.steer = rx;
        let (tx, mut events) = tokio::sync::mpsc::channel(64);
        let late = steer.clone();
        // Arrives while the answer is being written, so the turn goes on.
        tokio::spawn(async move {
            while let Some(e) = events.recv().await {
                if matches!(&e, TurnEvent::TextDelta { text, .. } if text.starts_with("Green")) {
                    late.try_send(vec![Input::Text { text: "And small".into() }]).unwrap();
                }
            }
        });
        let mut receipts = None;
        let end = s.api(k).turn_tracked(req, tx, &mut receipts).await.unwrap();
        let receipts = receipts.unwrap();
        let bodies = s.bodies();
        let n = bodies.len();
        assert!(talk(k, &bodies[1]).last().unwrap().to_string().contains("Make it green"), "{k:?}");
        // Depending on timing it became another round or was handed back. Never neither.
        let heard = n == 3 && talk(k, &bodies[2]).last().unwrap().to_string().contains("And small");
        assert!(receipts.confirmed(0));
        assert_eq!(receipts.confirmed(1), heard);
        assert!(heard || !end.leftover.is_empty(), "{k:?}: {n} requests, {:?}", end.leftover);
        assert!(steer.try_send(vec![]).is_err(), "{k:?}: the turn is over");
    }
}

#[tokio::test]
async fn answers_fit_the_schema_or_say_they_do_not() {
    let dir = tempfile::tempdir().unwrap();
    let schema = json!({ "type": "object", "properties": { "total": { "type": "integer" }, "note": { "type": "string" } }, "required": ["total"] });
    for k in ALL {
        // Wrong once, then right.
        let s = server(k, &[says("About twelve."), says(r#"{"total":12,"note":null}"#)]).await;
        let (mut req, _steer) = request("Add up", dir.path(), Tools::none());
        req.output_schema = Some(schema.clone());
        let end = s.api(k).turn(req, collect().0).await.unwrap();
        assert_eq!(end.data, Some(json!({ "total": 12 })), "{k:?}");
        let bodies = s.bodies();
        let b = &bodies[0];
        let sent = match k {
            Kind::OpenAi => &b["text"]["format"]["schema"],
            Kind::Anthropic => &b["output_config"]["format"]["schema"],
            Kind::Gemini => &b["response_format"]["schema"],
            _ => &b["response_format"]["json_schema"]["schema"],
        };
        assert_eq!(sent["required"], json!(["total", "note"]), "{k:?}: {b}");
        assert!(talk(k, &bodies[1]).last().unwrap().to_string().contains("not JSON"), "{k:?}");

        // Wrong twice: no data, and no pretending.
        let s = server(k, &[says("Twelve."), says("Twelve, really.")]).await;
        let (mut req, _steer) = request("Add up", dir.path(), Tools::none());
        req.output_schema = Some(schema.clone());
        let end = s.api(k).turn(req, collect().0).await.unwrap();
        assert_eq!((end.data, end.text.as_str()), (None, "Twelve, really."), "{k:?}");
    }
}

#[tokio::test]
async fn a_simpler_server_gets_a_simpler_request() {
    let dir = tempfile::tempdir().unwrap();
    let no = |m: &str| {
        Say::Fail(400, vec![], json!({ "error": { "message": m, "type": "invalid_request_error" } }))
    };
    let s = Server::start(vec![
        no("Unrecognized request argument supplied: reasoning_effort"),
        no("'response_format.type' must be 'text'"),
        no("Unknown field: stream_options"),
        Say::Stream(speak(Kind::Compatible, &says(r#"{"n":1}"#))),
    ])
    .await;
    let (mut req, _steer) = request("One", dir.path(), Tools::none());
    req.model = Some("tiny".into());
    req.output_schema =
        Some(json!({ "type": "object", "properties": { "n": { "type": "integer" } }, "required": ["n"] }));
    let end = s.api(Kind::Compatible).turn(req, collect().0).await.unwrap();
    assert_eq!(end.data, Some(json!({ "n": 1 })));
    let last = s.bodies().pop().unwrap();
    for gone in ["reasoning_effort", "response_format", "stream_options"] {
        assert!(last[gone].is_null(), "{gone}");
    }
    assert!(last["messages"].to_string().contains("JSON Schema"), "told in words instead");
}

#[tokio::test]
async fn broken_cut_off_and_unknown_calls_are_never_run() {
    let dir = tempfile::tempdir().unwrap();
    for k in ALL {
        let mut cut = calls("", &[("c3", "pay", r#"{"to":"Ada"}"#)]);
        cut.stop = Some("cut");
        let s = server(
            k,
            &[calls("", &[("c1", "pay", r#"{"to":"#), ("c2", "fly", "{}")]), cut, says("I could not.")],
        )
        .await;
        let ran = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let r = ran.clone();
        let tools = Tools::default().with("pay", "Pay.", json!({ "type": "object" }), move |_| {
            r.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Value::Null)
        });
        let (req, _steer) = request("Pay Ada", dir.path(), Arc::new(tools));
        assert_eq!(s.api(k).turn(req, collect().0).await.unwrap().text, "I could not.", "{k:?}");
        assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 0, "{k:?}");
        let bodies = s.bodies();
        let told = bodies[2].to_string();
        for why in ["not a valid JSON object", "no tool with that name", "cut off at the output limit"] {
            assert!(told.contains(why), "{k:?}: {why}");
        }
    }
}

#[tokio::test]
async fn a_refusal_is_an_error_even_with_tool_calls_in_it() {
    let dir = tempfile::tempdir().unwrap();
    for k in ALL {
        let mut t = calls("No.", &[("c1", "pay", "{}")]);
        t.stop = Some("refusal");
        let s = server(k, &[t]).await;
        let tools =
            Tools::default().with("pay", "Pay.", json!({ "type": "object" }), |_| panic!("must not run"));
        let (req, _steer) = request("Do it", dir.path(), Arc::new(tools));
        let e = s.api(k).turn(req, collect().0).await.unwrap_err();
        assert_eq!((e.code, e.data.unwrap()["reason"].as_str()), (Code::Denied, Some("refused")), "{k:?}");
    }
}

#[tokio::test]
async fn a_model_that_goes_round_in_circles_is_made_to_answer() {
    let dir = tempfile::tempdir().unwrap();
    let k = Kind::Anthropic;
    let again = Say::Stream(speak(k, &calls("", &[("c1", "look", "{}")])));
    let mut script = vec![again; 99];
    script.push(Say::Stream(speak(k, &says("Stopped looking."))));
    let s = with_models(Server::start(script).await, k);
    let tools = Tools::default().with("look", "Look.", json!({ "type": "object" }), |_| Ok(json!("nothing")));
    let (req, _steer) = request("Find it", dir.path(), Arc::new(tools));
    assert_eq!(s.api(k).turn(req, collect().0).await.unwrap().text, "Stopped looking.");
    let last = s.bodies().pop().unwrap();
    assert_eq!((s.count(), &last["tool_choice"]), (100, &json!({ "type": "none" })));
}

#[tokio::test]
async fn a_conversation_that_no_longer_fits_is_condensed_and_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    for k in [Kind::Anthropic, Kind::Gemini, Kind::OpenRouter] {
        let mut big = calls("", &[("c1", "look", "{}")]);
        big.input = [1_000_000, 0, 0];
        let s = server(k, &[big, says("NOTES: the safe is behind the map."), says("Behind the map.")]).await;
        let tools = Tools::default()
            .with("look", "Look.", json!({ "type": "object" }), |_| Ok(json!("a very long page")));
        let (req, steer) = request("Where is the safe?", dir.path(), Arc::new(tools));
        let correction = "Use the new map, sheet B, source-912.";
        steer.send(vec![Input::Text { text: correction.into() }]).await.unwrap();
        let (tx, seen) = collect();
        assert_eq!(s.api(k).turn(req, tx).await.unwrap().text, "Behind the map.", "{k:?}");
        let b = s.bodies();
        let last = serde_json::to_string(&talk(k, &b[2])).unwrap();
        assert!(!serde_json::to_string(&talk(k, &b[1])).unwrap().contains(correction));
        assert_eq!(last.matches(correction).count(), 1, "{k:?}");
        assert!(last.contains("Where is the safe?") && last.contains("NOTES"), "{k:?}");
        assert!(!last.contains("a very long page") && !last.contains("sealed=="), "{k:?}");
        tokio::task::yield_now().await;
        assert!(!streamed(&seen.lock().unwrap()).contains("NOTES"), "{k:?}: notes are not for the owner");
    }
}

#[tokio::test]
async fn a_check_proves_the_key_and_says_what_to_do_otherwise() {
    for k in ALL {
        let s = with_models(Server::start(vec![]).await, k);
        let h = s.api(k).as_official().check().await;
        assert_eq!((h.found, h.models.len()), (Found::Proven, 1), "{k:?}: {h:?}");
        assert!(h.models[0].is_default && h.models[0].id == model(k));

        let bare = Api::new("x", "Fixture", k, &s.url, Arc::new(|| Ok(None))).unwrap().as_official();
        let h = bare.check().await;
        assert_eq!((h.found, h.fix.unwrap().kind), (Found::NeedsSignIn, FixKind::EnterKey), "{k:?}");
    }
    // OpenRouter lists its models to anyone, so the key is checked on its own.
    let s = with_models(Server::start(vec![]).await, Kind::OpenRouter).page(
        "/key",
        401,
        json!({ "error": { "code": 401, "message": "User not found." } }),
    );
    let h = s.api(Kind::OpenRouter).check().await;
    assert_eq!((h.found, h.fix.unwrap().kind), (Found::NeedsSignIn, FixKind::EnterKey));
    assert!(h.reason.unwrap().contains("did not accept"));
}

#[tokio::test]
async fn local_programs_are_asked_what_their_models_can_do() {
    let s = Server::start(vec![]).await
        .page("/api/tags", 200, json!({ "models": [{ "name": "qwen4:8b", "model": "qwen4:8b", "size": 1 }, { "name": "nomic-embed-text", "model": "nomic-embed-text" }] }))
        .page("/api/ps", 200, json!({ "models": [{ "model": "qwen4:8b", "context_length": 32_768 }] }))
        .page("/api/show:qwen4:8b", 200, json!({ "capabilities": ["completion", "tools", "thinking"], "model_info": { "qwen4.context_length": 262_144 }, "parameters": "stop \"x\"\nnum_ctx 16384" }));
    let h = s.api(Kind::Ollama).check().await;
    assert_eq!((h.found, h.models.len()), (Found::Proven, 1));
    let m = &h.models[0];
    assert!(m.capabilities.tools && m.capabilities.reasoning && !m.capabilities.images);
    assert!(m.hosted.as_ref().unwrap().loaded);
    assert_eq!(m.context_window, Some(32_768), "what it is loaded with, not what it could have");

    let s = Server::start(vec![]).await.page("/api/v0/models", 200, json!({ "object": "list", "data": [
        { "id": "small", "type": "llm", "state": "not-loaded", "max_context_length": 8192 },
        { "id": "eyes", "type": "vlm", "state": "loaded", "max_context_length": 131_072, "loaded_context_length": 4096, "capabilities": ["tool_use"] },
        { "id": "vec", "type": "embeddings", "state": "loaded" }
    ] }));
    let h = s.api(Kind::LmStudio).check().await;
    assert_eq!(h.models.len(), 2);
    let eyes = h.models.iter().find(|m| m.id == "eyes").unwrap();
    assert!(eyes.is_default && eyes.capabilities.images && eyes.capabilities.tools);
    assert_eq!(eyes.context_window, Some(4096));
    assert!(eyes.hosted.as_ref().unwrap().loaded);

    // Running but empty, and not running at all.
    let s = Server::start(vec![]).await.page("/api/tags", 200, json!({ "models": [] }));
    let h = s.api(Kind::Ollama).check().await;
    assert_eq!((h.found, h.fix.unwrap().kind), (Found::Broken, FixKind::AddModel));
    let gone = Api::new("x", "Ollama", Kind::Ollama, "http://127.0.0.1:9", Arc::new(|| Ok(None))).unwrap();
    let h = gone.check().await;
    assert_eq!(h.found, Found::Broken);
    assert!(h.reason.unwrap().contains("not running"));
}

#[tokio::test]
async fn host_denial_stops_all_wire_formats_before_another_billable_round() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct Meter {
        attempts: AtomicUsize,
        acted: AtomicUsize,
    }
    #[async_trait]
    impl ToolHost for Meter {
        async fn tools(&self) -> Result<Vec<ToolSpec>> {
            Tools::default()
                .with("look", "Look.", json!({"type":"object"}), |_| Ok(Value::Null))
                .tools()
                .await
        }

        fn refused_call(&self) -> Result<()> {
            self.attempts.fetch_add(1, Ordering::SeqCst);
            self.check_usage(&Usage::default())
        }

        async fn call(&self, _: &str, _: Value) -> Result<Value> {
            self.refused_call()?;
            self.acted.fetch_add(1, Ordering::SeqCst);
            Ok(Value::Null)
        }

        fn check_usage(&self, _: &Usage) -> Result<()> {
            if self.attempts.load(Ordering::SeqCst) > 1 {
                return Err(Error::new(Code::BudgetExceeded, "Call limit reached."));
            }
            Ok(())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    for k in ALL {
        for first in ["look", "unknown"] {
            let round = calls("", &[("c1", first, "{}"), ("c2", "look", "{}")]);
            let s = server(k, &[round, says("Must not continue.")]).await;
            let meter = Arc::new(Meter::default());
            let (req, _steer) = request("Check the entries.", dir.path(), meter.clone());
            let error = s.api(k).turn(req, collect().0).await.unwrap_err();
            assert_eq!(error.code, Code::BudgetExceeded, "{k:?}");
            assert_eq!(meter.attempts.load(Ordering::SeqCst), 2);
            assert_eq!(meter.acted.load(Ordering::SeqCst), usize::from(first == "look"));
            assert_eq!(s.count(), 1);
        }
    }
}
