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

struct Batch {
    when: Instant,
    paths: HashMap<String, PathBuf>,
    left: u64,
}

#[derive(Default)]
pub struct Drops(Mutex<HashMap<String, Batch>>);

impl Drops {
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
