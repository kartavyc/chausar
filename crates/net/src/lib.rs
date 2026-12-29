//! One guarded way to open a web address that came from an agent, a page, a feed or a record.
//!
//! The host is looked up once, every address it gives is checked, and the connection goes to
//! exactly those addresses (no second lookup that could answer differently). Redirects are
//! followed by hand, each new host checked the same way. Refused: this computer, private and
//! shared networks, link-local (cloud metadata lives there), multicast, documentation and
//! reserved ranges, and version 6 addresses that carry any of those inside (mapped, compatible,
//! 6to4, Teredo, NAT64).

use chausar_kernel::{Code, Error, Result};
use futures::StreamExt;
use reqwest::header::HeaderMap;
use reqwest::{Client, Method, redirect};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
pub use url::Url;

pub mod secret;
pub mod seen;

/// Whether an address belongs to this computer, its network or a cloud's insides.
pub fn blocked(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_broadcast()
                || a.is_multicast()
                || a.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 198 && (18..20).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || o[0] >= 240
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            let v4 = |hi: u16, lo: u16| {
                let [a, b] = hi.to_be_bytes();
                let [c, d] = lo.to_be_bytes();
                IpAddr::V4(Ipv4Addr::new(a, b, c, d))
            };
            if let Some(m) = a.to_ipv4_mapped() {
                return blocked(IpAddr::V4(m));
            }
            // ::a.b.c.d (compatible), 64:ff9b::/96 and 64:ff9b:1::/48 (NAT64), 2002::/16 (6to4).
            if s[..6] == [0; 6] && !(s[6] == 0 && s[7] <= 1) {
                return blocked(v4(s[6], s[7]));
            }
            if s[0] == 0x64 && s[1] == 0xff9b {
                return s[2] == 1 || blocked(v4(s[6], s[7]));
            }
            if s[0] == 0x2002 {
                return blocked(v4(s[1], s[2]));
            }
            a.is_loopback()
                || a.is_unspecified()
                || a.is_multicast()
                || (s[0] == 0x2001 && s[1] == 0) // Teredo: the version 4 address is hidden inside
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] & 0xffc0) == 0xfec0
                || (s[0] == 0x2001 && s[1] == 0xdb8)
                || s[0] == 0x100 && s[1..4] == [0, 0, 0]
        }
    }
}

/// Who may be reached beyond the public internet.
#[derive(Debug, Clone, Default)]
pub struct Guard {
    /// Hosts (`name` or `name:port`) the owner has allowed on their own network.
    pub allowed_hosts: Vec<String>,
    /// Tests only: reach anything.
    pub allow_private: bool,
}

/// Look the host up once; refuse it if any address it gives is not public.
pub async fn resolve(url: &Url, g: &Guard) -> Result<Vec<SocketAddr>> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::invalid("Only http and https addresses can be opened."));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::invalid("A web address cannot carry a name and password."));
    }
    let host = url.host_str().ok_or_else(|| Error::invalid("That address has no host."))?;
    let host = host.trim_matches(['[', ']']).to_string();
    let port = url.port_or_known_default().unwrap_or(443);
    let found: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|e| {
            Error::new(Code::NotFound, format!("{host} could not be found."))
                .recovery("Check the address.")
                .detail(e)
        })?
        .collect();
    if found.is_empty() {
        return Err(Error::new(Code::NotFound, format!("{host} could not be found.")));
    }
    let named = g.allowed_hosts.iter().any(|a| a == &host || a == &format!("{host}:{port}"));
    if !g.allow_private && !named && found.iter().any(|a| blocked(a.ip())) {
        return Err(Error::new(
            Code::Denied,
            format!("{host} is on this computer or a private network, which Chausar does not open for this."),
        )
        .recovery("Use a public address. The owner can allow a host on their own network in settings."));
    }
    Ok(found)
}

/// A client that connects only to the addresses already checked, follows no redirects and
/// uses no proxy.
pub fn pinned(url: &Url, addrs: &[SocketAddr], timeout: Duration) -> Result<Client> {
    Client::builder()
        .redirect(redirect::Policy::none())
        .no_proxy()
        .timeout(timeout)
        .connect_timeout(Duration::from_secs(10))
        .user_agent(concat!("Chausar/", env!("CARGO_PKG_VERSION")))
        .resolve_to_addrs(url.host_str().unwrap_or_default().trim_matches(['[', ']']), addrs)
        .build()
        .map_err(Error::internal)
}

