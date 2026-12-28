use super::{Error, LocalFailure, Result, Transport, changed, new_id};
use crate::mcp_place::Place;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAX: u64 = 512 * 1024 * 1024;
const PREFIX: &str = "chausar-mcp-";

fn invalid() -> Error {
    Error::invalid("Choose the full path to a trusted standalone MCP executable for this computer.")
}

// Windows canonicalization adds a verbatim prefix that the desktop field need not include.
fn local(path: &Path) -> &Path {
    #[cfg(windows)]
    if let Some(s) = path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        return Path::new(s);
    }
    path
}

// Only regular native programs. A shebang or an archive would add another, unreviewed launch.
pub(super) fn inspect(source: &str, mut out: Option<&mut File>) -> Result<String> {
    let path = local(Path::new(source));
    if source.len() > 4096
        || source.chars().any(char::is_control)
        || !path.is_absolute()
        || source.starts_with("//")
        || (cfg!(windows) && !matches!(path.to_str().and_then(|p| p.as_bytes().get(1)), Some(b':')))
        || crate::mcp_launch::database_file(path)
        || local(&path.canonicalize().map_err(|_| invalid())?) != path
    {
        return Err(invalid());
    }
    let meta = path.symlink_metadata().map_err(|_| invalid())?;
    if !meta.is_file() || !(32..=MAX).contains(&meta.len()) {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 || meta.mode() & 0o111 == 0 {
            return Err(invalid());
        }
    }
    let mut input = File::open(path).map_err(|_| invalid())?.take(MAX + 1);
    let mut header = [0; 4];
    input.read_exact(&mut header).map_err(|_| invalid())?;
    let native = if cfg!(target_os = "macos") {
        matches!(header, [0xcf, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe] | [0xca, 0xfe, 0xba, 0xbf])
    } else if cfg!(windows) {
        header.starts_with(b"MZ")
    } else {
        header == *b"\x7fELF"
    };
    if !native {
        return Err(invalid());
    }
    let mut hash = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    buf[..4].copy_from_slice(&header);
    let mut n = 4;
    let mut size = 0;
    while n > 0 {
        size += n as u64;
        if size > MAX {
            return Err(invalid());
        }
        hash.update(&buf[..n]);
        if let Some(file) = &mut out {
            file.write_all(&buf[..n]).map_err(|_| invalid())?;
        }
        n = input.read(&mut buf).map_err(|_| invalid())?;
    }
    if size != meta.len() {
        return Err(changed());
    }
    Ok(hex::encode(hash.finalize()))
}

pub(super) struct Staged {
    path: PathBuf,
    keep: bool,
}

impl Staged {
    pub(super) fn command(&self) -> Result<String> {
        let path = local(&self.path).to_str().ok_or_else(invalid)?;
        #[cfg(windows)]
        let path = path.replace('\\', "/");
        Ok(path.to_owned())
    }

    pub(super) fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(super) fn stage(root: &Path, source: &str, expected: &str) -> Result<Staged> {
    if !root.symlink_metadata().map_err(|_| invalid())?.is_dir() {
        return Err(invalid());
    }
    let name = format!("{PREFIX}{expected}-{}{}", new_id("bin"), std::env::consts::EXE_SUFFIX);
    let path = root.canonicalize().map_err(|_| invalid())?.join(name);
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path).map_err(|_| invalid())?;
    let copy = Staged { path, keep: false };
    if inspect(source, Some(&mut file))? != expected {
        return Err(changed());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o500)).map_err(|_| invalid())?;
    }
    file.sync_all().map_err(|_| invalid())?;
    Ok(copy)
}

// Keep the pin in the managed command itself so it follows workspace offers too. Use the
// digest of the resolved file that startup just computed, including on launches after restart.
pub(super) fn managed(t: &Transport, place: &Place) -> Result<bool> {
    let Transport::Stdio { command, .. } = t else { return Ok(false) };
    let path = Path::new(command);
    let Some((expected, _)) = path
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|name| name.strip_prefix(PREFIX))
        .and_then(|name| name.split_once("-bin_"))
    else {
        return Ok(false);
    };
    if !matches!(place, Place::Program { path: Some(real), sha256: Some(hash), .. }
        if local(Path::new(real)) == path && hash == expected)
    {
        return Err(LocalFailure::Integrity.error());
    }
    Ok(true)
}
