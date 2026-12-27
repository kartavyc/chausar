//! What a browser may do with what this engine serves. No other site may show it inside its own
//! page, and the app runs only the code that came with it, so words from a customer, a file or a
//! website cannot run as the app even if a screen showed them carelessly.

use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use base64::Engine as _;
use sha2::{Digest, Sha256};

/// For anything that is not one of the app's own pages.
const NOTHING: &str = "default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// Public reports may run one fixed script for their private reader controls.
pub fn shared_page(script: &str) -> HeaderValue {
    let digest = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(script));
    HeaderValue::from_str(&format!(
        "default-src 'none'; script-src 'sha256-{digest}'; style-src 'unsafe-inline'; img-src data:; \
         connect-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"
    ))
    .unwrap_or(HeaderValue::from_static(NOTHING))
}

/// On every answer. A page with a policy of its own keeps it.
pub async fn guard(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.entry(header::REFERRER_POLICY).or_insert(HeaderValue::from_static("no-referrer"));
    h.entry(header::CONTENT_SECURITY_POLICY).or_insert(HeaderValue::from_static(NOTHING));
    res
}

/// The policy for one of our own pages, whose scripts are named by their fingerprint. `host` is
/// already checked by `guard::check`; some browsers do not count a socket to it as the same site.
pub fn page(html: &str, request: &HeaderMap) -> HeaderValue {
    let host = request
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .filter(|h| h.chars().all(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(c)))
        .map(|h| format!(" ws://{h} wss://{h}"))
        .unwrap_or_default();
    let scripts: String = inline_scripts(html)
        .map(|s| format!(" 'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(Sha256::digest(s))))
        .collect();
    // Styles may be inline: the charts, the terminal and the canvas place things that way.
    HeaderValue::from_str(&format!(
        "default-src 'none'; script-src 'self'{scripts}; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: blob:; font-src 'self' data:; media-src 'self' blob:; frame-src blob:; \
         connect-src 'self'{host}; worker-src 'self'; manifest-src 'self'; \
         frame-ancestors 'none'; base-uri 'none'; form-action 'self'"
    ))
    .unwrap_or(HeaderValue::from_static(NOTHING))
}
/// The service worker follows the policy it was served with, and only ever asks this engine.
pub const WORKER: &str = "default-src 'none'; connect-src 'self'; frame-ancestors 'none'";

fn inline_scripts(html: &str) -> impl Iterator<Item = &str> {
    html.split("<script").skip(1).filter_map(|rest| {
        let (tag, rest) = rest.split_once('>')?;
        (!tag.contains("src=")).then(|| rest.split_once("</script>").map(|(body, _)| body))?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pages_own_scripts_may_run() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_static("127.0.0.1:4680"));
        let html = "<script src=\"/a.js\"></script><script>go()</script><script type=\"module\" src=\"/b.js\"></script>";
        assert_eq!(inline_scripts(html).collect::<Vec<_>>(), ["go()"]);
        let p = page(html, &h);
        let p = p.to_str().unwrap();
        let part = |name: &str| p.split("; ").find(|x| x.starts_with(name)).unwrap().to_string();
        // echo -n 'go()' | openssl dgst -sha256 -binary | base64
        assert_eq!(
            part("script-src"),
            "script-src 'self' 'sha256-5KYv+PUboo5h+0+YAtGRPbwv5d/QxzHslP4YGnUaxRw='"
        );
        assert_eq!(part("connect-src"), "connect-src 'self' ws://127.0.0.1:4680 wss://127.0.0.1:4680");
        assert_eq!(part("frame-ancestors"), "frame-ancestors 'none'");
    }
    #[test]
    fn a_strange_host_adds_nothing() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_static("x; script-src *"));
        assert!(page("", &h).to_str().unwrap().contains("connect-src 'self'; "));
    }
}
