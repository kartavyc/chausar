//! Only an interactive native picker may decide the rectangle. Keep the dock
//! out of the way, and never use screen, clipboard or file capture as fallback.
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewWindow};

mod region;
use region::{MAX_BYTES, Region};
#[cfg(target_os = "linux")]
#[path = "area/linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "area/windows.rs"]
mod platform;
pub use platform::{available, unlocked};

struct Hidden(Vec<WebviewWindow>);
impl Drop for Hidden {
    fn drop(&mut self) {
        for window in self.0.drain(..) {
            let _ = window.show();
        }
    }
}

fn monitors(app: &AppHandle) -> Result<Vec<Region>, ()> {
    Ok(app
        .available_monitors()
        .map_err(|_| ())?
        .iter()
        .map(|m| Region {
            x: m.position().x,
            y: m.position().y,
            width: m.size().width,
            height: m.size().height,
        })
        .collect())
}

pub fn select(app: &AppHandle, source: Option<&WebviewWindow>) -> Result<Vec<u8>, ()> {
    static PICKING: Mutex<()> = Mutex::new(());
    let Ok(_guard) = PICKING.try_lock() else { return Ok(Vec::new()) };
    if !available() || !unlocked() {
        return Err(());
    }
    let before = monitors(app)?;
    if source.is_some_and(|w| !super::active_local(w)) {
        return Err(());
    }
    let mut hidden = Hidden(Vec::new());
    for window in app.webview_windows().into_values() {
        // The floating dock is always on top. Leave already hidden and minimized
        // windows alone, and never raise the main desk for a global shortcut.
        if (window.label() == "compact" || source.is_some_and(|w| w.label() == window.label()))
            && window.is_visible().map_err(|_| ())?
            && !window.is_minimized().map_err(|_| ())?
        {
            window.hide().map_err(|_| ())?;
            hidden.0.push(window);
        }
    }
    let picked = platform::pick(&before);
    drop(hidden);
    if let Some(w) = source
        && w.url().is_ok_and(|url| crate::permissions::local(w.label(), &url))
    {
        let _ = w.set_focus();
    }
    let Some((area, bytes)) = picked? else { return Ok(Vec::new()) };
    if !area.inside(&before) || !area.matches(&bytes) || monitors(app)? != before || !unlocked() {
        return Err(());
    }
    // The picker temporarily owns focus. Re-check the original local window
    // after restoration and the potentially slow session probe.
    if source.is_some_and(|w| !super::active_local(w)) {
        return Err(());
    }
    Ok(bytes)
}

// Read concurrently so a full pipe cannot strand an overlay. Diagnostic output
// from a system helper is private. A timeout, signal or truncated result fails closed.
fn run(command: &mut Command, limit: usize, seconds: u64) -> Result<(Option<i32>, Vec<u8>), ()> {
    let mut child =
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| ())?;
    let stdout = child.stdout.take().ok_or(())?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(|_| ())?;
        (bytes.len() <= limit).then_some(bytes).ok_or(())
    });
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok((status.code(), reader.join().map_err(|_| ())??)),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(());
            }
        }
    }
}
