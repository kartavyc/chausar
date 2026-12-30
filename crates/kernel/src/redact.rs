//! Shared filtering for human-readable diagnostics and saved activity.
//! This never changes the requests sent to adapters or their approval bindings.
use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

const GONE: &str = "[redacted]";

static PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let r = |p: &str| Regex::new(p).expect("valid redaction pattern");
    vec![
        // Keep the authority visible for diagnosis, but remove URL user info.
        (r(r"(?i)([a-z][a-z0-9+.-]*://)[^/?#\s@]+@"), "${1}[redacted]@"),
        // A quoted value may contain spaces, escaped quotes and punctuation.
        (
            r(
                r#"(?i)(["']?(?:[a-z0-9_-]*token|secret|password|passwd|passcode|pwd|api[_-]?key|authorization|cookie|private[_-]?key|client[_-]?secret)["']?\s*[:=]\s*)(?:"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*')"#,
            ),
            "${1}[redacted]",
        ),
        (
            r(r"(?im)(\b(?:set-cookie|cookie|authorization|proxy-authorization)\s*:\s*)[^\r\n]+"),
            "${1}[redacted]",
        ),
        (
            r(
                r"(?i)([?&#](?:x-amz-signature|x-amz-security-token|x-goog-signature|id_token|refresh_token|api[_-]?key|session(?:_id)?|access_token|passcode|code|sig|signature|token|auth|key)=)[^&#\s]+",
            ),
            "${1}[redacted]",
        ),
        (r(r"\b(?:github_pat_|gh[uprso]_|xox[abprs]-|AIza|ya29\.)[A-Za-z0-9._-]{10,}"), GONE),
        (r(r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|\z)"), GONE),
        (r(r"(?i)\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]{8,}"), "$1 [redacted]"),
        (
            r(
                r#"(?i)("?(?:[a-z_]*token|secret|password|passwd|passcode|pwd|api[_-]?key|authorization|cookie|private[_-]?key|client[_-]?secret)"?\s*[:=]\s*"?)[^\s",}&]+"#,
            ),
            "${1}[redacted]",
        ),
        (
            r(r"(?i)(--?(?:[a-z]+-)*(?:token|secret|password|passwd|passcode|pwd|api-?key)\s+)[^\s-]\S*"),
            "${1}[redacted]",
        ),
        (r(r"(?i)([?&](?:token|key|code|sig|signature|access_token|auth)=)[^&\s]+"), "${1}[redacted]"),
        // Two-letter key prefixes need a delimiter. Ordinary catalogue
        // fields such as sku_master_ref also start with "sk".
        (r(r"\b(?:sk|pk|rk)[-_][-_A-Za-z0-9]{11,}"), GONE),
        (r(r"\b(?:ghp|gho|ghs|xox[abp]|AKIA)[-_A-Za-z0-9]{12,}"), GONE),
        (r(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+"), GONE),
    ]
});
// An unlabeled digest is normal in a package manifest. Hide it in
// diagnostics, but use only credential patterns to stop publication.
static LONG_DIGEST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[A-Fa-f0-9]{48,}\b").expect("digest pattern"));

pub fn contains_credential(t: &str) -> bool {
    PATTERNS.iter().any(|(pattern, _)| pattern.is_match(t))
}

pub fn text(t: &str) -> String {
    let mut out = Cow::Borrowed(t);
    for (re, with) in PATTERNS.iter() {
        if re.is_match(&out) {
            out = Cow::Owned(re.replace_all(&out, *with).into_owned());
        }
    }
    if LONG_DIGEST.is_match(&out) {
        LONG_DIGEST.replace_all(&out, GONE).into_owned()
    } else {
        out.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    #[test]
    fn catalogue_fields_survive_but_keys_in_the_same_line_are_filtered() {
        let field = "pp_seller.sku_master_ref";
        assert!(!contains_credential(field));
        assert_eq!(text(field), field);
        for prefix in ["sk-", "sk_", "rk_", "pk_"] {
            let line = format!("{field}, {prefix}{}", "x".repeat(11));
            assert!(contains_credential(&line));
            assert_eq!(text(&line), format!("{field}, {GONE}"));
        }
    }

    #[test]
    fn diagnostic_detail_and_saved_text_share_the_same_filter() {
        for raw in [
            r#"{"password":"fixture \"hidden\" after comma, words","next":true}"#,
            "https://hidden:fixture@shop.test/p?a=2&X-Amz-Signature=hidden&page=4",
            "https://shop.test/#access_token=hidden&state=ok",
            "Set-Cookie: part=first; another=hidden; Path=/",
            "Authorization: Custom hidden",
            "-----BEGIN PRIVATE KEY-----\nhidden\n-----END PRIVATE KEY-----",
            "github_pat_hidden0000000000",
            "passcode=hidden",
        ] {
            let shown = text(raw);
            assert!(!shown.contains("hidden") && !shown.contains("after comma"), "{shown}");
            assert!(shown.contains(GONE));
            assert_eq!(Error::internal(raw).detail.as_deref(), Some(shown.as_str()));
        }
        let public = "https://shop.test/orders?order=120&city=Pune";
        assert_eq!(text(public), public);
    }
}
