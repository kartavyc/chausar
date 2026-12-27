//! A local file picker for pixels. No supplied path, rectangle, or noninteractive capture.
//! The webview draws opaque masks and attaches the flattened result only on request.
#[tauri::command]
pub async fn select_screen(window: tauri::WebviewWindow) -> Result<tauri::ipc::Response, ()> {
    #[cfg(target_os = "macos")]
    {
        let url = window.url().map_err(|_| ())?;
        if url.scheme() != "tauri"
            || url.host_str() != Some("localhost")
            || !window.is_focused().unwrap_or(false)
        {
            return Err(());
        }
        use tauri::Manager;
        let app = window.app_handle().clone();
        tauri::async_runtime::spawn_blocking(move || mac::select(&app))
            .await
            .map_err(|_| ())?
            .map(tauri::ipc::Response::new)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        Err(())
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
        let path = Selection::new()?;
        let output = Command::new("/usr/sbin/screencapture")
            .args(["-i", "-s", "-x", "-t", "png"])
            .arg(&path.0)
            .output()
            .map_err(|_| ())?;
        if !path.0.exists() && output.stderr.is_empty() {
            return Ok(Vec::new());
        }
        if !output.status.success() {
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
