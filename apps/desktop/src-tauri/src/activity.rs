//! The activity strip uses the same aggregate counts as the tray. No webview,
//! connection, workspace name, task title or action link lives in the panel.
#[cfg(target_os = "macos")]
use serde::{Deserialize, Serialize};

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Compact,
    #[default]
    Standard,
    Large,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Preference {
    enabled: bool,
    size: Size,
    #[serde(default)]
    filter: Filter,
    #[serde(default)]
    haptics: bool,
}

/// An opaque key binds one choice to a saved login, never to its list position.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    #[default]
    Local,
    All,
    Computer([u8; 32]),
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Totals {
    online: u32,
    unavailable: u32,
    running: u32,
    waiting: u32,
    approvals: u32,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Read,
    SetEnabled { enabled: bool, expected: bool },
    SetHaptics { haptics: bool, expected: bool },
    SetSize { size: Size, expected: Size },
    SetFilter { filter: Filter, expected: Filter },
    Report { revision: u64, started: u64, totals: Option<Totals> },
}

#[cfg(target_os = "macos")]
#[derive(Serialize)]
#[serde(untagged)]
pub enum Reply {
    Legacy(bool),
    Preference {
        #[serde(flatten)]
        preference: Preference,
        revision: u64,
    },
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub fn activity_strip(
    window: tauri::WebviewWindow,
    server: String,
    enabled: Option<bool>,
    expected: Option<bool>,
    request: Option<Request>,
    hindi: bool,
) -> Result<Reply, &'static str> {
    use tauri::Manager;
    let app = window.app_handle();
    let host = app.state::<std::sync::Arc<crate::Engine>>().conn().ok_or("local")?;
    if request.is_some() && (enabled.is_some() || expected.is_some()) {
        return Err("changed");
    }
    let action = match (request, enabled) {
        (Some(action), _) => action,
        (None, Some(enabled)) => Request::SetEnabled { enabled, expected: expected.ok_or("changed")? },
        (None, None) => Request::Read,
    };
    if host.url != server
        || crate::dock::is_dock(window.label())
        || !window.url().is_ok_and(|url| crate::permissions::local(window.label(), &url))
        || match action {
            Request::Read => false,
            Request::Report { .. } => window.label() != "main",
            _ => !window.is_focused().unwrap_or(false),
        }
    {
        return Err("local");
    }
    let (preference, revision) = mac::setting(app, action, hindi)?;
    Ok(if request.is_some() {
        Reply::Preference { preference, revision }
    } else {
        Reply::Legacy(preference.enabled)
    })
}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
pub fn activity_strip() -> Result<bool, &'static str> {
    Err("unsupported")
}

#[cfg(target_os = "macos")]
pub mod mac;
