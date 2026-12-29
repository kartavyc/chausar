//! Keep the decision to retry outside the failing renderer. No document URL,
//! engine address, credentials or pending action is carried into a recovery.
use super::policy::{Action, Event, Recovery};
use crate::{
    account_passkey, chat_drop, dock, joined_notices, organization_sign_in, page_apps, permissions,
    screen_key,
};
use std::{sync::Mutex, time::Duration};
use tauri::{AppHandle, Manager, Url, Webview, WindowEvent, Wry, webview::PageLoadEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

#[derive(Default)]
struct State {
    recovery: Mutex<Recovery>,
}

pub fn install(builder: tauri::Builder<Wry>) -> tauri::Builder<Wry> {
    // On macOS installing the hook replaces Wry's unconditional reload.
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|view| handle(view, Event::Terminated));
    let monitor = tauri::plugin::Builder::<Wry>::new("window-recovery")
        .on_webview_ready(|view| {
            if destination(view.label()).is_some() && view.window().label() == view.label() {
                watch(&view);
            }
        })
        .on_page_load(|view, page| {
            if page.event() != PageLoadEvent::Started || view.window().label() != view.label() {
                return;
            }
            if trusted(view.label(), page.url()) {
                watch(view);
            } else if page.url().as_str() != "about:blank" {
                view.state::<State>().recovery.lock().unwrap().navigating(view.label());
            }
        })
        .build();
    builder.manage(State::default()).plugin(monitor).on_window_event(|window, event| {
        let label = window.label();
        let state = window.state::<State>();
        match event {
            WindowEvent::Destroyed => state.recovery.lock().unwrap().closed(label),
            WindowEvent::Focused(false) => state.recovery.lock().unwrap().blurred(label),
            WindowEvent::Focused(true) if state.recovery.lock().unwrap().waiting_for_focus(label) => {
                if let Some(view) = window.get_webview_window(label) {
                    handle(view.as_ref(), Event::Focused);
                }
            }
            _ => {}
        }
    })
}

fn trusted(label: &str, url: &Url) -> bool {
    permissions::local(label, url) || (page_apps::selector(label).is_some() && page_apps::shell_url(url))
}

fn destination(label: &str) -> Option<Url> {
    if page_apps::selector(label).is_some() {
        let url =
            if cfg!(windows) { "http://chausar-page.localhost/index.html" } else { page_apps::LOCATION };
        return Url::parse(url).ok();
    }
    if !permissions::app_label(label) {
        return None;
    }
    let origin = if cfg!(windows) { "http://tauri.localhost/" } else { "tauri://localhost/" };
    let mut url = Url::parse(origin).ok()?;
    url.set_query(Some(if dock::is_dock(label) { "compact=1&recover=1" } else { "recover=1" }));
    Some(url)
}

fn watch(view: &Webview) {
    let ticket = view.state::<State>().recovery.lock().unwrap().watch(view.label());
    if let Some(id) = ticket {
        later(view, Duration::from_secs(15), Event::Check(id));
    }
}

fn later(view: &Webview, delay: Duration, event: Event) {
    let app = view.app_handle().clone();
    let label = view.label().to_owned();
    drop(tauri::async_runtime::spawn(async move {
        tokio::time::sleep(delay).await;
        resume(app, label, event);
    }));
}

pub fn stop(app: &AppHandle) {
    app.state::<State>().recovery.lock().unwrap().stop();
}

// The timer and dialog finish off the UI thread. Resolve the live window on
// the UI thread, then check both its current origin and the outstanding ticket.
fn resume(app: AppHandle, label: String, event: Event) {
    let _ = app.clone().run_on_main_thread(move || {
        if let Some(view) = app.get_webview_window(&label) {
            handle(view.as_ref(), event);
        }
    });
}

