//! `workflows.http`: one call to a web address, without a way into this computer's own network.

use crate::def::Method;
use chausar_kernel::base;
use chausar_kernel::event::NewEvent;
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, params};
use chausar_kernel::{Code, Ctx, Dispatch, Error, Ms, Result, Secret, new_id};
use chausar_net::{Guard, Url};
use futures::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

const MAX_ANSWER: usize = 2 * 1024 * 1024;
const TIME: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WebCall {
    #[serde(default)]
    pub method: Method,
    pub url: String,
    #[serde(default)]
    pub query: Map<String, Value>,
    #[serde(default)]
    pub headers: Map<String, Value>,
    /// Header name to the name of a saved web secret.
    #[serde(default)]
    pub secrets: Map<String, Value>,
    /// Sent as JSON, or as it is when it is text.
    #[serde(default)]
    pub body: Value,
    /// Same key, same call: repeating it never sends twice.
    #[serde(default)]
    pub key: Option<String>,
}
impl WebCall {
    pub(crate) fn receipt_request(&self) -> Value {
        json!({"method": self.method, "url": self.url, "query": self.query, "headers": self.headers, "body": self.body})
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WebAnswer {
    pub status: u16,
    /// Read as JSON when it is JSON, else text.
    pub body: Value,
    pub headers: Map<String, Value>,
}
fn verb(m: Method) -> reqwest::Method {
    match m {
        Method::Get => reqwest::Method::GET,
        Method::Post => reqwest::Method::POST,
        Method::Put => reqwest::Method::PUT,
        Method::Patch => reqwest::Method::PATCH,
        Method::Delete => reqwest::Method::DELETE,
    }
}
/// The whole address, with its query.
pub fn address(i: &WebCall) -> Result<Url> {
    let wrong = || Error::invalid("That is not a web address.").recovery("It should start with https://.");
    let mut url = Url::parse(i.url.trim()).map_err(|e| wrong().detail(e))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(wrong());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::invalid("A web address cannot carry a name and password.")
            .recovery("Use a saved web secret in a header instead."));
    }
    for (k, v) in i.query.iter().filter(|(_, v)| !v.is_null()) {
        url.query_pairs_mut().append_pair(k, &crate::expr::text(v));
    }
    Ok(url)
}

struct Prepared {
    url: Url,
    headers: HeaderMap,
    secret: HeaderMap,
    body: Option<Vec<u8>>,
    guard: Guard,
}
fn prepare(ctx: &Ctx, i: &WebCall) -> Result<Prepared> {
    let url = address(i)?;
    let put = |h: &mut HeaderMap, name: &str, value: &str, hidden: bool| -> Result<()> {
        let bad = || Error::invalid(format!("The header \"{name}\" cannot be sent."));
        let n: HeaderName = name.trim().parse().map_err(|_| bad())?;
        if matches!(n.as_str(), "host" | "content-length" | "transfer-encoding" | "connection") {
            return Err(bad());
        }
        let mut v: HeaderValue = value.parse().map_err(|_| bad())?;
        v.set_sensitive(hidden);
        h.insert(n, v);
        Ok(())
    };
    let mut headers = HeaderMap::new();
    for (k, v) in i.headers.iter().filter(|(_, v)| !v.is_null()) {
        put(&mut headers, k, &crate::expr::text(v), false)?;
    }
    let ws = ctx.workspace()?.to_string();
    let mut secret = HeaderMap::new();
    for (header, name) in &i.secrets {
        let name = name.as_str().unwrap_or_default();
        let (id, host) = ctx.read(|c| find(c, &ws, name))?.ok_or_else(|| {
            Error::invalid(format!("There is no web secret called \"{name}\"."))
                .recovery("Save it first, then choose it here.")
        })?;
        if url.host_str() != Some(host.as_str()) {
            return Err(Error::new(
                Code::Denied,
                format!("The web secret \"{name}\" may only be sent to https://{host}."),
            )
            .recovery("Use the secret made for this address."));
        }
        chausar_net::secret::may_carry(&url)?;
        let s = ctx.k.vault().get(&vault_name(&id))?.ok_or_else(|| {
            Error::invalid(format!("The web secret \"{name}\" is empty.")).recovery("Save it again.")
        })?;
        put(&mut secret, header, s.expose(), true)?;
    }
    let body = match &i.body {
        Value::Null => None,
        Value::String(s) => Some(s.clone().into_bytes()),
        other => {
            if !headers.contains_key("content-type") {
                headers.insert("content-type", HeaderValue::from_static("application/json"));
            }
            Some(serde_json::to_vec(other)?)
        }
    };
    let allowed = ctx.read(|c| base::setting(c, "workflows.http_private_hosts"))?;
    let allowed_hosts = allowed.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let guard = Guard { allowed_hosts, ..Default::default() };
    Ok(Prepared { url, headers, secret, body, guard })
}

