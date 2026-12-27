//! A folder for one piece of work that only the owner can read, gone when the work is over.

use chausar_kernel::{Result, new_id};
use std::path::{Path, PathBuf};

pub struct Private(PathBuf);
impl Private {
    pub fn new() -> Result<Self> {
        let d = std::env::temp_dir().join(new_id("chausar"));
        Ok(Self(only_ours(&d)?))
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
    /// A copy of a file, for a program that may not read where it really is.
    pub async fn copy(&self, name: &str, from: &Path) -> Result<PathBuf> {
        let plain = |c: char| if c.is_alphanumeric() || " ._-".contains(c) { c } else { '_' };
        let dir = self.0.join(new_id("file"));
        tokio::fs::create_dir(&dir).await?;
        let copy = dir.join(name.chars().map(plain).collect::<String>().trim_start_matches('.'));
        tokio::fs::copy(from, &copy).await?;
        Ok(copy)
    }
    pub fn put(&self, name: &str, text: &str) -> Result<String> {
        let p = self.0.join(name);
        std::fs::write(&p, text)?;
        Ok(p.to_string_lossy().into_owned())
    }
}
impl Drop for Private {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A folder, made if it is missing, that no other user of this computer can open. Its real path.
pub fn only_ours(d: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(d)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(d.canonicalize()?)
}
