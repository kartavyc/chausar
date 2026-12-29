//! Reading public web pages politely: a plain client name, a size limit, no private addresses, and a
//! full stop when a site asks whether we are human.

use crate::text::{self, pat};
use chausar_kernel::Code;
use chausar_net::Guard;
use reqwest::{Method, StatusCode, header};
use std::time::Duration;

const BOARD_MISSING: &str =
    "The board was not found. Check the employer’s public careers link before trying again.";

const MAX_BODY: usize = 24 * 1024 * 1024;
pub const AGENT: &str = "Mozilla/5.0 (compatible; job-board-reader/1.0)";

pat!(
    CHALLENGE,
    r#"(?i)verify (?:that )?you(?:'re| are) (?:a )?human|are you a robot|id="challenge-|cf-challenge|cf_chl_|/cdn-cgi/challenge-platform|g-recaptcha|h-captcha|hcaptcha\.com|px-captcha|captcha-delivery\.com|unusual traffic from your|<title>\s*(?:just a moment|attention required|access denied)"#
);

#[derive(Debug, Clone, PartialEq)]
pub enum ReadError {
    /// The site asked for a human check. Never worked around.
    HumanCheck,
    Status(u16),
    /// The answer was not in the expected form.
    Shape(String),
    Network(String),
    Refused(String),
}
impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            ReadError::HumanCheck => write!(f, "The site asked for a human check."),
            ReadError::Status(404 | 410) => f.write_str(BOARD_MISSING),
            ReadError::Status(s) => write!(f, "The site answered with error {s}."),
            ReadError::Shape(s) => write!(f, "The site's answer was not in the usual form: {s}."),
            ReadError::Network(s) => write!(f, "The site could not be reached: {s}."),
            ReadError::Refused(s) => write!(f, "{s}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Page {
    pub url: String,
    pub status: u16,
    pub body: String,
}
#[derive(Clone)]
pub struct Reader {
    guard: Guard,
}
impl Reader {
    /// Tests read a server on this machine. Nothing else may.
    pub fn new(local: bool) -> Self {
        Reader { guard: Guard { allow_private: local, ..Default::default() } }
    }

    /// Follows redirects itself so that every hop is checked.
    async fn send(&self, method: Method, url: &str) -> Result<reqwest::Response, ReadError> {
        let mut at =
            reqwest::Url::parse(url).map_err(|_| ReadError::Refused("That is not a web address.".into()))?;
        for _ in 0..6 {
            // Looked up once, and the connection goes to exactly what was checked.
            let found = chausar_net::resolve(&at, &self.guard).await.map_err(|e| match e.code {
                Code::NotFound => ReadError::Network("there is no such site".into()),
                _ => ReadError::Refused("That address is not a public web page.".into()),
            })?;
            let r = chausar_net::pinned(&at, &found, Duration::from_secs(25))
                .map_err(|_| ReadError::Network("the connection failed".into()))?
                .request(method.clone(), at.clone())
                .header(header::USER_AGENT, AGENT)
                .header(header::ACCEPT, "application/json, text/html;q=0.9, */*;q=0.5")
                .send()
                .await
                .map_err(|e| {
                    ReadError::Network(if e.is_timeout() {
                        "it took too long".into()
                    } else {
                        "the connection failed".into()
                    })
                })?;
            let Some(to) = r
                .status()
                .is_redirection()
                .then(|| r.headers().get(header::LOCATION).and_then(|l| l.to_str().ok()))
                .flatten()
            else {
                return Ok(r);
            };
            at = at.join(to).map_err(|_| ReadError::Shape("a redirect led nowhere".into()))?;
        }
        Err(ReadError::Shape("too many redirects".into()))
    }

