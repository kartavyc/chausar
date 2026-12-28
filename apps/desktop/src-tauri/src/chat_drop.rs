//! A shared chat must be able to hold a dropped file locally, like the file picker.
//! Only a path reported in the last native drop on this exact window may be consumed,
//! once, within 30 seconds. Never use a path supplied by a page to open a file.
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_BYTES: u64 = 32 * 1024 * 1024;
const TTL: Duration = Duration::from_secs(30);

// The locked Wry 0.58.2 passes AppKit points (already flipped to the top
// of the content view) and GTK widget coordinates through Tauri's PhysicalPosition
// unchanged. WebView2 uses physical client pixels. Match Webview::size, which is
// physical on all three. Fractions keep hit-testing independent of page zoom.
fn fraction(x: f64, y: f64, width: u32, height: u32, unit: f64) -> Option<(f64, f64)> {
    let x = x * unit / f64::from(width);
    let y = y * unit / f64::from(height);
    (unit > 0. && (0.0..1.0).contains(&x) && (0.0..1.0).contains(&y)).then_some((x, y))
}

pub fn deliver(window: &tauri::Window, paths: &[PathBuf], position: tauri::PhysicalPosition<f64>) {
    use tauri::{Emitter, EventTarget, Manager};
    let label = window.label();
    let Some(view) = window.get_webview_window(label) else { return };
    if !view.url().is_ok_and(|url| crate::permissions::local(label, &url)) {
        return;
    }
    let Ok(size) = view.as_ref().size() else { return };
    let unit = if cfg!(windows) {
        1.
    } else {
        let Ok(scale) = window.scale_factor() else { return };
        scale
    };
    let Some((x, y)) = fraction(position.x, position.y, size.width, size.height, unit) else { return };
    let files: Vec<_> = paths.iter().filter_map(|path| path.to_str()).collect();
    if files.is_empty() {
        return;
    }
    window.state::<Drops>().remember(label, paths);
    let _ = window.emit_to(
        EventTarget::window(label),
        "files-dropped-at",
        serde_json::json!({ "paths": files, "x": x, "y": y }),
    );
}

struct Batch {
    when: Instant,
    paths: HashMap<String, PathBuf>,
    left: u64,
}

#[derive(Default)]
pub struct Drops(Mutex<HashMap<String, Batch>>);

impl Drops {
    pub fn closed(&self, label: &str) {
        if let Ok(mut batches) = self.0.lock() {
            batches.remove(label);
        }
    }

    pub fn remember(&self, label: &str, paths: &[PathBuf]) {
        let paths = paths.iter().take(64).filter_map(|p| Some((p.to_str()?.to_owned(), p.clone()))).collect();
        if let Ok(mut batches) = self.0.lock() {
            batches.retain(|_, b| b.when.elapsed() < TTL);
            batches.insert(label.to_owned(), Batch { when: Instant::now(), paths, left: MAX_BYTES });
        }
    }

    fn read(&self, label: &str, key: &str, home: &Path) -> Result<Vec<u8>, &'static str> {
        let mut batches = self.0.lock().map_err(|_| "expired")?;
        let batch = batches.get_mut(label).filter(|b| b.when.elapsed() < TTL).ok_or("expired")?;
        let path = batch.paths.remove(key).ok_or("expired")?;
        let meta = fs::symlink_metadata(&path).map_err(|_| "missing")?;
        if meta.is_dir() {
            return Err("folder");
        }
        if !meta.is_file() || !path.is_absolute() {
            return Err("restricted");
        }
        if meta.len() > batch.left {
            return Err("large");
        }
        batch.left -= meta.len();
        drop(batches);
        let path = path.canonicalize().map_err(|_| "missing")?;
        if path.starts_with(home.canonicalize().map_err(|_| "restricted")?) {
            return Err("restricted");
        }
        let file = fs::File::open(path).map_err(|_| "missing")?;
        let current = file.metadata().map_err(|_| "missing")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if current.dev() != meta.dev() || current.ino() != meta.ino() || current.nlink() != 1 {
                return Err("restricted");
            }
        }
        if !current.is_file() || current.len() != meta.len() {
            return Err("missing");
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(meta.len() + 1).read_to_end(&mut bytes).map_err(|_| "missing")?;
        if bytes.len() as u64 != meta.len() {
            return Err("missing");
        }
        Ok(bytes)
    }
}