pub struct Request {
    pub method: Method,
    pub url: Url,
    pub headers: HeaderMap,
    pub body: Option<Vec<u8>>,
    pub timeout: Duration,
    /// Larger answers are refused.
    pub max_bytes: usize,
}
impl Request {
    pub fn get(url: Url) -> Self {
        Request {
            method: Method::GET,
            url,
            headers: HeaderMap::new(),
            body: None,
            timeout: Duration::from_secs(30),
            max_bytes: 10 * 1024 * 1024,
        }
    }
}

pub struct Answer {
    pub status: u16,
    /// Where the answer finally came from, after redirects.
    pub url: Url,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}
impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|h| h.to_str().ok())
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Send, following up to five redirects for reading (each new address checked again).
/// Anything but reading is never redirected.
/// Headers that may follow a redirect to another place; everything else (keys, cookies,
/// authorization) stays with the address it was meant for.
const SAFE_ACROSS: [&str; 3] = ["accept", "accept-language", "user-agent"];

pub async fn send(r: Request, g: &Guard) -> Result<Answer> {
    send_redirects(r, g, Redirects::Public).await
}

/// Read within the exact origin the caller named, including its scheme and port.
pub async fn send_same_origin(r: Request, g: &Guard) -> Result<Answer> {
    send_redirects(r, g, Redirects::Origin).await
}

/// A public page read may follow a canonical path change. A different recipient or
/// a URL carrying data needs a separate decision before even looking up its host.
pub async fn send_page(r: Request, g: &Guard) -> Result<Answer> {
    send_redirects(r, g, Redirects::Page).await
}

enum Redirects {
    Public,
    Origin,
    Page,
}

async fn send_redirects(r: Request, g: &Guard, redirects: Redirects) -> Result<Answer> {
    let mut url = r.url.clone();
    let mut headers = r.headers.clone();
    let private = r.headers.keys().any(|k| !SAFE_ACROSS.contains(&k.as_str()));
    for _ in 0..=5 {
        let addrs = resolve(&url, g).await?;
        let client = pinned(&url, &addrs, r.timeout)?;
        let host = url.host_str().unwrap_or("the site").to_string();
        let mut req = client.request(r.method.clone(), url.clone()).headers(headers.clone());
        if let Some(b) = &r.body {
            req = req.body(b.clone());
        }
        let res = req.send().await.map_err(|e| {
            let sent = if e.is_connect() { "no" } else { "unknown" };
            Error::unavailable(format!("Could not reach {host}."))
                .recovery("Check the address, or try again later.")
                .data(serde_json::json!({ "sent": sent }))
                .detail(e.without_url())
        })?;
        let status = res.status();
        if status.is_redirection() && matches!(r.method, Method::GET | Method::HEAD) {
            let next =
                res.headers().get("location").and_then(|l| l.to_str().ok()).and_then(|l| url.join(l).ok());
            if let Some(next) = next {
                if matches!(redirects, Redirects::Page) && !seen::plain_link(&r.url, &next) {
                    return Err(Error::new(
                        Code::Denied,
                        "This page redirected to a different site or an address that could send data.",
                    )
                    .recovery("Check the destination and open its public address directly."));
                }
                if matches!(redirects, Redirects::Origin) && next.origin() != r.url.origin() {
                    return Err(Error::invalid("The page redirected to a different web origin."));
                }
                if private && url.scheme() == "https" && next.scheme() == "http" {
                    return Err(Error::invalid(format!(
                        "{host} sent us to an unencrypted address, so the request was not repeated there."
                    )));
                }
                if next.origin() != url.origin() {
                    headers.retain(|k, _| SAFE_ACROSS.contains(&k.as_str()));
                }
                url = next;
                continue;
            }
        }
        let headers = res.headers().clone();
        let mut body = Vec::new();
        let mut stream = res.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk =
                chunk.map_err(|e| Error::unavailable(format!("{host} stopped answering.")).detail(e))?;
            if body.len() + chunk.len() > r.max_bytes {
                return Err(Error::invalid(format!(
                    "The answer from {host} is larger than {} MB.",
                    r.max_bytes / (1024 * 1024)
                )));
            }
            body.extend_from_slice(&chunk);
        }
        return Ok(Answer { status: status.as_u16(), url, headers, body });
    }
    Err(Error::invalid(format!(
        "{} keeps sending us somewhere else.",
        r.url.host_str().unwrap_or("The site")
    )))
}
