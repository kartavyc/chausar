//! A local file picker for pixels. No supplied path, rectangle, or noninteractive capture.
//! The webview draws opaque masks and attaches the flattened result only on request.
#[cfg(any(target_os = "linux", windows))]
mod area;
#[cfg(any(target_os = "linux", windows))]
pub use area::{available, unlocked};
#[cfg(not(any(target_os = "linux", windows)))]
pub fn available() -> bool {
    cfg!(target_os = "macos")
}

#[cfg(desktop)]
pub fn select(app: &tauri::AppHandle, source: Option<&tauri::WebviewWindow>) -> Result<Vec<u8>, ()> {
    #[cfg(target_os = "macos")]
    {
        let _ = source;
        mac::select(app)
    }
    #[cfg(any(target_os = "linux", windows))]
    area::select(app, source)
}

#[cfg(desktop)]
pub fn active_local(window: &tauri::WebviewWindow) -> bool {
    window.url().is_ok_and(|url| crate::permissions::local(window.label(), &url))
        && window.is_focused().unwrap_or(false)
        && window.is_visible().unwrap_or(false)
        && !window.is_minimized().unwrap_or(true)
}

#[tauri::command]
pub async fn select_screen(window: tauri::WebviewWindow) -> Result<tauri::ipc::Response, ()> {
    #[cfg(desktop)]
    {
        use tauri::Manager;
        if !active_local(&window) {
            return Err(());
        }
        tauri::async_runtime::spawn_blocking(move || {
            let bytes = select(window.app_handle(), Some(&window))?;
            if !active_local(&window) || !crate::screen_key::unlocked() {
                return Err(());
            }
            Ok(tauri::ipc::Response::new(bytes))
        })
        .await
        .map_err(|_| ())?
    }
    #[cfg(not(desktop))]
    {
        let _ = window;
        Err(())
    }
}

// These controls belong to the local Mac, even if a different computer is
// running the workspace. No permission changes or captures are requested.
fn trusted_main(label: &str, url: &tauri::Url, focused: bool, visible: bool) -> bool {
    label == "main" && crate::permissions::local(label, url) && focused && visible
}

fn ensure_main(window: &tauri::WebviewWindow) -> Result<(), ()> {
    trusted_main(
        window.label(),
        &window.url().map_err(|_| ())?,
        window.is_focused().unwrap_or(false),
        window.is_visible().unwrap_or(false),
    )
    .then_some(())
    .ok_or(())
}

#[tauri::command]
pub fn screen_access(window: tauri::WebviewWindow) -> Result<bool, ()> {
    ensure_main(&window)?;
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGPreflightScreenCaptureAccess() -> bool;
        }
        // SAFETY: No arguments. Preflight only reads this application's state.
        Ok(unsafe { CGPreflightScreenCaptureAccess() })
    }
    #[cfg(not(target_os = "macos"))]
    Err(())
}

#[cfg(any(target_os = "macos", test))]
fn pane(permission: &str) -> Result<&'static str, ()> {
    match permission {
        "microphone" => Ok("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"),
        "screen" => Ok("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"),
        _ => Err(()),
    }
}

#[tauri::command]
pub async fn open_privacy(window: tauri::WebviewWindow, permission: String) -> Result<(), ()> {
    ensure_main(&window)?;
    #[cfg(target_os = "macos")]
    {
        let url = pane(&permission)?;
        tauri::async_runtime::spawn_blocking(move || {
            std::process::Command::new("/usr/bin/open")
                .arg(url)
                .status()
                .map_err(|_| ())?
                .success()
                .then_some(())
                .ok_or(())
        })
        .await
        .map_err(|_| ())?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = permission;
        Err(())
    }
}

#[cfg(test)]
mod permission_tests {
    use super::*;

    #[test]
    fn only_the_active_main_window_can_use_the_two_privacy_panes() {
        let local = tauri::Url::parse(if cfg!(target_os = "windows") {
            "http://tauri.localhost/settings"
        } else {
            "tauri://localhost/settings"
        })
        .unwrap();
        assert!(trusted_main("main", &local, true, true));
        assert!(!trusted_main("main", &local, false, true));
        assert!(!trusted_main("main", &local, true, false));
        assert!(!trusted_main("compact", &local, true, true));
        assert!(!trusted_main("main-1", &local, true, true));
        let remote = tauri::Url::parse("https://team.example.org/").unwrap();
        assert!(!trusted_main("main", &remote, true, true));
        assert!(pane("microphone").unwrap().ends_with("?Privacy_Microphone"));
        assert!(pane("screen").unwrap().ends_with("?Privacy_ScreenCapture"));
        for input in ["", "http://example.org", "camera", "microphone?screen", "-a"] {
            assert!(pane(input).is_err());
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod mac {
    use std::fs;
    use std::os::unix::fs::DirBuilderExt;
    use std::path::PathBuf;
    use std::process::{self, Command};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::SystemTime;

    static PICKING: AtomicBool = AtomicBool::new(false);

    struct Selection(PathBuf);
    impl Selection {
        fn new() -> Result<Self, ()> {
            let t = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_err(|_| ())?;
            let dir = std::env::temp_dir().join(format!("chausar-area-{}-{}", process::id(), t.as_nanos()));
            fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|_| ())?;
            Ok(Self(dir.join("selection.png")))
        }
        fn bytes(&self) -> Result<Vec<u8>, ()> {
            let meta = fs::symlink_metadata(&self.0).map_err(|_| ())?;
            if !meta.is_file() || meta.len() > 32 * 1024 * 1024 {
                return Err(());
            }
            let data = fs::read(&self.0).map_err(|_| ())?;
            if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err(());
            }
            Ok(data)
        }
    }
    impl Drop for Selection {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
            if let Some(dir) = self.0.parent() {
                let _ = fs::remove_dir(dir);
            }
        }
    }

    pub fn select(app: &tauri::AppHandle) -> Result<Vec<u8>, ()> {
        // A held shortcut can repeat. Ignore it instead of covering the picker with an alert.
        if PICKING.swap(true, Ordering::AcqRel) {
            return Ok(Vec::new());
        }
        let result = crate::activity::mac::without_strip(app, pick_area);
        PICKING.store(false, Ordering::Release);
        result
    }

    fn pick_area() -> Result<Vec<u8>, ()> {
        if !crate::screen_key::unlocked() {
            return Err(());
        }
        let path = Selection::new()?;
        let output = Command::new("/usr/sbin/screencapture")
            .args(["-i", "-s", "-x", "-t", "png"])
            .arg(&path.0)
            .output()
            .map_err(|_| ())?;
        if !path.0.exists() && output.stderr.is_empty() {
            return Ok(Vec::new());
        }
        if !output.status.success() || !crate::screen_key::unlocked() {
            return Err(());
        }
        path.bytes()
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn only_png_data_is_returned_and_the_private_copy_is_deleted() {
            let temp = Selection::new().unwrap();
            let path = temp.0.clone();
            assert!(temp.bytes().is_err());
            fs::write(&path, b"invalid").unwrap();
            assert!(temp.bytes().is_err());
            let png = include_bytes!("../icons/32x32.png");
            fs::write(&path, png).unwrap();
            assert_eq!(temp.bytes().unwrap(), png);
            drop(temp);
            assert!(!path.exists());
            assert!(!path.parent().unwrap().exists());
        }
    }
}
