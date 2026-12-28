use super::tasks::Client;
use crate::devices::key_requests::with_retry_after;
use crate::guard::DirectHost;
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chausar_kernel::{Code, Error, Kernel};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Semaphore;

const MAX_WAIT_SECONDS: u64 = 600;
static WAIT_SLOTS: Semaphore = Semaphore::const_new(64);

const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submit {
    agent_id: String,
    message: String,
    #[serde(default)]
    allow_questions: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Follow {
    run_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    run_id: String,
    message: String,
    revision: String,
}

fn problem(id: &Value, code: i64, message: &str) -> Json<Value> {
    Json(json!({"jsonrpc":"2.0", "id":id, "error":{"code":code, "message":message}}))
}

fn auth() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer realm=\"chausar-mcp\"")],
        problem(&Value::Null, -32001, "Use an MCP client key."),
    )
        .into_response()
}

pub(super) async fn handle(
    State(k): State<Kernel>,
    local: Option<Extension<DirectHost>>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    if headers.contains_key(header::ORIGIN) {
        return (StatusCode::FORBIDDEN, problem(&Value::Null, -32001, "Use a local MCP client."))
            .into_response();
    }
    if local.is_none() || headers.contains_key("x-chausar-relay") {
        return auth();
    }
    let client = match Client::open(k, &headers) {
        Ok(client) => client,
        Err(e) if matches!(e.code, Code::AuthRequired | Code::NotFound) => return auth(),
        Err(e) if e.code == Code::RateLimited => {
            let body = problem(&Value::Null, -32000, "This key has made too many requests. Try again later.");
            return with_retry_after(&e, (StatusCode::TOO_MANY_REQUESTS, body).into_response());
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                problem(&Value::Null, -32603, "MCP is temporarily unavailable."),
            )
                .into_response();
        }
    };
    if headers.get("mcp-protocol-version").is_some_and(|v| !v.to_str().is_ok_and(|v| VERSIONS.contains(&v))) {
        return (StatusCode::BAD_REQUEST, problem(&Value::Null, -32600, "Unsupported MCP version."))
            .into_response();
    }
    let Json(message) = match body {
        Ok(body) => body,
        Err(e) => {
            return (e.status(), problem(&Value::Null, -32700, "Send a JSON MCP request.")).into_response();
        }
    };
    let id = &message["id"];
    let Some(method) = message["method"].as_str().filter(|_| message["jsonrpc"] == "2.0") else {
        return (StatusCode::BAD_REQUEST, problem(&Value::Null, -32600, "Invalid MCP request."))
            .into_response();
    };
    if message.get("id").is_none() {
        // A notification cannot start work, even if its method is named like a request.
        return StatusCode::ACCEPTED.into_response();
    }
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return (StatusCode::BAD_REQUEST, problem(&Value::Null, -32600, "Invalid MCP request ID."))
            .into_response();
    }

    let params = &message["params"];
    let result = match method {
        "initialize" => {
            let version = params["protocolVersion"]
                .as_str()
                .filter(|version| VERSIONS.contains(version))
                .unwrap_or(VERSIONS[0]);
            json!({
                "protocolVersion":version,
                "capabilities":{"tools":{"listChanged":false}},
                "serverInfo":{"name":"chausar-client","version":env!("CARGO_PKG_VERSION")},
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":tools()}),
        "tools/call" => match tool(&client, params).await {
            Some(Ok(value)) => json!({
                "content":[{"type":"text","text":value.to_string()}],
                "structuredContent":value,
            }),
            Some(Err(e)) if e.code == Code::AuthRequired => return auth(),
            Some(Err(e)) => {
                let message = match e.code {
                    Code::NotFound | Code::Denied => "That MCP task or agent is unavailable.",
                    Code::Conflict | Code::NotAllowedNow => "Read the task again before replying.",
                    Code::InvalidInput => "Check the agent and task message.",
                    Code::RateLimited => "This agent has reached its hourly limit for local scripts.",
                    _ => "Chausar could not complete the MCP request.",
                };
                json!({"isError":true, "content":[{"type":"text","text":message}]})
            }
            None => return problem(id, -32602, "Invalid MCP tool or arguments.").into_response(),
        },
        _ => return problem(id, -32601, "Unknown MCP method.").into_response(),
    };
    if client.current().is_err() {
        return auth();
    }
    Json(json!({"jsonrpc":"2.0", "id":id, "result":result})).into_response()
}

fn tools() -> Value {
    let wait = json!({"type":"integer","minimum":0,"maximum":MAX_WAIT_SECONDS,"default":0,
        "description":"Seconds to wait for completion or input. Zero returns immediately. Use get_task to continue waiting."});
    json!([
        {"name":"list_agents","description":"List the agents assigned to this client.",
         "inputSchema":{"type":"object","properties":{},"additionalProperties":false}},
        {"name":"submit_task","description":"Start a text task with an assigned agent. Returns the run_id, state, status and revision.",
         "inputSchema":{"type":"object","properties":{"agent_id":{"type":"string"},"message":{"type":"string"},
         "allow_questions":{"type":"boolean","default":false,"description":"Let this run ask ordinary questions."},
         "wait_seconds":wait},
         "required":["agent_id","message"],"additionalProperties":false}},
        {"name":"get_task","description":"Read your task and its revision. The final reply is in result when done.",
         "inputSchema":{"type":"object","properties":{"run_id":{"type":"string"},"wait_seconds":wait},
         "required":["run_id"],"additionalProperties":false}},
        {"name":"send_task_message","description":"Use the reviewed revision to answer an open question or start a new text-only run after completion, failure or cancellation. Follow the returned run_id.",
         "inputSchema":{"type":"object","properties":{"run_id":{"type":"string"},"message":{"type":"string"},
         "revision":{"type":"string"},"wait_seconds":wait},
         "required":["run_id","message","revision"],"additionalProperties":false}},
    ])
}

fn id_ok(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix).is_some_and(|suffix| {
        !suffix.is_empty()
            && suffix.len() <= 100
            && suffix.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

fn valid_message(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 400_000
}

async fn tool(client: &Client, params: &Value) -> Option<Result<Value, Error>> {
    let name = params["name"].as_str()?;
    let mut args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    let fields = args.as_object_mut()?;
    if name == "list_agents" {
        fields.is_empty().then_some(())?;
        return Some(client.list().await);
    }
    // Existing clients expect immediate submission and polling unless they opt in.
    let wait_seconds = match fields.remove("wait_seconds") {
        Some(value) => value.as_u64().filter(|s| *s <= MAX_WAIT_SECONDS)?,
        None => 0,
    };
    // Admit before starting work. Dropping the request releases the permit,
    // event receiver and connection guards without leaving a watcher behind.
    let _slot = if wait_seconds > 0 {
        let Some(slot) = WAIT_SLOTS.try_acquire().ok().filter(|_| client.can_follow()) else {
            return Some(Err(Error::new(Code::Unavailable, "MCP is temporarily unavailable.")));
        };
        Some(slot)
    } else {
        None
    };
    let run = match name {
        "submit_task" => {
            let Submit { agent_id, message, allow_questions } = serde_json::from_value(args).ok()?;
            if !id_ok(&agent_id, "agt_") || !valid_message(&message) {
                return None;
            }
            client.submit(agent_id, message, allow_questions).await
        }
        "get_task" => {
            let Follow { run_id } = serde_json::from_value(args).ok()?;
            id_ok(&run_id, "run_").then_some(())?;
            Ok(run_id)
        }
        "send_task_message" => {
            let Message { run_id, message, revision } = serde_json::from_value(args).ok()?;
            if !id_ok(&run_id, "run_")
                || !valid_message(&message)
                || revision.is_empty()
                || revision.len() > 64
            {
                return None;
            }
            client.reply(&run_id, message, revision).await
        }
        _ => return None,
    };
    Some(match run {
        Ok(id) => client.get(&id, wait_seconds).await,
        Err(error) => Err(error),
    })
}
