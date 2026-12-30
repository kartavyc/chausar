//! Only the installed floating dock can place itself. AppKit keeps the display
//! identities and coordinates. The page gets directions and a revisioned menu.
use super::Placement;
use serde_json::Value;
use std::ffi::{CStr, CString, c_char, c_void};
use tauri::WebviewWindow;

unsafe extern "C" {
    fn chausar_place_dock(
        view: *mut c_void,
        profile: *const c_char,
        left: u8,
        size: u8,
        revision: u32,
        choice: i32,
    ) -> *mut c_char;
    fn free(ptr: *mut c_void);
}

pub(super) async fn apply(window: &WebviewWindow, placement: Placement) -> Result<Value, String> {
    const FAILED: &str = "Cannot place the dock.";
    let profile = CString::new(placement.profile).map_err(|_| FAILED)?;
    let left = u8::from(placement.side == "left");
    let size = match placement.size.as_str() {
        "small" => 0,
        "large" => 2,
        _ => 1,
    };
    let (revision, choice) = placement.choice.map_or((0, -1), |c| (c.revision, i32::from(c.index)));
    let (send, mut receive) = tauri::async_runtime::channel(1);
    let source = window.clone();
    window
        .with_webview(move |view| {
            if source.label() != "compact"
                || source.as_ref().window().label() != "compact"
                || !source.url().is_ok_and(|url| crate::permissions::local(source.label(), &url))
            {
                return;
            }
            // The WKWebView is borrowed only during this main-thread callback.
            // AppKit returns an owned copy of the menu, or null on failure.
            unsafe {
                let menu = chausar_place_dock(view.inner(), profile.as_ptr(), left, size, revision, choice);
                if !menu.is_null() {
                    let result = serde_json::from_slice(CStr::from_ptr(menu).to_bytes());
                    free(menu.cast());
                    if let Ok(value) = result {
                        let _ = send.try_send(value);
                    }
                }
            }
        })
        .map_err(|_| FAILED)?;
    receive.recv().await.ok_or_else(|| FAILED.into())
}
