use super::tasks::Client;
use crate::guard::DirectHost;
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chausar_kernel::{Code, Error, Kernel};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submit {
    agent_id: String,
    message: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Follow {
    run_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {}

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
        Err(e) if e.code == Code::AuthRequired => return auth(),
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
    json!([
        {"name":"list_agents","description":"List the agents assigned to this client.",
         "inputSchema":{"type":"object","properties":{},"additionalProperties":false}},
        {"name":"submit_task","description":"Send a new text task to one assigned agent.",
         "inputSchema":{"type":"object","properties":{"agent_id":{"type":"string"},"message":{"type":"string"}},
         "required":["agent_id","message"],"additionalProperties":false}},
        {"name":"get_task","description":"Read the state and final reply of this client's own run.",
         "inputSchema":{"type":"object","properties":{"run_id":{"type":"string"}},
         "required":["run_id"],"additionalProperties":false}},
    ])
}

fn id_ok(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix).is_some_and(|suffix| {
        !suffix.is_empty()
            && suffix.len() <= 100
            && suffix.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

fn args<T: DeserializeOwned>(params: &Value) -> Option<T> {
    let value = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    value.is_object().then_some(())?;
    serde_json::from_value(value).ok()
}

async fn tool(client: &Client, params: &Value) -> Option<Result<Value, Error>> {
    match params["name"].as_str()? {
        "list_agents" => {
            args::<List>(params)?;
            Some(client.list().await)
        }
        "submit_task" => {
            let Submit { agent_id, message } = args(params)?;
            if !id_ok(&agent_id, "agt_") || message.trim().is_empty() || message.len() > 400_000 {
                return None;
            }
            Some(client.submit(agent_id, message).await)
        }
        "get_task" => {
            let Follow { run_id } = args(params)?;
            if !id_ok(&run_id, "run_") {
                return None;
            }
            Some(client.get(run_id).await)
        }
        _ => None,
    }
}