fn handle(view: &Webview, event: Event) {
    let window = view.window();
    let label = view.label();
    let Some(target) = destination(label) else { return };
    // A failed initial navigation can leave WKWebView.URL nil. A blank
    // document can only be replaced with a fixed bundled destination.
    let current = view.url().ok();
    if window.label() != label
        || current.as_ref().is_some_and(|url| !trusted(label, url) && url.as_str() != "about:blank")
    {
        return;
    }
    let local = permissions::app_label(label);
    let visible = window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true);
    let state = view.state::<State>();
    let action = state.recovery.lock().unwrap().handle(label, event, visible);
    if local
        && (matches!(event, Event::Terminated)
            || (matches!(event, Event::Timeout(_))
                && matches!(action, Some(Action::Wait(..) | Action::Ask(_)))))
    {
        // Nothing selected or authorized by a lost document should be handed
        // to its replacement. Leave other windows and the running engine alone.
        if label == "main" {
            joined_notices::clear(view.app_handle());
        }
        window.state::<chat_drop::Drops>().closed(label);
        screen_key::desktop::close(&window);
        #[cfg(target_os = "macos")]
        crate::picture::mac::end_source(label);
        organization_sign_in::close_window(view.app_handle(), label);
        account_passkey::close_window(&window);
        if label != "main" || window.is_visible().unwrap_or(false) {
            account_passkey::reopen_window(&window);
        }
    }
    match action {
        Some(Action::Wait(delay, id)) => later(view, delay, Event::Timer(id)),
        Some(Action::Monitor(id)) => later(view, Duration::from_secs(30), Event::Check(id)),
        Some(Action::Probe(id)) => {
            later(view, Duration::from_secs(5), Event::Timeout(id));
            if current.as_ref().is_some_and(|url| trusted(label, url)) {
                let app = view.app_handle().clone();
                let label = label.to_owned();
                // A server outage already has a rendered in-app retry screen.
                // Never ask the engine or read the document's contents here.
                let script = if local {
                    "Boolean(document.getElementById('root')?.firstElementChild)"
                } else {
                    "typeof document.getElementById('refresh')?.onclick === 'function'"
                };
                let _ = view.eval_with_callback(script, move |result| {
                    if result == "true" {
                        resume(app.clone(), label.clone(), Event::Healthy(id));
                    }
                });
            }
        }
        Some(Action::Reload) => {
            watch(view);
            if view.navigate(target).is_err() {
                handle(view, Event::ReloadFailed);
            }
        }
        Some(Action::Ask(id)) => {
            let app = view.app_handle().clone();
            let label = label.to_owned();
            let (message, reload, later) = if crate::locale::hindi(&app) {
                (
                    "यह विंडो नहीं खुल सकी। फिर कोशिश करें? बाद में कोशिश करने के लिए दूसरी विंडो में जाकर वापस आएँ।",
                    "फिर कोशिश करें",
                    "बाद में",
                )
            } else {
                (
                    "This window could not open. Try again? To retry later, switch to another window and come back.",
                    "Try again",
                    "Later",
                )
            };
            app.dialog()
                .message(message)
                .parent(&window)
                .title("Chausar")
                .kind(MessageDialogKind::Error)
                .buttons(MessageDialogButtons::OkCancelCustom(reload.into(), later.into()))
                .show(move |yes| resume(app, label, Event::Answer(id, yes)));
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_window_gets_only_its_own_clean_bundled_page() {
        for (label, query) in
            [("main", "recover=1"), ("main-2", "recover=1"), ("compact", "compact=1&recover=1")]
        {
            let url = destination(label).unwrap();
            assert!(trusted(label, &url));
            assert_eq!(url.path(), "/");
            assert_eq!(url.query(), Some(query));
            assert_eq!(url.fragment(), None);
        }
        let label = format!("compact-{}", "a".repeat(64));
        assert_eq!(destination(&label), destination("compact"));
        let page = format!("page-app-pageapp_{}", "a".repeat(32));
        let url = destination(&page).unwrap();
        assert!(trusted(&page, &url));
        assert!(!trusted("main", &url));
        assert!(!trusted(&page, &destination("main").unwrap()));
        for wrong in ["main-preview", "compact-other", "page-app-invalid", "review", ""] {
            assert_eq!(destination(wrong), None);
        }
    }

    #[test]
    fn server_urls_and_external_documents_are_never_recovery_sources() {
        for address in [
            "https://remote.example.test/",
            "http://127.0.0.1:9999",
            "tauri://user@localhost/",
            "about:blank",
        ] {
            assert!(!trusted("main", &Url::parse(address).unwrap()));
        }
    }
}
