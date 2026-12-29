//! The engine talks only to a loopback server speaking the events extension.

use chausar_connect::Connect;
use chausar_kernel::{Clock, Code, Ctx, Empty, Kernel, MINUTE, Module, Op, Setup, testkit};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

#[path = "mcp_event_routines/polling.rs"]
mod polling;

#[derive(Default)]
struct Calls(std::sync::atomic::AtomicUsize);

struct Action;
#[async_trait::async_trait]
impl Module for Action {
    fn name(&self) -> &'static str {
        "fixture"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(Calls::default()));
        s.ops.add(Op::read("fixture.check", "Fixture check"), |ctx: Ctx, _: Empty| async move {
            ctx.k.ext::<Calls>().unwrap().0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(true)
        });
    }
}

fn modules() -> Vec<Box<dyn Module>> {
    vec![Box::new(Connect::with(vec![])), Box::new(Workflows), Box::new(Action)]
}

#[derive(Default)]
struct Service {
    polls: Mutex<Vec<Value>>,
    release: Notify,
    replies: Mutex<VecDeque<Value>>,
    limits: Mutex<Vec<usize>>,
    mode: Mutex<&'static str>,
}

async fn post(fixture: Arc<Service>, socket: TcpStream) {
    let mut io = BufReader::new(socket);
    let mut fields = std::collections::BTreeMap::new();
    let mut line = String::new();
    assert!(io.read_line(&mut line).await.unwrap() > 0);
    let refresh = line.starts_with("POST /token ");
    assert!(refresh || line.starts_with("POST /mcp "));
    loop {
        line.clear();
        assert!(io.read_line(&mut line).await.unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        let (k, v) = line.trim_end().split_once(':').unwrap();
        fields.insert(k.to_ascii_lowercase(), v.trim().to_owned());
    }
    let mut body = vec![0; fields["content-length"].parse().unwrap()];
    io.read_exact(&mut body).await.unwrap();
    if refresh {
        let form = std::str::from_utf8(&body).unwrap();
        assert!(form.contains("grant_type=refresh_token"));
        let result = if form.contains("refresh_token=fixture-first") {
            json!({"access_token":"fixture-b","refresh_token":"fixture-next","expires_in":180})
        } else {
            assert!(form.contains("refresh_token=fixture-next"));
            json!({"access_token":"fixture-c","expires_in":180})
        };
        respond(&mut io, "application/json", result.to_string()).await;
        return;
    }
    let input: Value = serde_json::from_slice(&body).unwrap();
    let method = input["method"].as_str().unwrap();
    let params = &input["params"];
    assert_eq!(fields["mcp-method"], method);
    assert_eq!(fields["mcp-protocol-version"], "2026-07-28");
    assert!(params["_meta"]["io.modelcontextprotocol/clientCapabilities"]["extensions"]
        ["io.modelcontextprotocol/events"].is_object());

    let result = match method {
        "server/discover" => json!({"capabilities":{"extensions":{"io.modelcontextprotocol/events":{}}}}),
        "events/list" if params["cursor"].is_null() => json!({"resultType":"complete","events":[
            {"name":"parcel.push","inputSchema":{},"delivery":["push"]}
        ], "nextCursor":"more"}),
        "events/list" => {
            assert_eq!(params["cursor"], "more");
            let mode = *fixture.mode.lock().unwrap();
            let depot = if mode == "changed" { "integer" } else { "string" };
            let mut result = json!({"resultType":"complete","events":[{"name":"parcel.created","title":"Parcel created",
                "inputSchema":{"type":"object","required":["depot"],"properties":{
                    "depot":{"type":depot,"x-mcp-header":"depot"}
                }},"delivery":["poll"]
            }]});
            if mode == "revised" {
                result["events"][0]["inputSchema"]["description"] = json!("Depot filter");
            }
            result
        }
        "events/poll" => {
            assert_eq!(fields["mcp-name"], "parcel.created");
            let mode = *fixture.mode.lock().unwrap();
            let depot = if mode == "south" { "south" } else { "north" };
            assert_eq!(fields["mcp-param-depot"], depot);
            let mut arguments = json!({"depot":depot});
            if mode == "filter" {
                arguments["filter"] = json!({"zone":1,"aisle":2});
            }
            assert_eq!(params["arguments"], arguments);
            let limit = params["maxEvents"].as_u64().unwrap() as usize;
            assert!((1..=10).contains(&limit));
            fixture.limits.lock().unwrap().push(limit);
            assert_eq!(params["maxAgeMs"], 172_800_000);
            let n = {
                let mut polls = fixture.polls.lock().unwrap();
                polls.push(params["cursor"].clone());
                polls.len()
            };
            if mode == "hold" {
                fixture.release.notified().await;
            }
            if let Some(page) = fixture.replies.lock().unwrap().pop_front() {
                page
            } else {
                let event_id = if mode == "hold" { "other-id" } else { "same-id" };
                let data = if mode == "large" {
                    json!("x".repeat(14_000))
                } else {
                    json!({"message":"Box 14", "api_token":"synthetic-value"})
                };
                json!({"resultType":"complete", "cursor":format!("opaque-{n}"), "hasMore":false,
                    "nextPollMs": if n == 1 { MINUTE + 5000 } else { 0 }, "events":[
                    {"eventId":event_id,"name":"parcel.created","timestamp":"2026-01-05T05:00:00Z","data":data},
                    {"eventId":event_id,"name":"parcel.created","timestamp":"2026-01-05T05:00:00Z","data":data}
                ]})
            }
        }
        _ => panic!("unexpected call {method}"),
    };
    let reply = if result.get("error").is_some() {
        json!({"jsonrpc":"2.0","id":input["id"],"error":result["error"]})
    } else {
        json!({"jsonrpc":"2.0","id":input["id"],"result":result})
    };
    let (kind, body) = if method == "events/list" && params["cursor"] == "more" {
        ("text/event-stream", format!(": heartbeat\r\n\r\nevent: response\r\ndata: {reply}\r\n\r\n"))
    } else {
        ("application/json", reply.to_string())
    };
    respond(&mut io, kind, body).await;
}

async fn respond(io: &mut BufReader<TcpStream>, kind: &str, body: String) {
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = io.write_all(response.as_bytes()).await;
}

async fn serve() -> (String, Arc<Service>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let service = Arc::new(Service::default());
    let fixture = service.clone();
    let task = tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(post(fixture.clone(), socket));
        }
    });
    (format!("http://{address}/mcp"), service, task)
}

