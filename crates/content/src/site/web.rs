//! Preview links, published websites and enquiry forms on this Chausar.
//!
//! `GET /sites/preview/{token}/{path}`: a version's files for looking at. The token lasts two hours
//! and only its hash is kept. The page is confined: `sandbox` without scripts gives it a unique
//! origin, nothing loads from outside, and `form-action 'none'` stops its form from sending, so
//! looking at a site never runs it or sends anything.
//!
//! `POST /f/{key}`: an enquiry from a visitor of a handed-over site. What arrives is outside text:
//! cut to known fields and lengths, limited in rate, kept as data, and never an instruction.
//!
//! Nothing a stranger does closes the form for anybody else (safety findings 67, and 67 again in the
//! third attack). A forwarded address is believed only from a proxy the owner has named
//! (`sites.proxies`). A flood from one sender, or one network, uses up that sender's or network's
//! share only: past a gentle limit its enquiries are put aside, slowly; past its share it alone is
//! asked to wait. Many enquiries in all are taken and put aside, never refused, and the owner hears
//! once. Where senders cannot be told apart (everyone behind this computer's own tunnel, with no
//! proxy named), nobody is refused: past the gentle limit everything is taken and put aside.

use super::model::{Ask, FormMode, Lang};
use super::store;
use super::words::w;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Code, Error, HOUR, Kernel, MINUTE, Ms, NewEvent, Result, new_id};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};

/// Largest enquiry accepted, in bytes.
pub const MAX_BODY: usize = 4096;
/// Enquiries from one sender to one site in `WINDOW` before the next are put aside.
pub const PER_SENDER: usize = 5;
/// Put aside from one sender in `WINDOW`; past that, only that sender is asked to wait.
pub const SENDER_ASIDE: usize = 20;
/// Enquiries from one network (an IPv4 /24, an IPv6 /48) in `WINDOW` before the next are put aside.
pub const PER_NETWORK: usize = 20;
/// Put aside from one network in `WINDOW`; past that, only that network is asked to wait.
pub const NETWORK_ASIDE: usize = 60;
/// Attempts remembered per sender or network: enough to count past every share, a bounded memory.
const REMEMBERED: usize = 200;
/// How far back the limits look, and how soon a closed form opens again.
pub const WINDOW: Ms = 10 * MINUTE;
/// Enquiries kept as usual for one site in a day before the next are put aside (never refused).
pub const PER_SITE_DAY: i64 = 200;
/// After the owner hears of a flood, how long before another is news.
pub const QUIET: Ms = 6 * HOUR;
/// What enquiries put aside may take, per site and for all sites together, in rows and bytes. A
/// busy real form puts aside tens a day; two thousand is weeks of that, and 4 MB is nothing on any
/// disk. All sites together at five times that stay far from filling a disk, which would stop all
/// of Chausar and not only one form. At the bound the flood goes first (`make_room`); enquiries
/// kept as usual are never touched.
pub const ASIDE_SITE_ROWS: i64 = 2000;
pub const ASIDE_SITE_BYTES: i64 = 4 * 1024 * 1024;
pub const ASIDE_ALL_ROWS: i64 = 10_000;
pub const ASIDE_ALL_BYTES: i64 = 20 * 1024 * 1024;
/// Enquiries to be put aside are written this many at a time, each after waiting `SLOW`: at most
/// about four a second for the whole computer, however many connections a flood opens, so the
/// bounds take a flood minutes to reach and a real form never.
pub const WRITING_ASIDE: usize = 8;
/// Senders and networks remembered at once; past that a new one is treated as part of a flood
/// (put aside, never refused).
const KEYS: usize = 20_000;
/// How long an answer to a put-aside enquiry waits, to slow a flood down.
pub const SLOW: std::time::Duration = std::time::Duration::from_secs(2);
/// The setting with the addresses of the owner's own proxies, whose forwarded address is believed.
pub const PROXIES: &str = "sites.proxies";
/// How long a preview link works.
pub const PREVIEW_LIFE: Ms = 2 * HOUR;

