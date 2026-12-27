//! Fail closed on ambiguous mail. These checks are only for messages fetched
//! from Gmail history. An Authentication-Results field in an arbitrary email,
//! an imported message or a user-provided snippet is never evidence.
use mail_parser::{AddressList, Message, PartKind};

fn single(list: Option<AddressList<'_>>, address: &str) -> bool {
    list.is_some_and(|l| {
        !l.has_groups()
            && l.mailboxes().count() == 1
            && l.first().and_then(|a| a.address()).is_some_and(|a| a.eq_ignore_ascii_case(address))
    })
}

fn authenticated(raw: &str, from: &str) -> bool {
    let Some((_, domain)) = from.rsplit_once('@') else { return false };
    let raw = raw.to_ascii_lowercase();
    let mut fields = raw.split(';').map(str::trim);
    if fields.next() != Some("mx.google.com") {
        return false;
    }
    let mut spf = false;
    let mut dkim = false;
    let mut dmarc = false;
    for field in fields {
        let mut parts = field.split_ascii_whitespace();
        let Some(result) = parts.next() else { continue };
        let property = |key: &str, value: &str| {
            let mut hits = parts.clone().filter_map(|p| p.strip_prefix(key));
            hits.next() == Some(value) && hits.next().is_none()
        };
        match result {
            "spf=pass" if !spf && property("smtp.mailfrom=", from) => spf = true,
            "dkim=pass"
                if !dkim && (property("header.i=", &format!("@{domain}")) || property("header.i=", from)) =>
            {
                dkim = true
            }
            "dmarc=pass" if !dmarc && property("header.from=", domain) => dmarc = true,
            _ if result.starts_with("spf=")
                || result.starts_with("dkim=")
                || result.starts_with("dmarc=") =>
            {
                return false;
            }
            _ => (),
        }
    }
    spf && dkim && dmarc
}

pub(super) fn direct(m: &Message<'_>, from: &str, ours: &str) -> bool {
    if !single(m.from(), from)
        || !single(m.to(), ours)
        || m.date().is_none()
        || m.in_reply_to().is_none_or(|v| v.iter().len() != 1)
        || m.text_body().len() != 1
        || !m.text_body().all(|p| matches!(p.kind(), PartKind::Text))
        || m.parts().any(|p| p.is_message())
    {
        return false;
    }
    let hs = m.headers();
    let count = |key: &str| hs.iter().filter(|h| h.raw_name().eq_ignore_ascii_case(key)).count();
    if [
        "From",
        "To",
        "Date",
        "Subject",
        "Delivered-To",
        "Message-ID",
        "In-Reply-To",
        "Authentication-Results",
    ]
    .iter()
    .any(|k| count(k) != 1)
        || count("References") > 1
        || count("Auto-Submitted") > 1
    {
        return false;
    }
    let mut ingress = false;
    for h in hs {
        let name = h.raw_name().to_ascii_lowercase();
        if name.starts_with("resent-")
            || name.starts_with("list-")
            || name.starts_with("x-auto")
            || name.starts_with("x-forwarded")
            || matches!(
                name.as_str(),
                "cc" | "bcc"
                    | "reply-to"
                    | "sender"
                    | "precedence"
                    | "feedback-id"
                    | "x-loop"
                    | "x-failed-recipients"
            )
        {
            return false;
        }
        let raw = std::str::from_utf8(h.raw_value()).unwrap_or_default().trim();
        match name.as_str() {
            "delivered-to" if !raw.eq_ignore_ascii_case(ours) => return false,
            "received"
                if raw
                    .split_ascii_whitespace()
                    .collect::<Vec<_>>()
                    .windows(2)
                    .any(|w| w == ["by", "mx.google.com"]) =>
            {
                if ingress {
                    return false;
                }
                ingress = true
            }
            "authentication-results" if !ingress || !authenticated(raw, from) => return false,
            "auto-submitted" if !raw.eq_ignore_ascii_case("no") => return false,
            "in-reply-to"
                if m.in_reply_to().and_then(|v| v.first()).is_none_or(|v| raw != format!("<{v}>")) =>
            {
                return false;
            }
            "message-id" if m.message_id().is_none_or(|v| raw != format!("<{v}>")) => return false,
            _ => (),
        }
    }
    true
}
