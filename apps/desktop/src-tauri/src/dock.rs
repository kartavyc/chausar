//! One floating dock and a normal, independently resizable window per agent.
//! Only the bundled page is loaded. Labels and URLs contain no chat or login details.
use serde_json::Value;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow};

fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}

pub fn is_dock(label: &str) -> bool {
    label == "compact" || label.strip_prefix("compact-").is_some_and(valid_key)
}

fn agent_label(key: &str) -> Option<String> {
    valid_key(key).then(|| format!("compact-{key}"))
}

// Serialize concurrent launches from separate desks. Tauri owns the live set:
// closing a window drops its entry, so the next open builds a fresh webview.
fn open_agent(app: &AppHandle, key: &str) -> Result<(), String> {
    static OPEN: Mutex<()> = Mutex::new(());
    let label = agent_label(key).ok_or("Invalid agent window.")?;
    let _opening = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let window = if let Some(w) = app.get_webview_window(&label) {
        w
    } else {
        super::window(app, &label, WebviewUrl::App("index.html?compact=1".into()))
            .title("Chausar")
            .inner_size(560.0, 760.0)
            .min_inner_size(380.0, 480.0)
            .build()
            .map_err(|e| e.to_string())?
    };
    focus(&window).map_err(|e| e.to_string())
}

fn focus(w: &WebviewWindow) -> tauri::Result<()> {
    w.show()?;
    w.unminimize()?;
    w.set_focus()?;
    w.emit_to(w.label(), "dock-shown", ())
}

pub fn toggle(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("compact")
        && w.is_visible().unwrap_or(false)
    {
        let _ = hide(&w);
        return;
    }
    if crate::ready_to_open(app)
        && let Err(e) = open(app)
    {
        eprintln!("Agent dock: {e}");
    }
}

pub fn title(hindi: bool) -> String {
    use crate::locale::menu::{DOCK, t};
    format!("Chausar · {}", t(hindi, DOCK))
}

fn open(app: &AppHandle) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window("compact") {
        return focus(&w);
    }
    super::window(app, "compact", WebviewUrl::App("index.html?compact=1".into()))
        .title(title(crate::locale::hindi(app)))
        .inner_size(410.0, 610.0)
        .min_inner_size(350.0, 390.0)
        .always_on_top(true)
        .resizable(true)
        .skip_taskbar(true)
        .build()?;
    Ok(())
}

fn hide(w: &WebviewWindow) -> tauri::Result<()> {
    w.emit_to(w.label(), "dock-hidden", ())?;
    w.hide()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    side: String,
    size: String,
    profile: String,
    #[cfg(target_os = "macos")]
    choice: Option<Choice>,
}

#[cfg(target_os = "macos")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    revision: u32,
    index: u16,
}

#[cfg(target_os = "macos")]
mod placement;

#[cfg(not(target_os = "macos"))]
fn place(w: &WebviewWindow, side: &str, size: &str) -> tauri::Result<()> {
    use crate::placement_policy::{Placement, current};
    use tauri::{PhysicalPosition, PhysicalSize};
    let placement = current();
    if placement == Placement::Tiled {
        return Ok(());
    }
    let Some(m) = w.current_monitor()?.or(w.primary_monitor()?) else { return Ok(()) };
    let bounds = m.work_area();
    let scale = m.scale_factor();
    let (width, height) = match size {
        "small" => (370.0, 490.0),
        "large" => (500.0, 740.0),
        _ => (410.0, 610.0),
    };
    let margin = (16.0 * scale) as u32;
    let fit = |value: f64, available: u32| {
        ((value * scale) as u32).min(available.saturating_sub(2 * margin).max(1))
    };
    w.set_size(PhysicalSize::new(fit(width, bounds.size.width), fit(height, bounds.size.height)))?;
    #[cfg(any(target_os = "linux", test))]
    if placement == Placement::Wayland {
        return Ok(());
    }
    let outer = w.outer_size()?;
    let offset = |length: u32, extent: u32, far: bool| {
        let spare = length.saturating_sub(extent);
        if far { spare.saturating_sub(margin) as i32 } else { spare.min(margin) as i32 }
    };
    w.set_position(PhysicalPosition::new(
        bounds.position.x + offset(bounds.size.width, outer.width, side != "left"),
        bounds.position.y + offset(bounds.size.height, outer.height, true),
    ))
}

fn valid_chat_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