#[tauri::command]
pub async fn take_chat_drop(
    window: tauri::WebviewWindow,
    path: String,
) -> Result<tauri::ipc::Response, &'static str> {
    use tauri::Manager;
    let url = window.url().map_err(|_| "restricted")?;
    if !matches!(
        (url.scheme(), url.host_str()),
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
    ) {
        return Err("restricted");
    }
    tauri::async_runtime::spawn_blocking(move || {
        let engine = window.state::<Arc<crate::engine::Engine>>();
        window.state::<Drops>().read(window.label(), &path, &engine.home).map(tauri::ipc::Response::new)
    })
    .await
    .map_err(|_| "missing")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_an_agent_window_cannot_claim_an_earlier_drop() {
        let drops = Drops::default();
        for window in ["a", "b"] {
            drops.remember(window, &[PathBuf::from("fixture.txt")]);
        }
        drops.closed("a");
        let batches = drops.0.lock().unwrap();
        assert!(!batches.contains_key("a"));
        assert!(batches.contains_key("b"));
    }

    #[test]
    fn drops_use_the_content_view_at_native_scale() {
        // A 1200 x 800 pt content area, on a 2x display. No title bar offset.
        assert_eq!(fraction(0., 0., 2400, 1600, 2.), Some((0., 0.)));
        assert_eq!(fraction(900., 200., 2400, 1600, 2.), Some((0.75, 0.25)));
        // The same point reported in physical client pixels, and at fractional scale.
        assert_eq!(fraction(1800., 400., 2400, 1600, 1.), Some((0.75, 0.25)));
        assert_eq!(fraction(900., 200., 1500, 1000, 1.25), Some((0.75, 0.25)));
        assert_eq!(fraction(-1., 0., 2400, 1600, 2.), None);
        assert_eq!(fraction(1200., 0., 2400, 1600, 2.), None);
        assert_eq!(fraction(0., 800., 2400, 1600, 2.), None);
        assert_eq!(fraction(0., 0., 0, 0, 1.), None);
        assert_eq!(fraction(f64::NAN, 100., 2400, 1600, 1.), None);
    }

    #[test]
    fn one_use_bound_to_drop_window_and_size() {
        let dir = std::env::temp_dir().join(format!(
            "chausar-chat-drop-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let home = dir.join("engine");
        fs::create_dir_all(&home).unwrap();
        let note = dir.join("note.txt");
        let other = dir.join("other.txt");
        let hidden = home.join("private.txt");
        let large = dir.join("large");
        for p in [&note, &other, &hidden] {
            fs::write(p, b"test").unwrap();
        }
        fs::File::create(&large).unwrap().set_len(MAX_BYTES + 1).unwrap();
        let drops = Drops::default();
        let read = |label, path: &Path| drops.read(label, path.to_str().unwrap(), &home);
        drops.remember("main", &[note.clone(), hidden.clone(), dir.clone(), large.clone()]);
        assert!(read("other", &note).is_err());
        assert!(read("main", &other).is_err());
        assert_eq!(read("main", &note).unwrap(), b"test");
        assert!(read("main", &note).is_err());
        assert_eq!(read("main", &dir), Err("folder"));
        assert_eq!(read("main", &hidden), Err("restricted"));
        assert_eq!(read("main", &large), Err("large"));
        #[cfg(unix)]
        {
            let link = dir.join("linked");
            std::os::unix::fs::symlink(&note, &link).unwrap();
            drops.remember("main", std::slice::from_ref(&link));
            assert_eq!(read("main", &link), Err("restricted"));
        }
        drops.remember("main", std::slice::from_ref(&note));
        drops.0.lock().unwrap().get_mut("main").unwrap().when -= TTL;
        assert_eq!(read("main", &note), Err("expired"));
        fs::remove_dir_all(dir).unwrap();
    }
}