async fn call(ctx: &Ctx, name: &str, input: Value) -> Value {
    ctx.call(name, input).await.unwrap_or_else(|err| panic!("{name}: {err:?}"))
}

fn counts(k: &Kernel, id: &str) -> (i64, i64) {
    k.db()
        .read(|db| {
            let logs =
                db.query_row("SELECT count(*) FROM routine_log WHERE routine_id=?", [id], |r| r.get(0))?;
            let runs =
                db.query_row("SELECT count(*) FROM workflow_runs WHERE routine_id=?", [id], |r| r.get(0))?;
            Ok((logs, runs))
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn reviewed_events_resume_with_the_cursor_and_recheck_access_before_starting() {
    let (url, service, task) = serve().await;
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(home.clone(), clock.clone(), modules());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let server = call(&c, "mcp.add", json!({"name":"Parcels","transport":{"kind":"http","url":url}})).await;
    let listed = call(&c, "mcp.event_types", json!({"id":server["id"]})).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    let event = &listed[0];
    assert_eq!(event["name"], "parcel.created");
    let found_elsewhere = k
        .ctx(chausar_kernel::Actor::Owner, Some("another-workspace"))
        .call("mcp.event_types", json!({"id":server["id"]}))
        .await
        .unwrap_err();
    assert_eq!(found_elsewhere.code, Code::NotFound);
    let mut draft = json!({
        "title":"Watch parcels", "schedule":{"every":"1m"}, "do":{"op":"fixture.check"},
        "check":{"mcp_event":{"server_id":server["id"],"name":event["name"],
            "connection":event["connection"],"definition":event["definition"], "arguments":{"depot":"north"}
        }}
    });
    assert_eq!(c.call("routines.save", draft.clone()).await.unwrap_err().code, Code::InvalidInput);
    draft["paused"] = json!(true);
    let r = call(&c, "routines.save", draft).await;
    let id = r["id"].as_str().unwrap();
    let start = json!({"id":id,"hash":r["hash"],"read":true});
    assert_eq!(c.call("routines.resume", json!({"id":id})).await.unwrap_err().code, Code::Denied);
    assert!(c.call("mcp.events_poll", json!({"id":id,"at":k.now()})).await.is_err());
    for autonomy in [
        chausar_kernel::Autonomy::Suggest,
        chausar_kernel::Autonomy::Prepare,
        chausar_kernel::Autonomy::WithinLimits,
        chausar_kernel::Autonomy::Autonomous,
    ] {
        let actor = chausar_kernel::Actor::Workflow {
            workflow_id: id.into(),
            run_id: "ordinary-run".into(),
            step: Some("check".into()),
            reach: Some(chausar_kernel::kernel::Reach {
                autonomy,
                agents: vec![],
                tools: None,
                author: None,
            }),
        };
        assert!(
            k.ctx(actor, Some(c.workspace().unwrap()))
                .call("mcp.events_poll", json!({"id":id,"at":k.now()}))
                .await
                .is_err()
        );
    }
    assert!(service.polls.lock().unwrap().is_empty());
    call(&c, "routines.resume", start.clone()).await;
    clock.advance(MINUTE + 1);
    testkit::eventually("one settled event run", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE routine_id=? AND state='done')",
                    [id],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
    let input: String = k
        .db()
        .read(
            |db| Ok(db.query_row("SELECT input FROM workflow_runs WHERE routine_id=?", [id], |r| r.get(0))?),
        )
        .unwrap();
    let input: Value = serde_json::from_str(&input).unwrap();
    assert_eq!(input["check"]["events"].as_array().unwrap().len(), 1);
    assert_eq!(input["check"]["events"][0]["data"], json!({"message":"Box 14","api_token":"[redacted]"}));
    assert!(!input.to_string().contains("opaque-"));
    assert!(!input.to_string().contains("same-id"));
    k.shutdown().await;
    drop(c);
    drop(k);

    let k = testkit::open(home, clock.clone(), modules());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    clock.advance(MINUTE);
    testkit::eventually("server delay persisted across restart", || counts(&k, id) == (2, 1)).await;
    assert_eq!(*service.polls.lock().unwrap(), [Value::Null]);
    clock.advance(MINUTE);
    testkit::eventually("replayed event skipped after restart", || counts(&k, id) == (3, 1)).await;
    assert_eq!(*service.polls.lock().unwrap(), [Value::Null, json!("opaque-1")]);

    *service.mode.lock().unwrap() = "large";
    clock.advance(MINUTE);
    testkit::eventually("oversized payload rejected", || counts(&k, id) == (4, 1)).await;
    assert_eq!(service.polls.lock().unwrap()[2], "opaque-2");

    *service.mode.lock().unwrap() = "hold";
    clock.advance(MINUTE);
    testkit::eventually("poll is in flight", || service.polls.lock().unwrap().len() == 4).await;
    assert_eq!(service.polls.lock().unwrap()[3], "opaque-2");
    call(&c, "mcp.set_enabled", json!({"id":server["id"],"enabled":false})).await;
    service.release.notify_one();
    testkit::eventually("revoked poll settled without work", || counts(&k, id) == (5, 1)).await;
    let history = call(&c, "routines.history", json!({"id":id})).await;
    assert_eq!(history[0]["outcome"], "failed");
    let saved = k.vault().get(&chausar_kernel::mcp_events::progress_key(id)).unwrap().unwrap();
    let progress: Value = serde_json::from_str(saved.expose()).unwrap();
    assert_eq!(progress["cursor"], "opaque-2");

    assert_eq!(call(&c, "routines.get", json!({"id":id})).await["state"], "paused");
    call(&c, "mcp.set_enabled", json!({"id":server["id"],"enabled":true})).await;
    assert_eq!(c.call("routines.resume", start).await.unwrap_err().code, Code::Conflict);
    assert_eq!(service.polls.lock().unwrap().len(), 4);
    k.shutdown().await;
    task.abort();
}
