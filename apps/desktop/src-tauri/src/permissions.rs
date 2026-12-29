//! Native capabilities belong to the installed interface. The engine a person connects
//! to (on this computer or elsewhere) is data, never an extra privileged web origin.
use tauri::webview::{PermissionKind, PermissionResponse};
use tauri::{Url, Webview, ipc::Invoke};

pub(crate) fn app_label(label: &str) -> bool {
    label == "main"
        || crate::dock::is_dock(label)
        || label.strip_prefix("main-").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The URL forms Tauri can give app pages. For opening a link, any of these
/// can be mapped back to the local path. For privileges, also match the platform.
pub fn app_link(url: &Url) -> bool {
    matches!(
        (url.scheme(), url.host_str()),
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
    ) && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

fn installed(label: &str, url: &Url, windows: bool) -> bool {
    app_label(label) && app_link(url) && (windows == (url.scheme() != "tauri"))
}

pub fn local(label: &str, url: &Url) -> bool {
    installed(label, url, cfg!(target_os = "windows"))
}

pub fn main_local(label: &str, window_label: &str, url: &Url) -> bool {
    label == window_label && !crate::dock::is_dock(label) && local(label, url)
}

/// Also check at script execution time, including on engine restart. On WebKit
/// location.origin can be opaque for custom schemes, so compare protocol + host.
pub fn local_script(body: &str) -> String {
    let guard = include_str!("local.js");
    let windows = cfg!(target_os = "windows");
    format!("(function(){{{guard}inChausar({windows},function(){{{body}}});}})();")
}

/// Tauri plugin permissions and application commands have separate dispatch paths.
/// Apply the same local boundary to every application command, including future ones.
pub fn trusted(handler: impl Fn(Invoke) -> bool) -> impl Fn(Invoke) -> bool {
    move |request| {
        // Saved sign-ins apply a stricter window check before decoding the IPC body.
        if request.message.command() == crate::saved_signins::COMMAND {
            crate::saved_signins::dispatch(request);
            return true;
        }
        let view = request.message.webview_ref();
        if view.url().is_ok_and(|url| local(view.label(), &url))
            || crate::page_apps::window_command(view, request.message.command())
        {
            handler(request)
        } else {
            request.resolver.reject("local");
            true
        }
    }
}

pub fn microphone_only(view: Webview, kind: PermissionKind) -> PermissionResponse {
    capture(kind, || {
        view.url().is_ok_and(|url| local(view.label(), &url))
            && view.window().is_visible().unwrap_or(false)
            && view.window().is_focused().unwrap_or(false)
    })
}

fn capture(kind: PermissionKind, active_local: impl FnOnce() -> bool) -> PermissionResponse {
    match kind {
        PermissionKind::Microphone if active_local() => PermissionResponse::Allow,
        PermissionKind::Microphone | PermissionKind::Camera | PermissionKind::DisplayCapture => {
            PermissionResponse::Deny
        }
        _ => PermissionResponse::Default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_desktop_entry_points_keep_their_native_controls() {
        for (base, windows) in [
            ("tauri://localhost", false),
            ("http://tauri.localhost", true),
            ("https://tauri.localhost", true),
        ] {
            for (label, path) in [
                ("main", "/"),
                ("main-2", "/chat/new"),
                ("main-120", "/settings/devices?view=team"),
                ("compact", "/index.html?compact=1"),
            ] {
                let url = Url::parse(&format!("{base}{path}")).unwrap();
                assert!(installed(label, &url, windows));
                assert!(!installed(label, &url, !windows));
                assert!(!installed("development", &url, windows));
                assert!(!installed("main-preview", &url, windows));
            }
        }
    }

    #[test]
    fn agent_windows_have_only_the_same_local_privileges_as_the_dock() {
        let label = format!("compact-{}", "a".repeat(64));
        let base = if cfg!(target_os = "windows") { "http://tauri.localhost" } else { "tauri://localhost" };
        let page = Url::parse(&format!("{base}/index.html?compact=1")).unwrap();
        assert!(local(&label, &page));
        assert!(!main_local(&label, &label, &page));
        assert!(!local("compact-other", &page));
        assert!(!local(&label, &Url::parse("https://team.example.test/").unwrap()));
    }

    #[test]
    fn server_addresses_are_not_native_pages() {
        for address in [
            "https://team.example.test/pair",
            "http://127.0.0.1:7654/",
            "tauri://preview/",
            "https://tauri.localhost:8443/",
            "tauri://name@localhost/",
            "about:blank",
        ] {
            assert!(!app_link(&Url::parse(address).unwrap()), "{address}");
        }
    }

    #[test]
    fn active_local_voice_keeps_the_mic_without_other_capture_grants() {
        use PermissionResponse::{Allow, Deny};
        assert!(matches!(capture(PermissionKind::Microphone, || true), Allow));
        assert!(matches!(capture(PermissionKind::Microphone, || false), Deny));
        for kind in [PermissionKind::Camera, PermissionKind::DisplayCapture] {
            assert!(matches!(capture(kind, || true), Deny));
        }
    }
}
