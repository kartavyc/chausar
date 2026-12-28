//! Translate desktop links into local navigation. Marketplace links carry one identifier.

pub(crate) fn app_path(link: &str) -> Option<String> {
    if link.contains(|c: char| c.is_control() || c == '\\') {
        return None;
    }
    let url = tauri::Url::parse(link).ok()?;
    if url.scheme() != "chausar"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.host_str()?;
    let path = match (host, url.path()) {
        ("open", "") => "/",
        ("open", path) if path.starts_with('/') && !path.starts_with("//") => path,
        ("pair", "" | "/") => "/settings/devices",
        ("plugins" | "integrations" | "market-preview", path) => {
            let id = path.strip_prefix('/')?;
            // Compare the whole address to reject extra fields and URL normalization.
            if link != format!("chausar://{host}/{id}") {
                return None;
            }
            return match host {
                "plugins" if slug(id) => Some(format!("/market?panel=package:plugin/{id}")),
                "integrations" if slug(id) => Some(format!("/market?view=apps&app={id}")),
                "market-preview"
                    if id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) =>
                {
                    Some(format!("/market?panel=package:preview/{id}"))
                }
                _ => None,
            };
        }
        _ => return None,
    };
    Some(match url.query() {
        Some(query) => format!("{path}?{query}"),
        None => path.into(),
    })
}

fn slug(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !id.starts_with('-')
        && id.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::app_path;

    #[test]
    fn desktop_links_reach_only_the_requested_in_app_place() {
        for (link, path) in [
            ("chausar://open", "/"),
            ("chausar://open/chat/abc?view=files#item", "/chat/abc?view=files"),
            (
                "chausar://open/chat/cnv_1?chat-link=1&server=https%3A%2F%2Fexample.invalid&workspace=ws_1&agent=agt_1",
                "/chat/cnv_1?chat-link=1&server=https%3A%2F%2Fexample.invalid&workspace=ws_1&agent=agt_1",
            ),
            ("chausar://pair?code=sample", "/settings/devices?code=sample"),
            ("chausar://pair/?code=AB12-CD34", "/settings/devices?code=AB12-CD34"),
            ("chausar://plugins/notion", "/market?panel=package:plugin/notion"),
            ("chausar://integrations/service-linear", "/market?view=apps&app=service-linear"),
            (
                "chausar://market-preview/0123456789abcdef0123456789abcdef",
                "/market?panel=package:preview/0123456789abcdef0123456789abcdef",
            ),
        ] {
            assert_eq!(app_path(link).as_deref(), Some(path));
        }
        for other in ["https://open/", "chausar://open//other", "chausar://pairing", "chausar://pair/other"] {
            assert_eq!(app_path(other), None);
        }
    }

    #[test]
    fn marketplace_links_reject_extra_fields_and_ambiguous_identifiers() {
        for link in [
            "https://plugins/notion",
            "chausar://owner@plugins/notion",
            "chausar://plugins:80/notion",
            "chausar://plugins/%6eotion",
            "chausar://plugins/notion%2Fother",
            "chausar://plugins/%2e%2e/notion",
            "chausar://plugins/other/../notion",
            "chausar://plugins/notion/",
            "chausar://plugins/notion?install=1",
            "chausar://plugins/notion?",
            "chausar://plugins/notion#",
            "chausar://plugins/Notion",
            "chausar://plugins/-notion",
            "chausar://plugins/",
            "chausar://integrations/service-linear?account=fixture&workspace=other",
            "chausar://integrations/service-linear#fixture",
            "chausar://integrations//service-linear",
            "chausar://market-preview/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "chausar://market-preview/0123456789abcdef0123456789abcdeF",
        ] {
            assert_eq!(app_path(link), None, "{link}");
        }
        assert_eq!(app_path(&format!("chausar://plugins/{}", "a".repeat(65))), None);
    }
}
