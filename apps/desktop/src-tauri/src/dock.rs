//! One small chat window, kept in the visible work area of its monitor. It
//! always loads the bundled interface. No caller can supply a URL or script.
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow};

pub fn toggle(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("compact")
        && w.is_visible().unwrap_or(false)
    {
        let _ = hide(&w);
        return;
    }
    if let Err(e) = open(app) {
        eprintln!("Agent dock: {e}");
    }
}

fn open(app: &AppHandle) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window("compact") {
        w.show()?;
        w.unminimize()?;
        w.set_focus()?;
        return w.emit("dock-shown", ());
    }
    super::window(app, "compact", WebviewUrl::App("index.html?compact=1".into()))
        .title("Chausar · Agent dock")
        .inner_size(410.0, 610.0)
        .min_inner_size(350.0, 390.0)
        .always_on_top(true)
        .resizable(true)
        .skip_taskbar(true)
        .build()?;
    Ok(())
}

fn hide(w: &WebviewWindow) -> tauri::Result<()> {
    w.emit("dock-hidden", ())?;
    w.hide()
}

fn place(w: &WebviewWindow, side: &str, size: &str) -> tauri::Result<()> {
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

#[tauri::command]
pub async fn agent_dock(
    app: AppHandle,
    window: WebviewWindow,
    action: String,
    side: Option<String>,
    size: Option<String>,
    chat: Option<String>,
) -> Result<(), String> {
    let result = match action.as_str() {
        "open" => open(&app),
        _ if window.label() != "compact" => return Err("Use this control in the agent dock.".into()),
        "hide" => hide(&window),
        "place" => place(&window, side.as_deref().unwrap_or("right"), size.as_deref().unwrap_or("normal")),
        "full" => {
            let path = match chat {
                None => "/chat".into(),
                Some(id) if valid_chat_id(&id) => format!("/chat/{id}"),
                _ => return Err("Invalid chat.".into()),
            };
            super::navigate(&app, &path);
            hide(&window)
        }
        _ => return Err("Unknown dock control.".into()),
    };
    result.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_chat_identifier_is_accepted() {
        assert!(valid_chat_id("conv_2-x"));
        for bad in ["", "../settings", "/chat", "?other=1", "a#x", "https://example.org"] {
            assert!(!valid_chat_id(bad));
        }
    }
}
