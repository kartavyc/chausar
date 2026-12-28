//! macOS only. Installing Tauri's termination hook replaces Wry's unconditional
//! reload. Keep recovery native, including the decision to try again.
mod policy;

use crate::{
    account_passkey, chat_drop, joined_notices, organization_sign_in, page_apps, permissions, picture,
    screen_key,
};
use policy::{Action, Event, Recovery};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager, Webview, WindowEvent, Wry};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

#[derive(Default)]
struct State {
    recovery: Mutex<Recovery>,
    hindi: AtomicBool,
}

pub fn install(builder: tauri::Builder<Wry>) -> tauri::Builder<Wry> {
    builder
        .manage(State::default())
        .on_web_content_process_terminate(|view| handle(view, Event::Terminated))
        .on_window_event(|window, event| {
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

pub fn language(app: &AppHandle, hindi: bool) {
    app.state::<State>().hindi.store(hindi, Ordering::Relaxed);
}

pub fn navigating(view: &Webview) {
    view.state::<State>().recovery.lock().unwrap().navigating(view.label());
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
    let local = view.url().is_ok_and(|url| permissions::local(label, &url));
    if window.label() != label || !(local || page_apps::window_command(view, "desktop_page_window")) {
        return;
    }
    let visible = window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true);
    let state = view.state::<State>();
    let action = state.recovery.lock().unwrap().handle(label, event, visible);
    if local && matches!(event, Event::Terminated) {
        // Nothing selected or authorized by a lost document should be handed
        // to its replacement. Leave other windows and the running engine alone.
        if label == "main" {
            joined_notices::clear(view.app_handle());
        }
        window.state::<chat_drop::Drops>().closed(label);
        screen_key::desktop::close(&window);
        picture::mac::end_source(label);
        organization_sign_in::close_window(view.app_handle(), label);
        account_passkey::close_window(&window);
        if label != "main" || window.is_visible().unwrap_or(false) {
            account_passkey::reopen_window(&window);
        }
    }
    match action {
        Some(Action::Wait(delay, id)) => {
            let app = view.app_handle().clone();
            let label = label.to_owned();
            drop(tauri::async_runtime::spawn(async move {
                tokio::time::sleep(delay).await;
                resume(app, label, Event::Timer(id));
            }));
        }
        Some(Action::Reload) => {
            if view.reload().is_err() {
                handle(view, Event::ReloadFailed);
            }
        }
        Some(Action::Ask(id)) => {
            let app = view.app_handle().clone();
            let label = label.to_owned();
            let (message, reload, later) = if state.hindi.load(Ordering::Relaxed) {
                (
                    "यह विंडो अचानक बंद हो गई। इसे फिर से लोड करें? अगर ऐसा दोबारा हो, तो Chausar बंद करके फिर से खोलें।",
                    "फिर से लोड करें",
                    "बाद में",
                )
            } else {
                (
                    "This window stopped unexpectedly. Reload it? If this keeps happening, quit and reopen Chausar.",
                    "Reload",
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
