//! Chrome still needs a profile directory even though the page lives in an
//! off-the-record context. Never use or clear a normal profile. A per-session
//! lock avoids removing a live session when a second engine opens this home.
use chausar_kernel::{Home, Result};
use std::fs::{self, File};
use std::path::PathBuf;

pub(super) struct Folder {
    pub path: PathBuf,
    _lease: File,
}

fn root(home: &Home) -> Result<PathBuf> {
    let root = home.root().join("browser-temporary");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    if let Err(e) = builder.create(&root)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(e.into());
    }
    if !root.symlink_metadata()?.is_dir() {
        return Err(super::unavailable());
    }
    Ok(root)
}

impl Folder {
    pub fn new(home: &Home) -> Result<Self> {
        let path = root(home)?.join(uuid::Uuid::new_v4().simple().to_string());
        fs::create_dir(&path)?;
        let lease = File::create_new(path.join("lease"))?;
        lease.try_lock().map_err(|_| super::unavailable())?;
        Ok(Self { path, _lease: lease })
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        clear(&self.path);
    }
}

pub(super) fn cleanup(home: &Home) {
    if !home.root().join("browser-temporary").exists() {
        return;
    }
    let Ok(items) = root(home).and_then(|root| Ok(fs::read_dir(root)?)) else { return };
    for item in items.flatten() {
        let path = item.path();
        let lease = path.join("lease");
        if item
            .file_name()
            .to_str()
            .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            && item.file_type().is_ok_and(|t| t.is_dir())
            && lease.symlink_metadata().is_ok_and(|t| t.is_file())
            && let Ok(file) = File::options().read(true).write(true).open(lease)
            && file.try_lock().is_ok()
        {
            clear(&path);
        }
    }
}

// Keep the marker intact for next launch if Chrome is still exiting.
fn clear(path: &std::path::Path) {
    let profile = path.join("profile");
    if let Err(e) = fs::remove_dir_all(profile)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return;
    }
    let _ = fs::remove_file(path.join("lease"));
    let _ = fs::remove_dir(path);
}
