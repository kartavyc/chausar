//! The only way out for a confined program: one address on this computer that passes it on to the
//! services it may use and to Chausar's tools, and to nothing else.
//!
//! The sandbox can open a port, not a name, so the program gets this port alone and is told to use
//! it as its proxy. It sees only where a connection goes, never what is in it: that stays encrypted
//! between the program and its service. The engine's own address is never reached directly, so a
//! program that learned the owner's key could still not use it.

use crate::runtime::McpAddress;
use chausar_kernel::{Error, Result};
use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::{CancellationToken, DropGuard};

const PATIENCE: Duration = Duration::from_secs(20);
const BIGGEST_HEAD: usize = 32 * 1024;

/// Where a program may go.
#[derive(Default, Clone)]
pub struct Allowed {
    /// Names, or `*.example.com` for everything below one.
    pub hosts: Vec<String>,
    /// The whole web, because the owner allowed it for this agent. Never this computer or the local
    /// network.
    pub web: bool,
    pub tools: Option<McpAddress>,
    pub seen: Seen,
}
/// What a program tried, for whoever has to explain it afterwards.
#[derive(Default, Clone)]
pub struct Seen(Arc<Mutex<(BTreeSet<String>, bool)>>);
impl Seen {
    fn lock(&self) -> std::sync::MutexGuard<'_, (BTreeSet<String>, bool)> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// Names it asked for and did not get.
    pub fn refused(&self) -> Vec<String> {
        self.lock().0.iter().cloned().collect()
    }
    /// Whether it ever came for Chausar's tools.
    pub fn took_tools(&self) -> bool {
        self.lock().1
    }
}
pub struct Gate {
    port: u16,
    tools: Option<McpAddress>,
    _open: DropGuard,
}
struct Door {
    allowed: Allowed,
    /// The address and path of Chausar's tools.
    engine: Option<(SocketAddr, String)>,
    /// The same as it is seen from inside.
    inside: Option<String>,
}

impl Gate {
    pub async fn open(allowed: Allowed) -> Result<Gate> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let engine = allowed.tools.as_ref().map(|t| place(&t.url)).transpose()?;
        let tools = engine.as_ref().zip(allowed.tools.as_ref()).map(|((_, path), t)| McpAddress {
            url: format!("http://127.0.0.1:{port}{path}"),
            token: t.token.clone(),
        });
        let stop = CancellationToken::new();
        let inside = tools.as_ref().map(|t: &McpAddress| t.url.clone());
        let door = Arc::new(Door { allowed, engine, inside });
        let over = stop.clone();
        tokio::spawn(async move {
            loop {
                let next = tokio::select! {
                    _ = over.cancelled() => return,
                    c = listener.accept() => c,
                };
                let Ok((c, _)) = next else { continue };
                let (door, over) = (door.clone(), over.clone());
                tokio::spawn(async move {
                    tokio::select! {
                        _ = over.cancelled() => {}
                        r = door.pass(c) => if let Err(e) = r {
                            tracing::debug!(error = %e, "a connection through the gate broke");
                        }
                    }
                });
            }
        });
        Ok(Gate { port, tools, _open: stop.drop_guard() })
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    /// Chausar's tools, reached through here.
    pub fn tools(&self) -> Option<McpAddress> {
        self.tools.clone()
    }
    /// What programs read to find their proxy. Each has its own habit.
    pub fn env(&self) -> Vec<(String, String)> {
        let here = format!("http://127.0.0.1:{}", self.port);
        let names = ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"];
        let direct = "127.0.0.1,localhost,::1";
        names
            .map(|n| (n.to_string(), here.clone()))
            .into_iter()
            .chain([
                ("NO_PROXY".into(), direct.into()),
                ("no_proxy".into(), direct.into()),
                ("NODE_USE_ENV_PROXY".into(), "1".into()),
            ])
            .collect()
    }
}

/// An address of the engine on this computer, taken apart.
fn place(url: &str) -> Result<(SocketAddr, String)> {
    let wrong = || Error::internal("the tools are not at an address of this computer");
    let u = reqwest::Url::parse(url).map_err(|_| wrong())?;
    let ip: IpAddr = u
        .host_str()
        .and_then(|h| h.trim_matches(['[', ']']).parse().ok())
        .filter(IpAddr::is_loopback)
        .ok_or_else(wrong)?;
    let port = u.port_or_known_default().ok_or_else(wrong)?;
    Ok((SocketAddr::new(ip, port), u.path().to_string()))
}
/// Open to the world, so neither this computer nor the owner's network.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_multicast()
                || v.is_documentation()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (18..20).contains(&b)))
        }
        IpAddr::V6(v) => match v.to_ipv4_mapped().or_else(|| embedded(&v)) {
            Some(four) => public(four.into()),
            // Not examples, and not Teredo, which hides another address.
            None => {
                let s = v.segments();
                (s[0] & 0xe000) == 0x2000 && s[..2] != [0x2001, 0x0db8] && s[..2] != [0x2001, 0]
            }
        },
    }
}
/// The address inside 6to4 and NAT64 ones, which routers turn back into it.
fn embedded(v: &std::net::Ipv6Addr) -> Option<std::net::Ipv4Addr> {
    let s = v.segments();
    let four = |a: u16, b: u16| {
        let ([a, b], [c, d]) = (a.to_be_bytes(), b.to_be_bytes());
        std::net::Ipv4Addr::new(a, b, c, d)
    };
    match s {
        [0x2002, a, b, ..] => Some(four(a, b)),
        [0x64, 0xff9b, .., a, b] => Some(four(a, b)),
        _ => None,
    }
}
fn fits(host: &str, pattern: &str) -> bool {
    match pattern.strip_prefix("*.") {
        Some(end) => host.strip_suffix(end).is_some_and(|h| h.len() > 1 && h.ends_with('.')),
        None => host == pattern,
    }
}
async fn answer(c: &mut TcpStream, status: &str, text: &str) -> std::io::Result<()> {
    let r = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
        text.len()
    );
    c.write_all(r.as_bytes()).await?;
    c.shutdown().await
}