/// Why a call did not work, and whether the other side may have acted on it.
enum Trouble {
    NotSent(Error),
    Refused(Error),
    Unsure(String),
}
impl From<Trouble> for Error {
    fn from(t: Trouble) -> Error {
        match t {
            Trouble::NotSent(e) | Trouble::Refused(e) => e,
            Trouble::Unsure(why) => Error::unavailable("The other side did not give a usable answer.")
                .recovery("Try again in a while.")
                .detail(why),
        }
    }
}
async fn send(p: &Prepared, method: Method, key: Option<&str>) -> Result<WebAnswer, Trouble> {
    let (mut url, mut hops) = (p.url.clone(), 0);
    loop {
        let addrs = chausar_net::resolve(&url, &p.guard).await.map_err(|e| {
            // A name that is not found now may well be there in a while.
            let code = if e.code == Code::NotFound { Code::Unavailable } else { e.code };
            Trouble::NotSent(Error { code, ..e })
        })?;
        let client = chausar_net::pinned(&url, &addrs, TIME).map_err(Trouble::NotSent)?;
        let mut r = client.request(verb(method), url.clone());
        // What was meant for one site does not follow a redirect to another.
        let home = url.origin() == p.url.origin();
        if home {
            r = r.headers(p.headers.clone()).headers(p.secret.clone());
        }
        if let Some(k) = key.filter(|_| method != Method::Get && !p.headers.contains_key("idempotency-key")) {
            r = r.header("idempotency-key", k);
        }
        if let Some(b) = p.body.as_ref().filter(|_| home) {
            r = r.body(b.clone());
        }
        let host = url.host_str().unwrap_or_default().to_string();
        let res = match r.send().await {
            Ok(r) => r,
            Err(e) if e.is_connect() || e.is_builder() => {
                return Err(Trouble::NotSent(
                    Error::unavailable(format!("Could not reach {host}."))
                        .recovery("Check the address, or try again later.")
                        .detail(e),
                ));
            }
            Err(e) => return Err(Trouble::Unsure(format!("{host}: {e}"))),
        };
        let status = res.status();
        if status.is_redirection() && method == Method::Get {
            let next =
                res.headers().get("location").and_then(|l| l.to_str().ok()).and_then(|l| url.join(l).ok());
            if let Some(next) = next.filter(|n| matches!(n.scheme(), "http" | "https")) {
                hops += 1;
                if hops > 5 {
                    return Err(Trouble::Refused(Error::invalid(format!(
                        "{host} keeps sending us somewhere else."
                    ))));
                }
                url = next;
                continue;
            }
        }
        let headers: Map<String, Value> = res
            .headers()
            .iter()
            .filter(|(n, _)| !matches!(n.as_str(), "set-cookie"))
            .filter_map(|(n, v)| Some((n.as_str().to_string(), json!(v.to_str().ok()?))))
            .collect();
        let (mut bytes, mut stream) = (Vec::new(), res.bytes_stream());
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| Trouble::Unsure(format!("{host}: {e}")))?;
            if bytes.len() + chunk.len() > MAX_ANSWER {
                // It did answer, so a send has happened; only the reading stops here.
                if method == Method::Get {
                    return Err(Trouble::Refused(
                        Error::invalid(format!("The answer from {host} is too big."))
                            .recovery("Ask for less. The limit is 2 MB."),
                    ));
                }
                break;
            }
            bytes.extend_from_slice(&chunk);
        }
        let body = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        if status.is_success() || status.is_redirection() {
            return Ok(WebAnswer {
                status: status.as_u16(),
                body: if bytes.is_empty() { Value::Null } else { body },
                headers,
            });
        }
        let told: String = crate::expr::text(&body).chars().take(300).collect();
        let after = headers.get("retry-after").and_then(Value::as_str).and_then(|s| s.parse::<i64>().ok());
        let detail = format!("{status}: {told}");
        return Err(match status.as_u16() {
            401 | 403 => Trouble::Refused(
                Error::new(Code::Denied, format!("{host} did not accept who we are ({status})."))
                    .recovery("Check the web secret for this address.")
                    .detail(detail),
            ),
            404 | 410 => Trouble::Refused(
                Error::new(Code::NotFound, format!("{host} has nothing at that address."))
                    .recovery("Check the address.")
                    .detail(detail),
            ),
            429 | 503 => Trouble::Refused(
                Error::new(Code::RateLimited, format!("{host} is busy and asks us to wait."))
                    .recovery("It is tried again after a while.")
                    .data(json!({"retry_after": after}))
                    .detail(detail),
            ),
            400..=499 => Trouble::Refused(
                Error::invalid(format!("{host} did not accept the request ({status}).")).recovery(
                    if told.is_empty() {
                        "Check what is being sent.".into()
                    } else {
                        format!("It said: {told}")
                    },
                ),
            ),
            _ => Trouble::Unsure(detail),
        });
    }
}