pub fn hash(t: &str) -> String {
    hex::encode(Sha256::digest(t.as_bytes()))
}
pub fn token() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

/// Who sent how many lately, for every form, and the few writes of put-aside enquiries at a time.
pub struct Recent {
    seen: Mutex<Seen>,
    writing: tokio::sync::Semaphore,
}
#[derive(Default)]
struct Seen {
    times: HashMap<(String, String), Vec<Ms>>,
    swept: Ms,
}
impl Default for Recent {
    fn default() -> Self {
        Recent { seen: Mutex::new(Seen::default()), writing: tokio::sync::Semaphore::new(WRITING_ASIDE) }
    }
}

/// What the gentle limits say about one enquiry, before anything is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Judged {
    Usual,
    Aside,
    /// That sender or network has used up its share: it alone waits.
    Wait,
}

impl Recent {
    /// A sender or network past its gentle limit is put aside; past its share, it alone waits.
    /// Where senders cannot be told apart it may be somebody else entirely: put aside, never refused.
    /// Old times are swept at most once a minute, and only `KEYS` senders are remembered.
    pub fn judge(&self, form: &str, from: &str, network: &str, apart: bool, now: Ms) -> Judged {
        let mut m = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if now - m.swept >= MINUTE {
            m.times.retain(|_, v| {
                v.retain(|t| *t > now - WINDOW);
                !v.is_empty()
            });
            m.swept = now;
        }
        let mut seen = |who: &str| {
            let k = (form.to_string(), who.to_string());
            if !m.times.contains_key(&k) && m.times.len() >= KEYS {
                return None;
            }
            let e = m.times.entry(k).or_default();
            e.retain(|t| *t > now - WINDOW);
            let n = e.len();
            if n < REMEMBERED {
                e.push(now);
            }
            Some(n)
        };
        let one = seen(from);
        let net = if apart { seen(network) } else { Some(0) };
        let (Some(one), Some(net)) = (one, net) else { return Judged::Aside };
        if apart && (one >= PER_SENDER + SENDER_ASIDE || net >= PER_NETWORK + NETWORK_ASIDE) {
            Judged::Wait
        } else if one >= PER_SENDER || net >= PER_NETWORK {
            Judged::Aside
        } else {
            Judged::Usual
        }
    }
}

/// Serves previews and receives enquiries. Add it to the engine's routes.
pub struct SiteRoutes;
impl chausar_server::Routes for SiteRoutes {
    fn routes(&self, k: &Kernel) -> Router {
        let recent = Arc::new(Recent::default());
        Router::new()
            .route("/api/sites/live/{token}/", get(live_root))
            .route("/api/sites/live/{token}/{*path}", get(live_file))
            .route("/sites/preview/{token}/", get(preview_root))
            .route("/sites/preview/{token}/{*path}", get(preview))
            .with_state(k.clone())
            .merge(Router::new().route("/f/{key}", post(enquiry)).with_state((k.clone(), recent)))
    }
}

fn confined(mime: &str, bytes: Vec<u8>) -> Response {
    let mut h = HeaderMap::new();
    for (k, v) in [
        (
            header::CONTENT_SECURITY_POLICY,
            "sandbox; default-src 'none'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; form-action 'none'; base-uri 'none'",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "private, no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    h.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    if let Ok(v) = HeaderValue::from_str(mime) {
        h.insert(header::CONTENT_TYPE, v);
    }
    (StatusCode::OK, h, Body::from(bytes)).into_response()
}
fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "xml" => "application/xml",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
fn plain(status: StatusCode, text: &str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "no-store")],
        text.to_string(),
    )
        .into_response()
}

async fn live_root(State(k): State<Kernel>, Path(t): Path<String>) -> Response {
    published(k, t, "index.html".into()).await
}

