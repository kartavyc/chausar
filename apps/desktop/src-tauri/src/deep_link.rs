//! Translate desktop links into local navigation. Marketplace links carry one identifier.

use tauri::{Emitter, Manager};

// One-use invitations never become a webview path, menu item or history entry.
// A warm launch signals availability only. A cold launch drains the same slot
// once the installed main desk has subscribed.
#[derive(Default)]
pub(crate) struct Invites(std::sync::Mutex<Option<(std::time::Instant, String)>>);

fn invitation(link: &str) -> Option<&str> {
    let raw = link.strip_prefix("chausar://join/#")?;
    if raw.len() > 2048 {
        return None;
    }
    let (origin, code) = raw.split_once("/pair#code=")?;
    if !matches!(code.len(), 8 | 9)
        || !code
            .bytes()
            .enumerate()
            .all(|(i, c)| if code.len() == 9 && i == 4 { c == b'-' } else { c.is_ascii_alphanumeric() })
    {
        return None;
    }
    let url = tauri::Url::parse(origin).ok()?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    (origin == url.origin().ascii_serialization()
        && !matches!(url.host_str(), Some("0.0.0.0" | "[::]"))
        && (url.scheme() == "https" || (local && url.scheme() == "http")))
        .then_some(raw)
}

pub(crate) fn offer(app: &tauri::AppHandle, link: &str) -> bool {
    let Some(raw) = invitation(link) else { return false };
    *app.state::<Invites>().0.lock().unwrap() = Some((std::time::Instant::now(), raw.to_owned()));
    let _ = app.emit_to("main", "invitation-ready", ());
    true
}

#[tauri::command]
pub(crate) fn take_invitation(window: tauri::WebviewWindow) -> Option<String> {
    if window.label() != "main"
        || !crate::permissions::main_local(
            window.label(),
            window.as_ref().window().label(),
            &window.url().ok()?,
        )
    {
        return None;
    }
    let (arrived, raw) = window.state::<Invites>().0.lock().unwrap().take()?;
    (arrived.elapsed() < std::time::Duration::from_secs(120)).then_some(raw)
}

const PAGE_APP: &str = "chausar://page-app/";

/// Keep a page request separate from other routes and native shortcut flags.
#[derive(Debug, PartialEq)]
pub(crate) enum PageRequest<'a> {
    None,
    Open(&'a str),
    Refuse,
}

pub(crate) fn page_request<S: AsRef<str>>(args: &[S]) -> PageRequest<'_> {
    match args {
        [one] if one.as_ref().starts_with(PAGE_APP) => PageRequest::Open(one.as_ref()),
        _ if args.iter().any(|arg| arg.as_ref().starts_with(PAGE_APP)) => PageRequest::Refuse,
        _ => PageRequest::None,
    }
}

/// Only the installed copy ID crosses into the launcher. Construct the entire
/// expected address from the running engine so the link can never supply a URL.
pub(crate) fn page_app<'a>(link: &'a str, origin: &str) -> Option<&'a str> {
    let (id, _) = link.strip_prefix(PAGE_APP)?.split_once('?')?;
    if !crate::page_apps::valid_id(id) {
        return None;
    }
    let mut expected = tauri::Url::parse(&format!("{PAGE_APP}{id}")).ok()?;
    expected.query_pairs_mut().append_pair("server", origin);
    (link == expected.as_str()).then_some(id)
}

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
    Some(match url.query().map(|query| without_install(&url, query)) {
        Some(query) if !query.is_empty() => format!("{path}?{query}"),
        _ => path.into(),
    })
}

/// A screen keeps its install dialog in the address. Only a click on that screen may ask for
/// one, so a link from outside never carries the flag in. Other fields stay as they were written.
fn without_install(link: &tauri::Url, query: &str) -> String {
    // query_pairs skips empty segments. Keep raw values and decode each name once.
    query
        .split('&')
        .filter(|field| !field.is_empty())
        .zip(link.query_pairs())
        .filter_map(|(raw, (name, _))| (name != "install").then_some(raw))
        .collect::<Vec<_>>()
        .join("&")
}