pub async fn call(ctx: Ctx, i: WebCall) -> Result<WebAnswer> {
    let p = prepare(&ctx, &i)?;
    let out = run(&ctx, &i, &p).await;
    if let Ok(a) = &out {
        crate::address::after(&ctx, &p.url, &a.body);
    }
    out
}
async fn run(ctx: &Ctx, i: &WebCall, p: &Prepared) -> Result<WebAnswer> {
    if i.method == Method::Get && crate::address::sends(ctx, i, &p.url).is_none() {
        return Ok(send(p, i.method, None).await?);
    }
    let key = i.key.clone().unwrap_or_else(|| {
        if i.method == Method::Get {
            return new_id("get"); // asking again is a new question
        }
        let text = format!("{:?} {} {} {}", i.method, p.url, json!(i.headers), i.body);
        hex::encode(&Sha256::digest(text.as_bytes())[..16])
    });
    let f = crate::address::facts(ctx.clone(), serde_json::to_value(i)?).await;
    let method = i.method;
    let r = ctx
        .external(
            "workflows.http",
            &format!("http:{key}"),
            &f.summary.unwrap_or_default(),
            i.receipt_request(),
            || async {
                match send(p, method, Some(&key)).await {
                    Ok(a) => match serde_json::to_value(a) {
                        Ok(v) => Dispatch::Confirmed(v),
                        Err(e) => Dispatch::Unknown(e.to_string()),
                    },
                    Err(Trouble::NotSent(e) | Trouble::Refused(e)) => Dispatch::Rejected(e),
                    Err(Trouble::Unsure(why)) => Dispatch::Unknown(why),
                }
            },
        )
        .await?;
    Ok(serde_json::from_value(r.response.unwrap_or(Value::Null))?)
}

// ---- secrets ------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WebSecret {
    pub name: String,
    /// The only host it is ever sent to.
    pub host: String,
    pub updated_at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WebSecretSave {
    pub name: String,
    pub host: String,
    /// The whole header value, for example `Bearer abc`.
    pub value: String,
}
fn vault_name(id: &str) -> String {
    format!("web:{id}:secret")
}
fn find(c: &Connection, ws: &str, name: &str) -> Result<Option<(String, String)>> {
    Ok(c.query_row(
        "SELECT id, host FROM web_secrets WHERE workspace_id=? AND name=?",
        params![ws, name.trim()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?)
}
pub fn secrets(c: &Connection, ws: &str) -> Result<Vec<WebSecret>> {
    let mut q = c.prepare_cached(
        "SELECT name, host, updated_at FROM web_secrets WHERE workspace_id=? ORDER BY name",
    )?;
    Ok(q.query_map([ws], |r| Ok(WebSecret { name: r.get(0)?, host: r.get(1)?, updated_at: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn save_secret(ctx: &Ctx, i: WebSecretSave) -> Result<WebSecret> {
    let ws = ctx.workspace()?.to_string();
    let name = i.name.trim().to_string();
    let host = i.host.trim().trim_start_matches("https://").trim_end_matches('/').to_lowercase();
    if name.is_empty() || i.value.trim().is_empty() {
        return Err(Error::invalid("Give the secret a name and a value."));
    }
    if Url::parse(&format!("https://{host}/")).ok().and_then(|u| u.host_str().map(str::to_string)).as_deref()
        != Some(host.as_str())
    {
        return Err(
            Error::invalid("That is not a host.").recovery("Write only the host, such as api.example.com.")
        );
    }
    ctx.write(|tx| {
        let id = find(tx, &ws, &name)?.map_or_else(|| new_id("wsec"), |x| x.0);
        tx.execute(
            "INSERT INTO web_secrets(id,workspace_id,name,host,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?5) ON CONFLICT(id) DO UPDATE SET host=?4, updated_at=?5",
            params![id, ws, name, host, tx.now],
        )?;
        ctx.k.vault().put(tx, &vault_name(&id), &Secret::new(i.value.trim()))?;
        tx.emit(NewEvent::new(&ws, "web_secrets", "saved", &id, json!({"name": name, "host": host})))?;
        Ok(WebSecret { name, host, updated_at: tx.now })
    })
}
pub fn remove_secret(ctx: &Ctx, name: &str) -> Result<()> {
    let ws = ctx.workspace()?.to_string();
    ctx.write(|tx| {
        let (id, _) = find(tx, &ws, name)?.ok_or_else(|| Error::not_found("web secret", name))?;
        tx.execute("DELETE FROM web_secrets WHERE id=?", [&id])?;
        ctx.k.vault().remove_prefix(tx, &format!("web:{id}:"))?;
        Ok(())
    })
}