async fn live_file(State(k): State<Kernel>, Path((t, p)): Path<(String, String)>) -> Response {
    published(k, t, p).await
}

async fn published(k: Kernel, t: String, path: String) -> Response {
    let missing = || plain(StatusCode::NOT_FOUND, "This website is not available.");
    if t.len() != 64 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return missing();
    }
    let path = if path.ends_with('/') { format!("{path}index.html") } else { path };
    let kind = mime(&path);
    let Ok(Ok(data)) = tokio::task::spawn_blocking(move || {
        k.db().read(|db| super::publishing::read(db, &t, &path, k.now()))
    })
    .await
    else {
        return missing();
    };
    let mut response = confined(kind, data);
    response.headers_mut().insert(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static(
        "sandbox; default-src 'none'; script-src 'none'; img-src 'self'; style-src 'self' 'unsafe-inline'; form-action 'none'; base-uri 'none'; frame-ancestors 'none'; connect-src 'none'; object-src 'none'; worker-src 'none'"
    ));
    response
}

async fn preview_root(State(k): State<Kernel>, Path(t): Path<String>) -> Response {
    serve(k, t, "index.html".into()).await
}
async fn preview(State(k): State<Kernel>, Path((t, p)): Path<(String, String)>) -> Response {
    serve(k, t, p).await
}
async fn serve(k: Kernel, t: String, p: String) -> Response {
    if t.len() != 64 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return plain(StatusCode::NOT_FOUND, "This preview link is not right.");
    }
    let path = if p.is_empty() || p.ends_with('/') { format!("{p}index.html") } else { p };
    let now = k.now();
    let found = k.db().read(|c| {
        let row: Option<(String, String)> = c
            .query_row(
                "SELECT workspace_id, version_id FROM sites_previews WHERE token_hash=? AND expires_at>?",
                params![hash(&t), now],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((ws, vid)) = row else { return Ok(None) };
        let v = store::version(c, &ws, &vid)?;
        // Only a file the version lists, by its name: never a path on disk.
        match v.files.iter().find(|f| f.path == path) {
            Some(f) => Ok(Some(Some(store::file(c, &ws, &f.sha)?))),
            None => Ok(Some(None)),
        }
    });
    match found {
        Ok(Some(Some(bytes))) => confined(mime(&path), bytes),
        Ok(Some(None)) => plain(StatusCode::NOT_FOUND, "This page is not in the version."),
        Ok(None) => {
            plain(StatusCode::GONE, "This preview link has ended. Open the preview again from Chausar.")
        }
        Err(e) => {
            tracing::warn!(error = %e.message, "site preview");
            plain(StatusCode::INTERNAL_SERVER_ERROR, "The preview could not be shown.")
        }
    }
}

/// The addresses of the owner's own proxies.
fn proxies(k: &Kernel) -> Vec<IpAddr> {
    let v = k.db().read(|c| chausar_kernel::base::setting(c, PROXIES)).ok().flatten();
    v.as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|a| a.as_str()?.trim().parse().ok())
        .collect()
}

/// Who sent it. A forwarded address counts only when the request came from a proxy the owner
/// named, and then the address that proxy added: what a sender writes in front of it is theirs to
/// invent. Without a named proxy everyone behind this computer's own tunnel is one sender.
pub fn sender_of(peer: Option<IpAddr>, forwarded: Option<&str>, proxies: &[IpAddr]) -> String {
    who(peer, forwarded, proxies).0
}

/// The sender, its network, and whether senders can be told apart at all. A request from this
/// computer itself that is not through a named proxy is the tunnel: everyone looks the same there.
pub fn who(peer: Option<IpAddr>, forwarded: Option<&str>, proxies: &[IpAddr]) -> (String, String, bool) {
    let one = match peer {
        Some(p) if !proxies.contains(&p) => p,
        Some(p) => from_proxy(p, forwarded, proxies),
        None => return ("unknown".into(), "unknown".into(), false),
    };
    // This computer itself, or one of the owner's proxies with nobody named behind it: the tunnel.
    let apart = !one.is_loopback() && !proxies.contains(&one);
    let net = match one {
        IpAddr::V4(a) => {
            let o = a.octets();
            format!("{}.{}.{}.0/24", o[0], o[1], o[2])
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            format!("{:x}:{:x}:{:x}::/48", s[0], s[1], s[2])
        }
    };
    (one.to_string(), net, apart)
}