    pub async fn get(&self, url: &str) -> Result<Page, ReadError> {
        let mut r = self.send(Method::GET, url).await?;
        let status = r.status();
        let at = r.url().to_string();
        let mitigated = r.headers().get("cf-mitigated").is_some();
        let mut body: Vec<u8> = vec![];
        while let Some(chunk) =
            r.chunk().await.map_err(|_| ReadError::Network("the connection dropped".into()))?
        {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_BODY {
                return Err(ReadError::Shape("the page is too large".into()));
            }
        }
        let body = String::from_utf8_lossy(&body).into_owned();
        let html = body.trim_start().starts_with('<');
        // A normal careers page may carry a form with a captcha script. It is a wall only when the
        // page refuses us, or when there is no job content behind it.
        let refused = matches!(status.as_u16(), 401 | 403 | 405 | 429 | 503);
        if mitigated
            || (html
                && CHALLENGE.is_match(&body)
                && (refused || !body.contains("JobPosting") && body.len() < 30_000))
        {
            return Err(ReadError::HumanCheck);
        }
        Ok(Page { url: at, status: status.as_u16(), body })
    }
    pub async fn ok(&self, url: &str) -> Result<Page, ReadError> {
        let p = self.get(url).await?;
        if p.status == 200 { Ok(p) } else { Err(ReadError::Status(p.status)) }
    }
    pub async fn json(&self, url: &str) -> Result<serde_json::Value, ReadError> {
        let p = self.ok(url).await?;
        serde_json::from_str(&p.body).map_err(|_| ReadError::Shape("it is not the job list we know".into()))
    }
    /// Whether one posting is still there. Only a clear "gone" counts as gone.
    pub async fn exists(&self, url: &str) -> Result<Presence, ReadError> {
        let head = self.send(Method::HEAD, url).await?.status();
        let status = match head {
            StatusCode::FORBIDDEN | StatusCode::METHOD_NOT_ALLOWED | StatusCode::NOT_IMPLEMENTED => {
                self.get(url).await?.status
            }
            s => s.as_u16(),
        };
        Ok(match status {
            200..=299 => Presence::There,
            404 | 410 => Presence::Gone,
            _ => Presence::Unknown,
        })
    }
    /// Paths the site asks automated readers to leave alone.
    pub async fn off_limits(&self, origin: &str) -> Vec<String> {
        match self.get(&format!("{origin}/robots.txt")).await {
            Ok(p) if p.status == 200 && !p.body.trim_start().starts_with('<') => robots(&p.body),
            _ => vec![],
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Presence {
    There,
    Gone,
    Unknown,
}
fn robots(body: &str) -> Vec<String> {
    let (mut mine, mut in_names, mut out) = (false, false, vec![]);
    for l in body.lines() {
        let l = l.split('#').next().unwrap_or("").trim();
        let Some((k, v)) = l.split_once(':') else { continue };
        match (k.trim().to_lowercase().as_str(), v.trim()) {
            ("user-agent", v) => {
                mine = (in_names && mine) || v == "*";
                in_names = true;
            }
            ("disallow", v) => {
                in_names = false;
                if mine && !v.is_empty() {
                    out.push(v.trim_end_matches('*').to_string());
                }
            }
            _ => in_names = false,
        }
    }
    out
}
/// `https://host` of an address.
pub fn origin(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    Some(u.origin().ascii_serialization())
}
pub fn same_site(url: &str, home: &str) -> bool {
    text::domain(url) == text::domain(home)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn private_addresses_are_not_read() {
        for a in [
            "http://127.0.0.1:1/jobs",
            "http://localhost:1/jobs",
            "http://192.168.0.1/",
            "http://169.254.169.254/latest",
            "http://[::ffff:10.0.0.1]/",
            "file:///etc/passwd",
            "https://asha:secret@127.0.0.1/",
        ] {
            let e = Reader::new(false).get(a).await.unwrap_err();
            assert!(matches!(e, ReadError::Refused(_)), "{a}: {e:?}");
        }
    }
    #[test]
    fn robots_rules_for_everyone_apply() {
        assert_eq!(
            robots(
                "User-agent: other\nDisallow: /a\n\nUser-agent: *\nDisallow: /private*\nAllow: /x\nDisallow:\n"
            ),
            ["/private"]
        );
    }
}
