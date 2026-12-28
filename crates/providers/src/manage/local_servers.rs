//! The owner's explicit, credential-free check of the two default local endpoints.

use crate::{
    models::{compatible, http},
    runtime::ModelInfo,
};
use chausar_kernel::{Code, Ctx, Error, Result};
use reqwest::StatusCode;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Scan {}

#[derive(Clone, Copy)]
struct Target {
    name: &'static str,
    port: u16,
}

const OLLAMA: Target = Target { name: "Ollama", port: 11434 };
const LM_STUDIO: Target = Target { name: "LM Studio", port: 1234 };

#[derive(Debug, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Status {
    Available,
    KeyRequired,
    Unavailable,
    InvalidList,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct LocalServer {
    name: String,
    base_url: String,
    status: Status,
    models: Vec<ModelInfo>,
}

pub(super) async fn scan(c: &Ctx, _: Scan) -> Result<Vec<LocalServer>> {
    scan_targets(c, OLLAMA, LM_STUDIO).await
}

async fn scan_targets(c: &Ctx, ollama: Target, studio: Target) -> Result<Vec<LocalServer>> {
    require_owner(c)?;
    let (ollama, studio) = tokio::join!(probe(ollama), probe(studio));
    Ok(vec![ollama, studio])
}

fn require_owner(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() || c.is_optional_fetch() {
        return Err(Error::new(Code::Denied, "Only the host owner can look for local model servers."));
    }
    Ok(())
}

async fn probe(target: Target) -> LocalServer {
    let mut result = LocalServer {
        name: target.name.into(),
        base_url: format!("http://127.0.0.1:{}/v1", target.port),
        status: Status::Unavailable,
        models: Vec::new(),
    };
    // No proxy, redirects, retries, saved keys or settings. Only a GET to a fixed numeric loopback.
    if let Ok(response) = http::one_request_client(true)
        .get(format!("{}/models", result.base_url))
        .header(reqwest::header::ACCEPT, "application/json")
        .timeout(Duration::from_secs(2))
        .send()
        .await
    {
        match response.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => result.status = Status::KeyRequired,
            status if status.is_success() => match compatible::read(response, None, 200).await {
                Ok(models) => {
                    result.models = models;
                    result.status = Status::Available;
                }
                Err(_) => result.status = Status::InvalidList,
            },
            _ => {}
        }
    }
    result
}

#[cfg(test)]
mod tests;