fn from_proxy(peer: IpAddr, forwarded: Option<&str>, proxies: &[IpAddr]) -> IpAddr {
    let hops: Vec<&str> =
        forwarded.unwrap_or("").split(',').map(str::trim).filter(|h| !h.is_empty()).collect();
    for hop in hops.iter().rev() {
        match hop.parse::<IpAddr>() {
            Ok(ip) if proxies.contains(&ip) => continue,
            Ok(ip) => return ip,
            Err(_) => break,
        }
    }
    peer
}

/// Who sent it, as a hash that changes every day: enough to slow one sender down, nothing to keep.
/// Also its network, hashed the same way, and whether senders can be told apart.
fn sender(k: &Kernel, req: &Request, day: Ms) -> (String, String, bool) {
    let peer = req.extensions().get::<axum::extract::ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
    let forwarded = req.headers().get("x-forwarded-for").and_then(|v| v.to_str().ok());
    let (one, net, apart) = who(peer, forwarded, &proxies(k));
    let h = |x: &str| hash(&format!("{x}:{day}"))[..32].to_string();
    (h(&one), h(&format!("net:{net}")), apart)
}

fn form_fields(body: &[u8]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for pair in body.split(|b| *b == b'&') {
        let mut it = pair.splitn(2, |b| *b == b'=');
        let (Some(k), v) = (it.next(), it.next()) else { continue };
        let dec = |s: &[u8]| {
            let s: Vec<u8> = s.iter().map(|b| if *b == b'+' { b' ' } else { *b }).collect();
            let mut o = Vec::with_capacity(s.len());
            let mut i = 0;
            while i < s.len() {
                if s[i] == b'%'
                    && i + 2 < s.len() + 1
                    && i + 2 < s.len()
                    && let Ok(x) =
                        u8::from_str_radix(std::str::from_utf8(&s[i + 1..i + 3]).unwrap_or("zz"), 16)
                {
                    o.push(x);
                    i += 3;
                    continue;
                }
                o.push(s[i]);
                i += 1;
            }
            String::from_utf8_lossy(&o).into_owned()
        };
        let key = dec(k);
        if !out.contains_key(&key) && out.len() < 20 {
            out.insert(key, v.map(dec).unwrap_or_default());
        }
    }
    out
}

/// Tells the owner once in `QUIET` (`busy`: put aside; `full`: the form turns visitors away).
fn heard(tx: &chausar_kernel::Tx, ws: &str, site: &str, kind: &str, note: &str, now: Ms) -> Result<()> {
    let told: i64 = tx.query_row(
        "SELECT count(*) FROM events WHERE topic='sites' AND kind=? AND entity_id=? AND at>?",
        params![kind, site, now - QUIET],
        |r| r.get(0),
    )?;
    if told == 0 {
        tx.emit(NewEvent::new(ws, "sites", kind, site, json!({"site_id": site, "note": note})))?;
    }
    Ok(())
}

/// The words of an enquiry as a flood repeats them: every field but the name, number, email and
/// address it may differ in, lower case, without digits, white space made one.
fn words_of(fields: &str) -> String {
    let v: Value = serde_json::from_str(fields).unwrap_or_default();
    let mut out = vec![];
    for (k, x) in v.as_object().into_iter().flatten() {
        if ["name", "phone", "email", "address", "lang", "consent", "page"].contains(&k.as_str()) {
            continue;
        }
        let t: String =
            x.as_str().unwrap_or_default().to_lowercase().chars().filter(|c| !c.is_ascii_digit()).collect();
        out.push(format!("{k}={}", t.split_whitespace().collect::<Vec<_>>().join(" ")));
    }
    out.join("\n")
}

