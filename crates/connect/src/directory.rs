//! A deliberate owner search of the public MCP registry. Reading the directory
//! never contacts a listed service, downloads a package, or registers a tool.
use chausar_kernel::{Ctx, Effect, Error, Op, Result, Setup};
use chausar_net::{Guard, Request};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::time::Duration;
use url::Url;

#[derive(Deserialize, JsonSchema)]
struct DirectorySearch {
    query: String,
    #[serde(default)]
    cursor: Option<String>,
}
#[derive(Serialize, JsonSchema)]
struct DirectoryEntry {
    name: String,
    url: String,
    description: String,
}
#[derive(Serialize, JsonSchema)]
struct DirectoryResults {
    entries: Vec<DirectoryEntry>,
    cursor: Option<String>,
}

fn extract(value: &Value) -> Result<DirectoryResults> {
    let rows = value["servers"]
        .as_array()
        .ok_or_else(|| Error::unavailable("The tool directory returned an unreadable list."))?;
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    for row in rows {
        let meta = &row["_meta"]["io.modelcontextprotocol.registry/official"];
        if meta["status"] != "active" || meta["isLatest"] == false {
            continue;
        }
        let server = &row["server"];
        let Some(name) = server["name"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 200 && s.is_ascii() && !s.contains(char::is_control))
        else {
            continue;
        };
        for remote in server["remotes"].as_array().into_iter().flatten() {
            if remote["type"] != "streamable-http" {
                continue;
            }
            let Some(raw) = remote["url"].as_str().filter(|s| s.len() <= 1024 && !s.contains(['{', '}']))
            else {
                continue;
            };
            let Ok(url) = Url::parse(raw) else { continue };
            let Some(domain) = url.domain() else { continue };
            if url.scheme() != "https"
                || url.port().is_some()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
                || !domain.contains('.')
                || domain.ends_with(".local")
                || domain.ends_with(".localhost")
                || !seen.insert(url.to_string())
            {
                continue;
            }
            entries.push(DirectoryEntry {
                name: name.to_owned(),
                url: url.to_string(),
                description: server["description"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(240)
                    .collect(),
            });
            if entries.len() >= 100 {
                break;
            }
        }
        if entries.len() >= 100 {
            break;
        }
    }
    Ok(DirectoryResults {
        entries,
        cursor: value["metadata"]["nextCursor"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 512)
            .map(str::to_owned),
    })
}
async fn search(input: DirectorySearch) -> Result<DirectoryResults> {
    let term = input.query.trim();
    if term.is_empty()
        || term.len() > 120
        || term.contains(char::is_control)
        || input.cursor.as_ref().is_some_and(|s| s.len() > 512)
    {
        return Err(Error::invalid("Enter a short app name to search the public directory."));
    }
    let mut url =
        Url::parse("https://registry.modelcontextprotocol.io/v0.1/servers").expect("fixed registry address");
    url.query_pairs_mut()
        .append_pair("search", term)
        .append_pair("version", "latest")
        .append_pair("limit", "30");
    if let Some(cursor) = input.cursor {
        url.query_pairs_mut().append_pair("cursor", &cursor);
    }
    let mut request = Request::get(url);
    request.max_bytes = 2 * 1024 * 1024;
    request.timeout = Duration::from_secs(12);
    let answer = chausar_net::send(request, &Guard::default()).await?;
    if answer.status != 200 || answer.url.domain() != Some("registry.modelcontextprotocol.io") {
        return Err(Error::unavailable("The public tool directory did not answer. Try again later."));
    }
    let value = serde_json::from_slice(&answer.body)
        .map_err(|_| Error::unavailable("The tool directory returned an unreadable list."))?;
    extract(&value)
}
pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Fetch, "mcp.directory", "Search the public tool directory").ui_only(),
        |_: Ctx, i: DirectorySearch| async move { search(i).await },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn offers_only_active_concrete_https_tools_and_never_starts_a_program() {
        let server = |url: &str, status: &str| json!({"_meta":{"io.modelcontextprotocol.registry/official":{"status":status}},"server":{"name":"app.sample/catalog","remotes":[{"type":"streamable-http","url":url}],"packages":[{"command":"untrusted"}]}});
        let result = extract(&json!({"metadata":{"nextCursor":"next"},"servers":[
            server("https://example.org/mcp","active"),server("https://example.org/mcp","active"),
            server("https://old.example/mcp","deleted"),server("http://localhost/","active"),
            server("https://fake@a.example/mcp","active"),server("https://127.0.0.1","active"),
            server("https://example.org/{secret}","active"),server("https://example.org/?key=s","active")
        ]}))
        .unwrap();
        assert_eq!(result.cursor.as_deref(), Some("next"));
        assert_eq!(result.entries.len(), 1);
        assert_eq!(result.entries[0].url, "https://example.org/mcp");
        assert!(extract(&json!({})).is_err());
    }
}
