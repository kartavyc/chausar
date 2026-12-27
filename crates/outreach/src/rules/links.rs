//! Links: only ordinary web links, and only to allowed domains when the owner has set some.

use super::Finding;
use crate::address::domain_covers;
use regex::Regex;
use std::sync::LazyLock;
use url::{Host, Url};

static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?ix)
        \b(?:https?|ftp|file|javascript|data|vbscript):[^\s<>"'\])]+
        | \bwww\.[^\s<>"'\])]+
        | \b(?:[a-z0-9][a-z0-9-]{0,62}\.)+(?:com|net|org|io|co|in|uk|ai|app|dev|info|biz|us|eu|de|fr|es|it|nl|shop|store|online|site|xyz|link|click|ly|top)\b(?:/[^\s<>"'\])]*)?"#,
    )
    .expect("built-in pattern")
});

/// `allowed` is the owner's list. Without one any ordinary link may go.
pub fn find(t: &str, allowed: Option<&[String]>, out: &mut Vec<Finding>) {
    for m in LINK.find_iter(t) {
        // The part after @ is an email address, not a link.
        if t[..m.start()].ends_with('@') || t[m.end()..].starts_with('@') {
            continue;
        }
        let raw = m.as_str().trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_']);
        let range = m.start()..m.start() + raw.len();
        let scheme = raw.split(':').next().unwrap_or("").to_lowercase();
        let odd = ["ftp", "file", "javascript", "data", "vbscript"].contains(&scheme.as_str());
        if odd {
            // "Data: see below" is a word, not a link.
            if scheme != "data" || raw.contains(";base64") || raw.contains("text/html") {
                out.push(Finding::new("link_not_allowed", range, raw));
            }
            continue;
        }
        let full = if raw.contains("://") { raw.to_string() } else { format!("https://{raw}") };
        let Ok(url) = Url::parse(&full) else {
            if allowed.is_some() {
                out.push(Finding::new("link_not_allowed", range, raw));
            }
            continue;
        };
        // https://bank.example@evil.example goes to evil.example.
        let disguised = !url.username().is_empty() || url.password().is_some();
        let host = match url.host() {
            Some(Host::Domain(h)) => h.trim_end_matches('.').to_lowercase(),
            other => {
                if allowed.is_some() || other.is_none() {
                    out.push(Finding::new("link_not_allowed", range, raw));
                } else {
                    out.push(Finding::new("odd_link", range, raw));
                }
                continue;
            }
        };
        if disguised || allowed.is_some_and(|l| !l.iter().any(|d| domain_covers(d, &host, true))) {
            out.push(Finding::new("link_not_allowed", range, raw));
        }
    }
}
