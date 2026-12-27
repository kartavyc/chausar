//! Attendee links only. Validate locally, never open one to discover its destination.
//! The receipt groups aliases of the same room without keeping its link or passcode.
use crate::content_hash;
use chausar_kernel::{Error, Result};
use serde_json::{Value, json};
use url::Url;

pub(crate) struct Link {
    pub url: Url,
    pub platform: &'static str,
    pub room: String,
}

fn invalid() -> Error {
    Error::invalid("Paste a Google Meet, Zoom or Microsoft Teams work meeting link.")
}

pub(crate) fn parse(ws: &str, raw: &str) -> Result<Link> {
    let raw = raw.trim();
    if raw.len() > 4096
        || raw.contains(['\\', '#'])
        || raw.contains(char::is_whitespace)
        || raw.contains(char::is_control)
        || !raw.starts_with("https://")
    {
        return Err(invalid());
    }
    let url = Url::parse(raw).map_err(|_| invalid())?;
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return Err(invalid());
    }
    let path = url.path().trim_end_matches('/');
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let (platform, code) = match url.host_str().unwrap_or_default() {
        "meet.google.com" => {
            let code = path.trim_start_matches('/');
            if !code.split('-').map(str::len).eq([3, 4, 3])
                || !code.bytes().all(|b| b == b'-' || b.is_ascii_lowercase())
                || path.starts_with("//")
            {
                return Err(invalid());
            }
            ("Google Meet", code.to_owned())
        }
        host if host == "zoom.us" || host.ends_with(".zoom.us") => {
            let code = path.strip_prefix("/j/").ok_or_else(invalid)?;
            if !(9..=11).contains(&code.len()) || !digits(code) {
                return Err(invalid());
            }
            ("Zoom", code.to_owned())
        }
        "teams.microsoft.com" | "teams.cloud.microsoft" => {
            let code = if let Some(id) = path.strip_prefix("/meet/") {
                if !(8..=18).contains(&id.len()) || !digits(id) {
                    return Err(invalid());
                }
                id.to_owned()
            } else {
                let part = path
                    .strip_prefix("/l/meetup-join/")
                    .and_then(|p| p.strip_suffix("/0"))
                    .ok_or_else(invalid)?;
                let id = part.replace("%3A", ":").replace("%3a", ":").replace("%40", "@");
                let key = id
                    .strip_prefix("19:meeting_")
                    .and_then(|s| s.strip_suffix("@thread.v2"))
                    .ok_or_else(invalid)?;
                if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_=".contains(&b)) {
                    return Err(invalid());
                }
                id
            };
            ("Microsoft Teams", code)
        }
        _ => return Err(invalid()),
    };
    Ok(Link { url, platform, room: content_hash(&json!([ws, platform, code])) })
}

/// Recall may report the invitation or its parsed platform and meeting ID. Never
/// use a password, tenant, display name or query string as the room identity.
pub(super) fn matches_room(ws: &str, meeting: &Value, request: &Value) -> bool {
    let matches = |platform: &str, room: &str| request["platform"] == platform && request["room"] == room;
    if let Some(raw) = meeting.as_str() {
        return parse(ws, raw).is_ok_and(|link| matches(link.platform, &link.room));
    }
    let platform = match meeting["platform"].as_str() {
        Some("google_meet") => "Google Meet",
        Some("zoom") => "Zoom",
        Some("microsoft_teams") => "Microsoft Teams",
        _ => return false,
    };
    let id = match &meeting["meeting_id"] {
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_u64() => n.to_string(),
        _ => return false,
    };
    let id = if platform == "Microsoft Teams" {
        id.replace("%3A", ":").replace("%3a", ":").replace("%40", "@")
    } else {
        id
    };
    matches(platform, &content_hash(&json!([ws, platform, id])))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_room_ids_are_scoped_to_platform_and_workspace() {
        for (url, platform, id) in [
            ("https://zoom.us/j/123456789?pwd=example", "zoom", json!(123456789)),
            ("https://meet.google.com/abc-defg-hij", "google_meet", json!("abc-defg-hij")),
            ("https://teams.cloud.microsoft/meet/123456789", "microsoft_teams", json!("123456789")),
            (
                "https://teams.microsoft.com/l/meetup-join/19%3ameeting_Example%40thread.v2/0",
                "microsoft_teams",
                json!("19:meeting_Example@thread.v2"),
            ),
        ] {
            let link = parse("ws", url).unwrap();
            let request = json!({"platform":link.platform, "room":link.room});
            let data = json!({"platform":platform, "meeting_id":id});
            assert!(matches_room("ws", &data, &request));
            assert!(!matches_room("another", &data, &request));
            assert!(!matches_room("ws", &json!({"platform":"other", "meeting_id":id}), &request));
        }
    }

    #[test]
    fn only_attendee_links_and_one_room_across_passcodes_and_aliases() {
        for link in [
            "http://meet.google.com/abc-defg-hij",
            "https://meet.google.com.attacker.test/abc-defg-hij",
            "https://someone@meet.google.com/abc-defg-hij",
            "https://meet.google.com:8443/abc-defg-hij",
            "https://notzoom.us/j/123456789",
            "https://zoom.us/s/123456789",
            "https://teams.microsoft.com/l/meetup-join/some/path",
            "https://teams.live.com/meet/123456789",
            "https://meet.google.com/abc-defg-hij#extra",
        ] {
            assert!(parse("ws", link).is_err());
        }
        for (a, b) in [
            ("https://zoom.us/j/123456789", "https://us01web.zoom.us/j/123456789?pwd=test"),
            ("https://meet.google.com/abc-defg-hij", "https://meet.google.com/abc-defg-hij?authuser=0"),
            (
                "https://teams.microsoft.com/l/meetup-join/19%3ameeting_Example%40thread.v2/0?context=test",
                "https://teams.microsoft.com/l/meetup-join/19:meeting_Example@thread.v2/0",
            ),
            (
                "https://teams.microsoft.com/meet/123456789?testing",
                "https://teams.cloud.microsoft/meet/123456789",
            ),
        ] {
            assert_eq!(parse("ws", a).unwrap().room, parse("ws", b).unwrap().room);
            assert_ne!(parse("ws", a).unwrap().room, parse("other", a).unwrap().room);
        }
    }
}