/// Share of the bounds kept for enquiries whose words are unlike all others put aside, so a flood
/// with the same words never fills the store for a real customer (safety finding 80).
const UNLIKE: i64 = 10;

/// Makes room for one more enquiry put aside, `fields` of `size` bytes, under the bounds for this
/// site and for all sites (safety findings 67 and 80). Whoever was thanked is kept: what is erased
/// is only an enquiry whose words (`words_of`) are those of another that stays, the newest of the
/// largest such group first. One sender and one minute count too, but only where senders can be
/// told apart (`apart`): behind the tunnel everybody shares them. An enquiry like others put aside
/// may use the bounds only up to nine tenths. Enquiries kept as usual are never touched. False
/// when there is no room: the new one is then refused before anybody is thanked.
fn make_room(tx: &chausar_kernel::Tx, site: &str, fields: &str, size: i64, apart: bool) -> Result<bool> {
    let mine = words_of(fields);
    for (scope, rows, bytes) in
        [(Some(site), ASIDE_SITE_ROWS, ASIDE_SITE_BYTES), (None, ASIDE_ALL_ROWS, ASIDE_ALL_BYTES)]
    {
        let only = if scope.is_some() { "AND site_id=?1" } else { "AND ?1 IS NOT NULL" };
        loop {
            let (n, b): (i64, i64) = tx.query_row(
                &format!("SELECT count(*), coalesce(sum(length(fields)+length(consent)+coalesce(length(page),0)),0) FROM sites_enquiries WHERE aside=1 {only}"),
                [site],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if n < rows - rows / UNLIKE && b + size <= bytes - bytes / UNLIKE {
                break;
            }
            let all: Vec<(String, String, String, i64, i64)> = {
                let mut q = tx.prepare(&format!(
                    "SELECT id, fields, from_hash, received_at, length(fields)+length(consent)+coalesce(length(page),0) FROM sites_enquiries WHERE aside=1 {only} ORDER BY received_at, rowid"
                ))?;
                q.query_map([site], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                    .collect::<std::result::Result<_, _>>()?
            };
            let used: i64 = all.iter().map(|x| x.4).sum();
            let alike = all.iter().any(|x| words_of(&x.1) == mine);
            let (rows, bytes) =
                if alike { (rows - rows / UNLIKE, bytes - bytes / UNLIKE) } else { (rows, bytes) };
            if (all.len() as i64) < rows && used + size <= bytes {
                break;
            }
            // The newest of the largest group, whose first stays.
            type PageRow = (String, String, String, i64, i64);
            let newest_of = |key: &dyn Fn(&PageRow) -> String| {
                let mut groups: BTreeMap<String, Vec<&String>> = BTreeMap::new();
                for x in &all {
                    groups.entry(key(x)).or_default().push(&x.0);
                }
                groups
                    .into_values()
                    .filter(|g| g.len() > 1)
                    .max_by_key(Vec::len)
                    .and_then(|g| g.last().cloned())
            };
            let mut gone = newest_of(&|x| words_of(&x.1));
            if gone.is_none() && apart {
                gone = newest_of(&|x| x.2.clone()).or_else(|| newest_of(&|x| (x.3 / MINUTE).to_string()));
            }
            let Some(id) = gone else { return Ok(false) };
            tx.execute("DELETE FROM sites_enquiries WHERE id=?", [id.as_str()])?;
        }
    }
    Ok(true)
}

/// What a visitor sent, kept to the fields a site asks for.
#[derive(Debug, Clone)]
pub struct Sent {
    pub fields: BTreeMap<String, String>,
    pub from: String,
    /// The sender's network, hashed.
    pub network: String,
    /// Whether senders can be told apart here; when not, nobody is refused.
    pub apart: bool,
    pub test: bool,
}

pub enum Took {
    Kept {
        id: String,
        /// Past the limits: kept for the owner to look at, and answered slowly.
        aside: bool,
        lang: Lang,
        domain: Option<String>,
        main: Lang,
    },
    /// A robot filled the trap; it is answered as if it worked and nothing is kept.
    Trapped { lang: Lang },
}

fn cut(s: &str, n: usize) -> String {
    let one: String = s.chars().filter(|c| !c.is_control() || *c == '\n').collect();
    one.trim().chars().take(n).collect()
}

/// Check and keep one enquiry. The same for a visitor and for `sites.form_test`.
pub fn take(k: &Kernel, key: &str, s: Sent, judged: Judged) -> Result<Took> {
    let now = k.now();
    let (site, held) = k.db().read(|c| {
        let id: Option<(String, String)> = c
            .query_row("SELECT id, workspace_id FROM sites WHERE form_key=?", [key], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let Some((id, ws)) = id else {
            return Err(Error::new(Code::NotFound, "This form is not taking enquiries.")
                .recovery("Call or write to the business directly."));
        };
        Ok((store::site(c, &ws, &id)?, chausar_kernel::hold::is_held(c, &ws)?))
    })?;
    let ws = site.id.clone();
    let lang = match s.fields.get("lang").map(String::as_str) {
        Some("hi") => Lang::Hi,
        _ => Lang::En,
    };
    if !site.form_on
        || held
        || site.state == store::SiteStage::Archived
        || site.body.form.mode != FormMode::Chausar
    {
        return Err(Error::new(Code::NotAllowedNow, "This form is not taking enquiries.")
            .recovery("Call or write to the business directly."));
    }
    if s.fields.get("company_site").is_some_and(|v| !v.trim().is_empty()) {
        return Ok(Took::Trapped { lang });
    }
    if s.fields.get("consent").map(String::as_str) != Some("yes") {
        return Err(Error::invalid("Tick the box to agree before sending.")
            .recovery("Go back, tick the box and send again."));
    }
    let name = cut(s.fields.get("name").map(String::as_str).unwrap_or(""), 80);
    let phone = cut(s.fields.get("phone").map(String::as_str).unwrap_or(""), 20);
    let digits = phone.chars().filter(char::is_ascii_digit).count();
    if name.is_empty()
        || !(8..=15).contains(&digits)
        || phone.chars().any(|c| !(c.is_ascii_digit() || " +-()".contains(c)))
    {
        return Err(
            Error::invalid("Give your name and a phone number.").recovery("Go back and fill in both.")
        );
    }
    let mut kept: BTreeMap<String, String> = BTreeMap::new();
    kept.insert("name".into(), name);
    kept.insert("phone".into(), phone);
    if let Some(e) = s.fields.get("email").map(|e| cut(e, 120)).filter(|e| !e.is_empty()) {
        if !e.contains('@') || e.contains(' ') {
            return Err(Error::invalid("That email address does not look right.")
                .recovery("Go back and correct it, or leave it empty."));
        }
        kept.insert("email".into(), e);
    }
    let message = cut(s.fields.get("message").map(String::as_str).unwrap_or(""), 1000);
    // Messages full of links are what spam looks like; nobody asking about a flat needs three.
    if message.to_ascii_lowercase().matches("http").count() > 2 {
        return Ok(Took::Trapped { lang });
    }
    if !message.is_empty() {
        kept.insert("message".into(), message);
    }
    for a in &site.body.form.asks {
        let (name, allowed): (&str, Vec<String>) = match a {
            Ask::Budget => (
                "budget",
                site.body
                    .form
                    .budget_bands
                    .iter()
                    .map(|m| format!("upto-{}", m.minor / 100))
                    .chain(site.body.form.budget_bands.last().map(|m| format!("over-{}", m.minor / 100)))
                    .collect(),
            ),
            Ask::Timeline => ("timeline", vec!["3m".into(), "6m".into(), "later".into()]),
            Ask::Loan => ("loan", vec!["yes".into(), "no".into(), "unsure".into()]),
            Ask::Visit => ("visit", vec!["yes".into(), "no".into(), "unsure".into()]),
        };
        if let Some(v) = s.fields.get(name).filter(|v| !v.is_empty()) {
            if !allowed.contains(v) {
                return Err(Error::invalid("One of the choices was not one the form offers.")
                    .recovery("Go back and choose again."));
            }
            kept.insert(name.into(), v.clone());
        }
    }
    if let Some(l) = s.fields.get("listing").filter(|v| !v.is_empty()) {
        if !site.body.listings.iter().any(|x| &x.id == l) {
            return Err(Error::invalid("That listing is not on the site any more.")
                .recovery("Send the enquiry from the contact page."));
        }
        kept.insert("listing".into(), l.clone());
    }
    let page = s.fields.get("page").map(|p| cut(p, 200));
    let day_start = now - now.rem_euclid(24 * HOUR);
    if judged == Judged::Wait {
        return Err(Error::new(Code::RateLimited, "This form is busy just now.")
            .recovery("Try again in a few minutes, or call or WhatsApp the business."));
    }
    let aside = judged == Judged::Aside;
    let consent = k.db().read(|c| {
        Ok(c.query_row(
            "SELECT text FROM sites_texts WHERE site_id=? AND key='form.consent' AND lang=? AND state='approved'",
            params![site.id, lang.code()],
            |r| r.get::<_, String>(0),
        )
        .optional()?)
    })?;
    let id = new_id("enq");
    let ws_id = k.db().read(|c| {
        Ok(c.query_row("SELECT workspace_id FROM sites WHERE id=?", [&site.id], |r| r.get::<_, String>(0))?)
    })?;
    let _ = ws;
    let aside = k.db().write_as("system:sites", |tx| {
        // Only those kept as usual count: a flood put aside does not push real customers aside.
        let today: i64 = tx.query_row(
            "SELECT count(*) FROM sites_enquiries WHERE site_id=? AND received_at>=? AND test=0 AND aside=0",
            params![site.id, day_start],
            |r| r.get(0),
        )?;
        let aside = !s.test && (aside || today >= PER_SITE_DAY);
        let fields = serde_json::to_string(&kept).unwrap_or_default();
        let consent = json!({"text": consent, "given_at": tx.now}).to_string();
        if aside {
            let size = (fields.len() + consent.len() + page.as_deref().map_or(0, str::len)) as i64;
            let room = make_room(tx, &site.id, &fields, size, s.apart)?;
            // The owner hears once per flood, not once per enquiry or per wave of it; where
            // senders cannot be told apart, with what solves that.
            let note = if s.apart {
                "Many enquiries came at once. They are kept aside for you to look at."
            } else {
                "Many enquiries came at once. They are kept aside for you to look at. This computer cannot tell the senders apart: name your proxy in sites.proxies, and only the one sending them all waits."
            };
            heard(tx, &ws_id, &site.id, "busy", note, now)?;
            if !room {
                return Ok(None);
            }
        }
        tx.execute(
            "INSERT INTO sites_enquiries(id, workspace_id, site_id, fields, consent, page, lang, from_hash, test, received_at, aside) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
            params![
                id,
                ws_id,
                site.id,
                fields,
                consent,
                page,
                lang.code(),
                s.from,
                s.test as i64,
                tx.now,
                aside as i64
            ],
        )?;
        // Ids only: what the visitor wrote stays in the enquiry, where forgetting finds it.
        tx.emit(NewEvent::new(&ws_id, "sites", "enquiry", &id, json!({"site_id": site.id, "listing": kept.get("listing"), "test": s.test, "aside": aside})))?;
        Ok(Some(aside))
    })?;
    // Full: nothing was written; the owner is told, plainly and once, and the visitor is sent on.
    let Some(aside) = aside else {
        let note = if s.apart {
            "Your enquiry form is full: what was put aside has reached its limit, and new visitors are asked to call or WhatsApp you."
        } else {
            "Your enquiry form is full: what was put aside has reached its limit, and new visitors are asked to call or WhatsApp you. This computer cannot tell the senders apart: name your proxy in sites.proxies, and only the one flooding the form waits."
        };
        k.db().write_as("system:sites", |tx| heard(tx, &ws_id, &site.id, "full", note, now))?;
        return Err(Error::new(Code::RateLimited, "This form is full just now.")
            .recovery("Call or WhatsApp the business."));
    };
    Ok(Took::Kept {
        id,
        aside,
        lang,
        domain: site.body.domain.clone(),
        main: site.body.languages.first().copied().unwrap_or(Lang::En),
    })
}

fn thanks(lang: Lang) -> Response {
    let body = format!(
        "<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title><style>body{{font:1.1rem/1.6 system-ui,sans-serif;max-width:32rem;margin:4rem auto;padding:0 1.25rem;color:#16181b}}</style></head><body><h1>{}</h1><p>{}</p></body></html>",
        lang.code(),
        w(lang, "thanks_title"),
        w(lang, "thanks_title"),
        w(lang, "thanks_body")
    );
    let mut r = Html(body).into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; frame-ancestors 'none'",
        ),
    );
    r
}

async fn enquiry(
    State((k, recent)): State<(Kernel, Arc<Recent>)>,
    Path(key): Path<String>,
    req: Request,
) -> Response {
    let now = k.now();
    let (from, network, apart) = sender(&k, &req, now - now.rem_euclid(24 * HOUR));
    let body = match axum::body::to_bytes(req.into_body(), MAX_BODY).await {
        Ok(b) => b,
        Err(_) => {
            return plain(
                StatusCode::PAYLOAD_TOO_LARGE,
                "The enquiry is too long. Write less and send again.",
            );
        }
    };
    let fields = form_fields(&body);
    let lang = if fields.get("lang").map(String::as_str) == Some("hi") { Lang::Hi } else { Lang::En };
    let k2 = k.clone();
    let judged = recent.judge(&key, &from, &network, apart, now);
    // What will be put aside waits first and is written a few at a time, so a flood that opens
    // many connections writes no faster than about one a second.
    let _turn = match judged {
        Judged::Aside => {
            let turn = recent.writing.acquire().await.ok();
            tokio::time::sleep(SLOW).await;
            turn
        }
        _ => None,
    };
    let took = tokio::task::spawn_blocking(move || {
        take(&k2, &key, Sent { fields, from, network, apart, test: false }, judged)
    })
    .await;
    match took {
        Ok(Ok(Took::Kept { lang, domain: Some(d), main, .. })) => {
            let at =
                if lang == main { "thanks.html".to_string() } else { format!("{}/thanks.html", lang.code()) };
            let mut r = StatusCode::SEE_OTHER.into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("https://{d}/{at}")) {
                r.headers_mut().insert(header::LOCATION, v);
            }
            r
        }
        Ok(Ok(Took::Kept { lang, .. } | Took::Trapped { lang })) => thanks(lang),
        Ok(Err(e)) => {
            let status = match e.code {
                Code::InvalidInput => StatusCode::BAD_REQUEST,
                Code::NotFound => StatusCode::NOT_FOUND,
                Code::RateLimited => StatusCode::TOO_MANY_REQUESTS,
                _ => StatusCode::FORBIDDEN,
            };
            let mut r = plain(status, &format!("{} {}", e.message, e.recovery.unwrap_or_default()));
            let _ = lang;
            r.headers_mut()
                .insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'"));
            r
        }
        Err(_) => plain(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The enquiry could not be kept. Call the business instead.",
        ),
    }
}

/// The enquiry's fields as outside text, for anyone or anything that reads them.
pub fn outside(fields: &Value) -> Value {
    json!({"untrusted": true, "said_by": "a visitor to the website", "fields": fields})
}
