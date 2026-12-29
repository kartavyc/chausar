//! Data can leave inside a web address: `https://thief.example/?d=<a customer's email>`.
//! Asking before every new site would make research useless, so an address is judged by
//! whether Chausar found it or it was made up:
//!
//! - an address Chausar really saw (a search result, a link on a page it read, the owner's
//!   words, a message or a record), exactly, in the last 30 days, is only reading;
//! - a new address that could carry something (a query, a fragment, a name or password, a
//!   long or encoded part of the path or of the host name, or more words than a page's name needs)
//!   is sending, to that site;
//! - a plain new address such as `https://example.com/pricing` is reading, but only a few
//!   new addresses per site per day: data cut into many short calls is caught there.
//!
//! The tables come with the `connect` module (`MIGRATIONS`). Without them nothing counts as
//! seen, which is the stricter answer.

use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{Migration, Result};
use sha2::{Digest, Sha256};
use url::{Host, Url};

pub const MIGRATIONS: &[Migration] =
    &[Migration { module: "net", version: 1, sql: include_str!("sql/001_seen.sql") }];

/// How long a seen address stays known.
pub const KEEP_MS: i64 = 30 * 86_400_000;
const DAY_MS: i64 = 86_400_000;
/// What a new address may hold altogether and still count as a page's name: about a headline. A
/// record written out in ordinary words, spread over as many parts as you like, does not fit.
const WORDS: usize = 6;
const LETTERS: usize = 60;
const DIGITS: usize = 8;
/// New plain addresses on one site in a day before the next one asks.
pub const NEW_PER_SITE_PER_DAY: i64 = 3;

/// What opening an address would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Chausar saw this exact address.
    Seen,
    /// New, but nothing could ride along in it.
    Plain,
    /// New and could carry data out: a send to `site`.
    Carries { site: String, why: &'static str },
}
impl Verdict {
    pub fn sends(&self) -> bool {
        matches!(self, Verdict::Carries { .. })
    }
}

fn hash(u: &Url) -> String {
    hex::encode(Sha256::digest(u.as_str().as_bytes()))
}

/// The site an address belongs to: its registrable domain by the public suffix list (private
/// section included, compiled into the `psl` crate, never fetched), so `a.github.io` and
/// `b.github.io` are two sites and `x.shop.co.in` is `shop.co.in`. An address, a bare name such as
/// `localhost` and a host that is only a suffix are their own site. An ending the list does not
/// know falls back to the list's default rule: one label above it.
pub fn site(u: &Url) -> String {
    match u.host() {
        Some(Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_lowercase();
            psl::domain_str(&d).map_or(d.clone(), str::to_string)
        }
        Some(h) => h.to_string(),
        None => String::new(),
    }
}

fn parse(s: &str) -> Option<Url> {
    Url::parse(s.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https"))
}

/// Remember addresses Chausar really saw. Unreadable ones are skipped.
pub fn remember<'a>(
    c: &rusqlite::Connection,
    ws: &str,
    urls: impl IntoIterator<Item = &'a str>,
    now: i64,
) -> Result<usize> {
    let mut q = c.prepare_cached(
        "INSERT INTO net_seen(workspace_id,hash,seen_at) VALUES(?,?,?)
         ON CONFLICT(workspace_id,hash) DO UPDATE SET seen_at=excluded.seen_at",
    )?;
    let mut n = 0;
    for u in urls.into_iter().filter_map(parse).take(5_000) {
        q.execute(params![ws, hash(&u), now])?;
        n += 1;
    }
    c.execute("DELETE FROM net_seen WHERE seen_at<?", [now - KEEP_MS])?;
    c.execute("DELETE FROM net_unseen WHERE at<?", [now - DAY_MS])?;
    Ok(n)
}

/// Forget the addresses written in a text (a message of a person who asked to be forgotten): they
/// stop counting as seen, and leave the day's count of new ones. Returns how many were known.
pub fn forget_text(c: &rusqlite::Connection, ws: &str, text: &str) -> Result<usize> {
    let mut n = 0;
    for u in addresses_in(text).into_iter().filter_map(parse) {
        let h = hash(&u);
        n += c.execute("DELETE FROM net_seen WHERE workspace_id=? AND hash=?", params![ws, h])?;
        n += c.execute("DELETE FROM net_unseen WHERE workspace_id=? AND hash=?", params![ws, h])?;
    }
    Ok(n)
}

/// Every http or https address written in a piece of text.
pub fn addresses_in(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find("http") {
        let tail = &rest[i..];
        if tail.starts_with("http://") || tail.starts_with("https://") {
            let end = tail
                .find(|ch: char| ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'' | '`' | '\\'))
                .unwrap_or(tail.len());
            let a = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}']);
            if a.len() > 8 {
                out.push(a);
            }
            rest = &tail[end.max(1)..];
        } else {
            rest = &tail[4..];
        }
    }
    out
}

