//! A window can only change its own backdrop. The shared preference lives in the
//! installed UI. The floating dock, isolated pages and native panels stay solid.
use tauri::WebviewWindow;

#[derive(serde::Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum Backdrop {
    Solid = 0,
    Translucent = 1,
    Blurred = 2,
}

#[cfg(any(target_os = "macos", test))]
fn eligible(label: &str, owner: &str, url: &tauri::Url) -> bool {
    label == owner && label != "compact" && crate::permissions::local(label, url)
}

#[tauri::command]
pub async fn window_backdrop(window: WebviewWindow, mode: Backdrop) -> Result<&'static str, ()> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn chausar_window_backdrop(view: *mut std::ffi::c_void, mode: u8) -> u8;
        }
        let (send, mut receive) = tauri::async_runtime::channel(1);
        let source = window.clone();
        window
            .with_webview(move |view| {
                let owner = source.as_ref().window();
                if !source.url().is_ok_and(|url| eligible(source.label(), owner.label(), &url)) {
                    return;
                }
                // Tauri holds the WKWebView on the AppKit thread for this callback only.
                let applied = unsafe { chausar_window_backdrop(view.inner(), mode as u8) };
                let _ = send.try_send(applied);
            })
            .map_err(|_| ())?;
        match receive.recv().await {
            Some(0) => Ok("solid"),
            Some(1) => Ok("translucent"),
            Some(2) => Ok("blurred"),
            Some(3) => Ok("accessibility"),
            _ => Err(()),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, mode);
        Err(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_installed_desks_and_dedicated_agent_windows_can_change_their_own_backdrop() {
        let origin = if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" };
        let local = tauri::Url::parse(&format!("{origin}/index.html?compact=1")).unwrap();
        let remote = tauri::Url::parse("https://other.example.test").unwrap();
        for label in ["main", "main-2", &format!("compact-{}", "ab".repeat(32))] {
            assert!(eligible(label, label, &local));
            assert!(!eligible(label, label, &remote));
            assert!(!eligible(label, "main-3", &local));
        }
        for label in ["compact", "compact-other", "main-preview", "page-1"] {
            assert!(!eligible(label, label, &local));
        }
        for (name, code) in [("solid", 0), ("translucent", 1), ("blurred", 2)] {
            assert_eq!(serde_json::from_value::<Backdrop>(name.into()).unwrap() as u8, code);
        }
        assert!(serde_json::from_str::<Backdrop>("true").is_err());
        assert!(serde_json::from_str::<Backdrop>(r#""other""#).is_err());
    }
}