// A different workspace or server may now be active in the main window.
// Its existing chat-link gate checks the destination and current reader again.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Destination {
    server: String,
    workspace: String,
    agent: String,
}

impl Destination {
    fn path(&self, chat: &str) -> Option<String> {
        let server = tauri::Url::parse(&self.server).ok()?;
        if !matches!(server.scheme(), "http" | "https")
            || server.origin().ascii_serialization() != self.server
            || ![chat, &self.workspace, &self.agent].iter().all(|id| valid_chat_id(id))
            || matches!(chat, "new" | "people")
        {
            return None;
        }
        let mut link = tauri::Url::parse(&format!("chausar://open/chat/{chat}")).ok()?;
        link.query_pairs_mut()
            .append_pair("chat-link", "1")
            .append_pair("server", &self.server)
            .append_pair("workspace", &self.workspace)
            .append_pair("agent", &self.agent);
        super::app_path(link.as_str())
    }
}

#[tauri::command]
pub async fn agent_dock(
    window: WebviewWindow,
    action: String,
    placement: Option<Placement>,
    chat: Option<String>,
    key: Option<String>,
    destination: Option<Destination>,
) -> Result<Option<Value>, String> {
    let app = window.app_handle();
    let label = window.label();
    if action == "open"
        && let Some(key) = key
    {
        if is_dock(label) {
            return Err("Open this window from the main desk.".into());
        }
        return open_agent(app, &key).map(|()| None);
    }
    // The dedicated page checks its draft before either action. Requesting
    // close again here would re-enter its native close listener.
    if label != "compact" && is_dock(label) {
        return match action.as_str() {
            "close" => window.destroy().map_err(|e| e.to_string()),
            "full" => {
                let path = destination.and_then(|d| d.path(chat.as_deref()?)).ok_or("Invalid chat.")?;
                super::navigate(app, path);
                window.destroy().map_err(|e| e.to_string())
            }
            _ => Err("Unknown agent window control.".into()),
        }
        .map(|()| None);
    }
    let result = match action.as_str() {
        "open" => open(app),
        _ if window.label() != "compact" => return Err("Use this control in the agent dock.".into()),
        "hide" => hide(&window),
        "place" => {
            let placement = placement.filter(|p| valid_key(&p.profile)).ok_or("Invalid placement.")?;
            #[cfg(target_os = "macos")]
            return placement::apply(&window, placement).await.map(Some);
            #[cfg(not(target_os = "macos"))]
            place(&window, &placement.side, &placement.size)
        }
        "full" => {
            let path = match chat {
                None => "/chat".into(),
                Some(id) if valid_chat_id(&id) => format!("/chat/{id}"),
                _ => return Err("Invalid chat.".into()),
            };
            super::navigate(app, path);
            hide(&window)
        }
        _ => return Err("Unknown dock control.".into()),
    };
    result.map(|()| None).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_agent_labels_are_stable_and_restricted() {
        let first = "ab".repeat(32);
        let second = "cd".repeat(32);
        let a = agent_label(&first).unwrap();
        assert_eq!(agent_label(&first).unwrap(), a);
        assert_ne!(agent_label(&second).unwrap(), a);
        assert!(is_dock(&a));
        assert_ne!(a, "compact");
        for bad in ["", "main", "../chat", &first[..63], &"G".repeat(64), &format!("{first}?x")] {
            assert!(agent_label(bad).is_none());
            assert!(!is_dock(&format!("compact-{bad}")));
        }
    }

    #[test]
    fn returning_to_the_main_window_keeps_the_scoped_chat_gate() {
        let mut d = Destination {
            server: "https://team.example.test".into(),
            workspace: "ws_1".into(),
            agent: "a_1".into(),
        };
        assert_eq!(
            d.path("c_1").unwrap(),
            "/chat/c_1?chat-link=1&server=https%3A%2F%2Fteam.example.test&workspace=ws_1&agent=a_1"
        );
        for bad in ["new", "people", "other?team", "/settings"] {
            assert!(d.path(bad).is_none());
        }
        d.server.push_str("/path");
        assert!(d.path("c_1").is_none());
    }

    #[test]
    fn only_a_chat_identifier_is_accepted() {
        assert!(valid_chat_id("conv_2-x"));
        for bad in ["", "../settings", "/chat", "?other=1", "a#x", "https://example.org"] {
            assert!(!valid_chat_id(bad));
        }
    }
}