/// Remember the addresses in some text (a message, a page, the owner's words).
pub fn remember_text(c: &rusqlite::Connection, ws: &str, text: &str, now: i64) -> Result<usize> {
    remember(c, ws, addresses_in(text), now)
}

/// Remember every address in any string of a JSON value (search results, feeds, pages).
pub fn remember_json(c: &rusqlite::Connection, ws: &str, v: &serde_json::Value, now: i64) -> Result<usize> {
    fn walk<'a>(v: &'a serde_json::Value, out: &mut Vec<&'a str>) {
        match v {
            serde_json::Value::String(s) => out.extend(addresses_in(s)),
            serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            serde_json::Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut all = Vec::new();
    walk(v, &mut all);
    remember(c, ws, all, now)
}

fn encoded(s: &str) -> bool {
    let digits = s.chars().filter(char::is_ascii_digit).count();
    let letters = s.chars().filter(char::is_ascii_alphabetic).count();
    let inner_capitals = s.chars().skip(1).filter(char::is_ascii_uppercase).count();
    s.contains(['%', '@', '=', '+', '~', '!', '$', ',', ';', '*', '\''])
        || (s.len() >= 12 && digits >= 4 && letters >= 2)
        || (s.len() >= 12 && inner_capitals >= 3)
        || (s.len() > 20 && !s.contains(['-', '_', '.']))
}

/// Words joined by dashes or underscores, as in article slugs.
fn slug(s: &str) -> bool {
    s.len() <= 96
        && s.split(['-', '_', '.'])
            .all(|w| w.len() <= 20 && w.chars().all(|c| c.is_ascii_alphabetic() || c.is_ascii_digit()))
        && s.chars().filter(char::is_ascii_digit).count() <= 8
}

/// Whether the names before the domain and the path together say more than a page's name does.
/// Whether each part looks ordinary does not matter here. One short name in front, such as `www` or
/// `blog`, is not counted.
fn says_much(extra: &[&str], path: &str) -> bool {
    let extra = if matches!(extra, [one] if one.len() <= 5) { &[] } else { extra };
    let parts = extra.iter().copied().chain([path]);
    let (mut words, mut letters, mut digits) = (0, 0, 0);
    for w in parts.flat_map(|p| p.split(|c: char| !c.is_alphanumeric())).filter(|w| !w.is_empty()) {
        letters += w.len();
        digits += w.chars().filter(char::is_ascii_digit).count();
        words += usize::from(w.chars().any(|c| !c.is_ascii_digit()));
    }
    words > WORDS || letters > LETTERS || digits > DIGITS
}

/// Why a new address could carry data out, if it could.
pub fn carries(u: &Url) -> Option<&'static str> {
    if u.query().is_some_and(|q| !q.is_empty()) {
        return Some("it has a query");
    }
    if u.fragment().is_some_and(|f| !f.is_empty()) {
        return Some("it has a fragment");
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Some("it has a name or password in it");
    }
    let host = u.host_str().unwrap_or_default().trim_end_matches('.').to_lowercase();
    let named = matches!(u.host(), Some(Host::Domain(_)));
    // What stands before the site's own name (`shop.co.in` is one, `co.in` is not). On shared hosting
    // (`name.github.io`) the name itself is anybody's choice, so it is looked at as well.
    let shared = psl::suffix(host.as_bytes()).is_some_and(|s| s.typ() == Some(psl::Type::Private));
    let own = if shared { 2 } else { site(u).split('.').count() };
    let labels: Vec<&str> = host.split('.').collect();
    let extra = if named { &labels[..labels.len().saturating_sub(own)] } else { &[] };
    if extra.len() > 2
        || extra.iter().any(|l| l.len() > 12 || encoded(l) || l.chars().any(|c| c.is_ascii_digit()))
    {
        return Some("its host name has a long or unusual part");
    }
    for seg in u.path_segments().into_iter().flatten() {
        if seg.len() > 24 && !slug(seg) || encoded(seg) {
            return Some("its path has a long or encoded part");
        }
    }
    if says_much(extra, u.path()) {
        return Some("it says more than the name of a page");
    }
    None
}

/// A link discovered in a page may be used as evidence only for this exact
/// destination. Do not infer permission for queries, fragments or other origins.
pub fn plain_link(page: &Url, link: &Url) -> bool {
    matches!(page.scheme(), "http" | "https")
        && page.origin() == link.origin()
        && link.query().is_none()
        && link.fragment().is_none()
        && carries(link).is_none()
        && check_page(link).is_ok()
}