impl Door {
    async fn pass(&self, mut c: TcpStream) -> std::io::Result<()> {
        let Ok(Some((head, rest))) =
            tokio::time::timeout(PATIENCE, read_head(&mut c)).await.unwrap_or(Ok(None))
        else {
            return Ok(());
        };
        let mut lines = head.split("\r\n");
        let first = lines.next().unwrap_or_default();
        let mut words = first.split(' ');
        let (method, target) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
        if method == "CONNECT" {
            return self.out(c, target, &rest).await;
        }
        if let Some((engine, path)) = &self.engine
            // Some send everything through their proxy, this address included.
            && (target == path || Some(target) == self.inside.as_deref())
        {
            self.allowed.seen.lock().1 = true;
            let first = format!("{method} {path} HTTP/1.1");
            return tools(c, *engine, &first, lines, &rest).await;
        }
        let text = "This program may only use encrypted web addresses, which start with https.";
        answer(&mut c, "403 Forbidden", text).await
    }
    /// A tunnel to a service.
    async fn out(&self, mut c: TcpStream, target: &str, early: &[u8]) -> std::io::Result<()> {
        let (host, port) = target.rsplit_once(':').unwrap_or((target, "443"));
        let host = host.trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase();
        let known = self.allowed.hosts.iter().any(|p| fits(&host, p));
        if port != "443" || !(known || self.allowed.web) {
            if port == "443" && host.parse::<IpAddr>().is_err() && host.len() < 254 {
                let mut s = self.allowed.seen.lock();
                if s.0.len() < 50 {
                    s.0.insert(host.clone());
                }
            }
            return answer(&mut c, "403 Forbidden", "Chausar does not let this program go there.").await;
        }
        // Looked up here, once: a name that points back into the owner's network gets nothing.
        let found = tokio::time::timeout(PATIENCE, tokio::net::lookup_host((host.as_str(), 443))).await;
        let all: Vec<SocketAddr> = match found {
            Ok(Ok(all)) => all.filter(|a| public(a.ip())).collect(),
            _ => vec![],
        };
        let mut there = None;
        for a in all {
            if let Ok(Ok(s)) = tokio::time::timeout(PATIENCE, TcpStream::connect(a)).await {
                there = Some(s);
                break;
            }
        }
        let Some(mut there) = there else {
            return answer(&mut c, "502 Bad Gateway", "That address could not be reached.").await;
        };
        c.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await?;
        there.write_all(early).await?;
        copy_bidirectional(&mut c, &mut there).await.map(|_| ())
    }
}
/// One request to Chausar's tools. The connection ends with it, so the next request on it cannot
/// go anywhere else on the engine.
async fn tools(
    mut c: TcpStream,
    engine: SocketAddr,
    first: &str,
    headers: std::str::Split<'_, &str>,
    rest: &[u8],
) -> std::io::Result<()> {
    let Ok(mut there) = TcpStream::connect(engine).await else {
        return answer(&mut c, "502 Bad Gateway", "Chausar is not running.").await;
    };
    let mut head = format!("{first}\r\nhost: {engine}\r\nconnection: close\r\n");
    for h in headers.filter(|h| !h.is_empty()) {
        let name = h.split(':').next().unwrap_or_default().trim().to_ascii_lowercase();
        let ours = ["host", "connection", "keep-alive", "proxy-connection", "upgrade"];
        if !ours.contains(&name.as_str()) {
            head += h;
            head += "\r\n";
        }
    }
    head += "\r\n";
    there.write_all(head.as_bytes()).await?;
    there.write_all(rest).await?;
    copy_bidirectional(&mut c, &mut there).await.map(|_| ())
}
/// Everything up to the empty line, and what came after it.
async fn read_head(c: &mut TcpStream) -> std::io::Result<Option<(String, Vec<u8>)>> {
    let mut all = Vec::with_capacity(1024);
    loop {
        if let Some(i) = all.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = all.split_off(i + 4);
            all.truncate(i);
            return Ok(String::from_utf8(all).ok().map(|h| (h, rest)));
        }
        if all.len() > BIGGEST_HEAD || c.read_buf(&mut all).await? == 0 {
            return Ok(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_open_internet_is_public() {
        let p = |s: &str| public(s.parse().unwrap());
        for s in ["1.1.1.1", "2606:4700::1111", "172.15.0.1", "64:ff9b::101:101"] {
            assert!(p(s), "{s}");
        }
        for s in [
            "127.0.0.1",
            "0.0.0.0",
            "10.0.0.1",
            "172.16.4.4",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::127.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
            "ff02::1",
        ] {
            assert!(!p(s), "{s}");
        }
    }
    #[test]
    fn names_fit_whole() {
        assert!(fits("api.example.com", "api.example.com") && fits("a.b.example.com", "*.example.com"));
        for (h, p) in [
            ("example.com", "*.example.com"),
            ("badexample.com", "*.example.com"),
            ("api.example.com.evil.test", "api.example.com"),
            (".example.com", "*.example.com"),
        ] {
            assert!(!fits(h, p), "{h} {p}");
        }
    }

    async fn ask(port: u16, text: &str) -> String {
        let mut c = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        c.write_all(text.as_bytes()).await.unwrap();
        let mut out = vec![];
        let _ = tokio::time::timeout(Duration::from_secs(5), c.read_to_end(&mut out)).await;
        String::from_utf8_lossy(&out).into_owned()
    }
    #[tokio::test]
    async fn it_leads_to_the_tools_and_to_nothing_else_here() {
        // An engine with its tools at `/mcp` and the owner's operations at `/rpc`.
        use axum::{Router, http::HeaderMap, routing::post};
        let app = Router::new()
            .route(
                "/mcp",
                post(|h: HeaderMap, b: String| async move {
                    format!("tools {} {b}", h["host"].to_str().unwrap())
                }),
            )
            .route("/rpc", post(|| async { "the owner's operations" }));
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let engine = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let allowed = Allowed {
            hosts: vec!["localhost".into(), "localtest.example".into()],
            web: false,
            tools: Some(McpAddress { url: format!("http://{engine}/mcp"), token: "t".into() }),
            seen: Seen::default(),
        };
        let seen = allowed.seen.clone();
        let gate = Gate::open(allowed).await.unwrap();
        let p = gate.port();
        assert_eq!(gate.tools().unwrap().url, format!("http://127.0.0.1:{p}/mcp"));

        assert!(!seen.took_tools());

        let post = |path: &str| {
            format!(
                "POST {path} HTTP/1.1\r\nHost: x\r\nConnection: keep-alive\r\nContent-Length: 2\r\n\r\nhi"
            )
        };
        let r = ask(p, &post("/mcp")).await;
        assert!(r.ends_with(&format!("tools {engine} hi")), "{r}");
        assert!(seen.took_tools());
        assert!(ask(p, &post(&format!("http://127.0.0.1:{p}/mcp"))).await.ends_with("hi"), "as a proxy");
        // A second request on the same connection, or hidden behind the first one.
        let r = ask(p, &(post("/mcp") + &post("/rpc"))).await;
        assert!(r.contains("tools") && !r.contains("owner"), "{r}");
        for path in ["/rpc", "/mcp/../rpc", "/mcp?x=/rpc", "//rpc", &format!("http://{engine}/rpc")] {
            let r = ask(p, &post(path)).await;
            assert!(r.starts_with("HTTP/1.1 403") && !r.contains("owner"), "{path}: {r}");
        }
        // Not through a tunnel either, not even by an allowed name that leads back here.
        let r = ask(p, "CONNECT localhost:443 HTTP/1.1\r\n\r\n").await;
        assert!(r.starts_with("HTTP/1.1 502"), "allowed by name, but it leads back here: {r}");
        for host in [engine.to_string(), format!("localhost:{}", engine.port()), "[::1]:443".into()] {
            let r = ask(p, &format!("CONNECT {host} HTTP/1.1\r\nHost: {host}\r\n\r\n")).await;
            assert!(r.starts_with("HTTP/1.1 403") || r.starts_with("HTTP/1.1 502"), "{host}: {r}");
        }
        assert!(ask(p, "CONNECT other.example:443 HTTP/1.1\r\n\r\n").await.starts_with("HTTP/1.1 403"));
        assert_eq!(seen.refused(), ["other.example"]);
        drop(gate);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(TcpStream::connect(("127.0.0.1", p)).await.is_err(), "it closes with the turn");
    }
    /// The same with a name everybody can look up, which needs the internet.
    #[tokio::test]
    #[ignore = "looks up a name on the internet"]
    async fn a_name_out_there_that_leads_back_here_gets_nothing() {
        let allowed = Allowed { hosts: vec![], web: true, tools: None, seen: Seen::default() };
        let gate = Gate::open(allowed).await.unwrap();
        let r = ask(gate.port(), "CONNECT localtest.me:443 HTTP/1.1\r\n\r\n").await;
        assert!(r.starts_with("HTTP/1.1 502"), "{r}");
        let r = ask(gate.port(), "CONNECT example.com:443 HTTP/1.1\r\n\r\n").await;
        assert!(r.is_empty() || r.starts_with("HTTP/1.1 200"), "others are reached: {r}");
    }
}
