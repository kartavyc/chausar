//! The activity strip uses the same aggregate counts as the tray. No webview,
//! connection, workspace name, task title or action link lives in the panel.
#[tauri::command]
pub fn activity_strip(
    window: tauri::WebviewWindow,
    server: String,
    enabled: Option<bool>,
    expected: Option<bool>,
    hindi: bool,
) -> Result<bool, &'static str> {
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager;
        let app = window.app_handle();
        let host = app.state::<std::sync::Arc<crate::Engine>>().conn().ok_or("local")?;
        if host.url != server
            || crate::dock::is_dock(window.label())
            || (enabled.is_some() && !window.is_focused().unwrap_or(false))
        {
            return Err("local");
        }
        mac::setting(app, enabled, expected, hindi)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, server, enabled, expected, hindi);
        Err("unsupported")
    }
}

#[cfg(target_os = "macos")]
pub mod mac;