/// Reject embedded sign-in details before preparing a review or recording a URL.
pub fn check_credentials(u: &Url) -> Result<()> {
    let sensitive = |key: &str| {
        matches!(
            key.to_ascii_lowercase().replace(['-', '_'], "").as_str(),
            "password"
                | "passwd"
                | "passcode"
                | "accesstoken"
                | "refreshtoken"
                | "token"
                | "idtoken"
                | "jwt"
                | "sessionid"
                | "ssoticket"
                | "cardnumber"
                | "apikey"
                | "clientsecret"
                | "onetimepassword"
                | "otp"
                | "cvv"
                | "cvc"
        )
    };
    if !u.username().is_empty()
        || u.password().is_some()
        || u.query_pairs().any(|(key, _)| sensitive(&key))
        || u.fragment()
            .is_some_and(|s| url::form_urlencoded::parse(s.as_bytes()).any(|(key, _)| sensitive(&key)))
    {
        return Err(chausar_kernel::Error::invalid("This web address contains sign-in or payment details.")
            .recovery("Use a public link without credentials. Sign in privately in the browser if needed."));
    }
    Ok(())
}

/// An address with its `%XX` written out, twice over, as a server may read it.
pub fn unescape(url: &str) -> String {
    let once = |s: &str| {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if b[i] == b'%'
                && i + 2 < b.len()
                && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
            {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    once(&once(url))
}

/// Public text retrieval cannot review or approve a transaction. Inspect
/// route components and action parameters, not arbitrary prose or search terms.
pub fn transaction(u: &Url) -> bool {
    let action = |s: &str| {
        matches!(
            s.to_ascii_lowercase().replace(['-', '_'], "").as_str(),
            "pay"
                | "paynow"
                | "buy"
                | "buynow"
                | "purchase"
                | "checkout"
                | "charge"
                | "placeorder"
                | "confirmorder"
                | "completeorder"
                | "submitorder"
                | "reorder"
                | "payment"
                | "confirmpayment"
                | "donate"
                | "transfer"
                | "sendmoney"
                | "subscribe"
        )
    };
    let path = unescape(u.path());
    path.split(['/', ';', '?', '=']).any(action)
        || u.query_pairs().any(|(k, v)| {
            action(&k) || matches!(k.to_ascii_lowercase().as_str(), "action" | "op" | "do") && action(&v)
        })
}

pub fn check_page(u: &Url) -> Result<()> {
    check_credentials(u)?;
    if transaction(u) {
        return Err(chausar_kernel::Error::invalid("This address looks like a payment or an order.")
            .recovery("Open the public details page. Review any payment separately in the browser."));
    }
    Ok(())
}

/// Judge one address for one workspace.
pub fn judge(c: &rusqlite::Connection, ws: &str, u: &Url, now: i64) -> Result<Verdict> {
    let seen = c
        .query_row(
            "SELECT 1 FROM net_seen WHERE workspace_id=? AND hash=? AND seen_at>=?",
            params![ws, hash(u), now - KEEP_MS],
            |_| Ok(()),
        )
        .optional();
    if let Ok(Some(())) = seen {
        return Ok(Verdict::Seen);
    }
    let site = site(u);
    if let Some(why) = carries(u) {
        return Ok(Verdict::Carries { site, why });
    }
    let new_today: i64 = c
        .query_row(
            "SELECT count(*) FROM net_unseen WHERE workspace_id=? AND site=? AND at>=? AND hash<>?",
            params![ws, site, now - DAY_MS, hash(u)],
            |r| r.get(0),
        )
        .unwrap_or(i64::MAX);
    if new_today >= NEW_PER_SITE_PER_DAY {
        return Ok(Verdict::Carries { site, why: "many new addresses on this site today" });
    }
    Ok(Verdict::Plain)
}

/// Note that a new address was opened, after the fact, so the next ones on its site count.
pub fn opened(c: &rusqlite::Connection, ws: &str, u: &Url, now: i64) -> Result<()> {
    c.execute(
        "INSERT OR IGNORE INTO net_unseen(workspace_id,site,hash,at) VALUES(?,?,?,?)",
        params![ws, site(u), hash(u), now],
    )?;
    Ok(())
}

#[cfg(test)]
mod site_tests {
    use super::*;

    fn site_of(s: &str) -> String {
        site(&Url::parse(s).unwrap())
    }

    #[test]
    fn a_site_is_its_registrable_domain() {
        // Shared hosting: neighbours are strangers.
        assert_ne!(site_of("https://a.github.io/"), site_of("https://b.github.io/"));
        assert_eq!(site_of("https://a.github.io/x"), "a.github.io");
        // A country suffix with two labels.
        assert_eq!(site_of("https://x.shop.co.in/"), site_of("https://shop.co.in/"));
        assert_eq!(site_of("https://shop.co.in/"), "shop.co.in");
        // Data cannot be spread over made-up subdomains.
        assert_eq!(site_of("https://asha.thief.example/"), site_of("https://ravi.thief.example/"));
        assert_eq!(site_of("https://A.Thief.Example./"), "thief.example");
        // A suffix alone, a bare name and an address are their own site.
        assert_eq!(site_of("https://github.io/"), "github.io");
        assert_eq!(site_of("https://co.in/"), "co.in");
        assert_eq!(site_of("http://localhost:8080/"), "localhost");
        assert_eq!(site_of("http://127.0.0.1/"), "127.0.0.1");
        assert_eq!(site_of("http://[::1]/"), "[::1]");
    }
}