fn slug(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !id.starts_with('-')
        && id.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::{PageRequest, app_path, page_app, page_request};

    #[test]
    fn invitation_never_becomes_navigation() {
        for origin in ["https://host.test", "http://127.0.0.1:5000", "http://[::1]"] {
            let raw = format!("{origin}/pair#code=AB12-CD34");
            let link = format!("chausar://join/#{raw}");
            assert_eq!(super::invitation(&link), Some(raw.as_str()));
            assert_eq!(app_path(&link), None);
        }
        for bad in [
            "http://host.test",
            "https://a@host.test",
            "https://host.test/..",
            "https://0.0.0.0",
            "https://host.test?next=1",
            "file://host.test",
        ] {
            assert_eq!(super::invitation(&format!("chausar://join/#{bad}/pair#code=AB12-CD34")), None);
        }
        for suffix in ["", "ABCDE-123", "1234-5678&token=x", "12345678#", "1234-5678/"] {
            assert_eq!(
                super::invitation(&format!("chausar://join/#https://host.test/pair#code={suffix}")),
                None
            );
        }
    }

    #[test]
    fn a_second_launch_cannot_mix_a_page_link_with_another_destination() {
        let page =
            "chausar://page-app/pageapp_0123456789abcdef0123456789abcdef?server=http%3A%2F%2F127.0.0.1";
        assert_eq!(page_request(&[page]), PageRequest::Open(page));
        assert_eq!(page_request(&[page, page]), PageRequest::Refuse);
        assert_eq!(page_request(&["chausar://pair", page]), PageRequest::Refuse);
        assert_eq!(page_request(&[page, "--chausar-page-app=other"]), PageRequest::Refuse);
        assert_eq!(page_request(&["chausar://open/chat/abc"]), PageRequest::None);
    }

    #[test]
    fn page_links_select_one_installed_copy_on_the_exact_running_origin() {
        let id = "pageapp_0123456789abcdef0123456789abcdef";
        let origin = "http://127.0.0.1:4680";
        let server = "server=http%3A%2F%2F127.0.0.1%3A4680";
        let link = format!("chausar://page-app/{id}?{server}");
        assert_eq!(page_app(&link, origin), Some(id));
        assert_eq!(app_path(&link), None);
        assert_eq!(page_app(&link, "http://127.0.0.1:4681"), None);
        assert_eq!(page_app(&link, "http://[::1]:4680"), None);
        let ipv6 = format!("chausar://page-app/{id}?server=http%3A%2F%2F%5B%3A%3A1%5D%3A4680");
        assert_eq!(page_app(&ipv6, "http://[::1]:4680"), Some(id));
        for other in [
            format!("chausar://page-app/{id}"),
            format!("chausar://page-app/{id}?server="),
            format!("chausar://page-app/{id}?server=https%3A%2F%2Fexample.invalid"),
            format!("chausar://page-app/other/../{id}?{server}"),
            format!("chausar://page-app/%70{}?{server}", &id[1..]),
            format!("chausar://page-app/{id}/?{server}"),
            format!("chausar://page-app/{id}a?{server}"),
            format!("chausar://user@page-app/{id}?{server}"),
            format!("chausar://page-app:80/{id}?{server}"),
            format!("chausar://open/{id}?{server}"),
            format!("{link}&{server}"),
            format!("{link}&workspace=other"),
            format!("{link}&url=https://example.invalid"),
            format!("{link}%2Fother"),
            format!("{link}#"),
            format!("{link}\n"),
        ] {
            assert_eq!(page_app(&other, origin), None, "{other}");
        }
    }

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
    fn a_general_link_cannot_ask_a_screen_for_its_install_dialog() {
        for (link, path) in [
            ("chausar://open?install=1", "/"),
            ("chausar://open/market?panel=package:mcp/notion&install=1", "/market?panel=package:mcp/notion"),
            (
                "chausar://open/playbooks?install=1&panel=package:playbook/sample&install",
                "/playbooks?panel=package:playbook/sample",
            ),
            ("chausar://open/market?&%69nstall=1&&inst%61ll=1&view=apps#install", "/market?view=apps"),
            ("chausar://pair?install=1&code=sample", "/settings/devices?code=sample"),
            // Only that field is taken: a value or a longer name is someone's own.
            ("chausar://open/files?q=install&installation=ins_1", "/files?q=install&installation=ins_1"),
        ] {
            assert_eq!(app_path(link).as_deref(), Some(path), "{link}");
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
