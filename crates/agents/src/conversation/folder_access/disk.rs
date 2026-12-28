use super::super::{ProjectEntry, ProjectEntryKind, ProjectFileText, ProjectListing, unavailable};
use crate::conversation::folders::Root;
use chausar_kernel::Result;
use rustix::fs::{self, Dir, FileType, Mode, OFlags, Stat};
use std::fs::{File, Metadata};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Component;

const DIRECTORY: OFlags =
    OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);
const READ: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::NOCTTY)
    .union(OFlags::CLOEXEC);
// The tool envelope can double some characters when it serializes the text.
const MAX_BYTES: usize = 7500;
const MAX_ENTRIES: usize = 48;
const MAX_SCANNED: usize = 1024;
const MAX_NAMES_BYTES: usize = 4096;

fn visible(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 240
        || name.starts_with('.')
        || name != name.trim()
        || name.contains(['/', '\\', ':'])
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return false;
    }
    let name = name.to_uppercase().to_lowercase();
    !matches!(
        name.as_str(),
        "private"
            | "secrets"
            | "credentials"
            | "credentials.json"
            | "auth.json"
            | "keychains"
            | "application support"
            | "appdata"
            | "codex_home"
            | "claude_config_dir"
            | "node_modules"
    ) && ![".pem", ".key", ".p12", ".pfx", ".kdbx", ".keychain", ".keychain-db"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

pub(super) fn check_path(path: &str, allow_root: bool) -> Result<()> {
    if (allow_root && path.is_empty())
        || (path.len() <= 1024 && path.split('/').take(17).count() <= 16 && path.split('/').all(visible))
    {
        Ok(())
    } else {
        Err(unavailable())
    }
}

pub(super) fn open_root(root: &Root) -> Result<File> {
    if root.path.file_name().and_then(|name| name.to_str()) != Some(root.name.as_str())
        || !visible(&root.name)
        || root.path.as_os_str().len() > 4096
    {
        return Err(unavailable());
    }
    let mut parts = root.path.components();
    if parts.next() != Some(Component::RootDir) || parts.clone().take(65).count() > 64 {
        return Err(unavailable());
    }
    let mut dir = fs::open("/", DIRECTORY, Mode::empty()).map_err(|_| unavailable())?;
    for part in parts {
        let Component::Normal(part) = part else { return Err(unavailable()) };
        dir = fs::openat(&dir, part, DIRECTORY, Mode::empty()).map_err(|_| unavailable())?;
    }
    let dir = File::from(dir);
    let stat = dir.metadata().map_err(|_| unavailable())?;
    if (stat.dev(), stat.ino()) != (root.dev, root.ino)
        || !visible_stat(&fs::fstat(&dir).map_err(|_| unavailable())?)
    {
        return Err(unavailable());
    }
    // A Linux host without openat2 cannot enforce the mount boundary.
    #[cfg(target_os = "linux")]
    open_beneath(&dir, ".", DIRECTORY)?;
    Ok(dir)
}

#[cfg(target_os = "linux")]
fn open_beneath(dir: &File, path: &str, flags: OFlags) -> Result<File> {
    use rustix::fs::ResolveFlags;

    fs::openat2(
        dir,
        path,
        flags,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )
    .map(File::from)
    .map_err(|_| unavailable())
}

#[cfg(target_os = "macos")]
fn open_beneath(dir: &File, name: &str, flags: OFlags) -> Result<File> {
    fs::openat(dir, name, flags, Mode::empty()).map(File::from).map_err(|_| unavailable())
}

#[cfg(target_os = "linux")]
fn child_stat(dir: &File, name: &str) -> Result<Stat> {
    let file = open_beneath(dir, name, OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC)?;
    fs::fstat(&file).map_err(|_| unavailable())
}

#[cfg(target_os = "macos")]
fn child_stat(dir: &File, name: &str) -> Result<Stat> {
    fs::statat(dir, name, fs::AtFlags::SYMLINK_NOFOLLOW).map_err(|_| unavailable())
}

#[cfg(target_os = "linux")]
fn visible_stat(_: &Stat) -> bool {
    true
}

#[cfg(target_os = "macos")]
fn visible_stat(stat: &Stat) -> bool {
    const UF_HIDDEN: u32 = 0x00008000;
    stat.st_flags & UF_HIDDEN == 0
}

#[cfg(target_os = "macos")]
fn check_name(file: &File, root: &Root, relative: &str) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;

    // A case-insensitive volume can resolve alternate spellings. Require the spelling
    // from the directory entry and reject an ancestor renamed away during the walk.
    let actual = fs::getpath(file).map_err(|_| unavailable())?;
    if actual.as_bytes() != root.path.join(relative).as_os_str().as_bytes() {
        return Err(unavailable());
    }
    Ok(())
}

fn entry_kind(stat: &Stat, dev: u64) -> Option<ProjectEntryKind> {
    if i128::from(stat.st_dev) != i128::from(dev) || !visible_stat(stat) {
        return None;
    }
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::Directory => Some(ProjectEntryKind::Directory),
        FileType::RegularFile if stat.st_nlink == 1 && stat.st_mode & 0o6000 == 0 => {
            Some(ProjectEntryKind::File)
        }
        _ => None,
    }
}

fn directory(root: &Root, path: &str) -> Result<File> {
    let mut dir = open_root(root)?;
    if path.is_empty() {
        return Ok(dir);
    }
    #[cfg(target_os = "linux")]
    {
        dir = open_beneath(&dir, path, DIRECTORY)?;
    }
    #[cfg(target_os = "macos")]
    {
        for part in path.split('/') {
            dir = open_beneath(&dir, part, DIRECTORY)?;
            let stat = fs::fstat(&dir).map_err(|_| unavailable())?;
            if !matches!(entry_kind(&stat, root.dev), Some(ProjectEntryKind::Directory)) {
                return Err(unavailable());
            }
        }
        check_name(&dir, root, path)?;
    }
    Ok(dir)
}

fn unchanged(before: &Metadata, after: &Metadata) -> bool {
    before.dev() == after.dev()
        && before.ino() == after.ino()
        && before.mode() == after.mode()
        && before.nlink() == after.nlink()
        && before.len() == after.len()
        && before.mtime() == after.mtime()
        && before.mtime_nsec() == after.mtime_nsec()
        && before.ctime() == after.ctime()
        && before.ctime_nsec() == after.ctime_nsec()
}

pub(super) fn list(root: &Root, path: &str) -> Result<ProjectListing> {
    let dir = directory(root, path)?;
    let before = dir.metadata().map_err(|_| unavailable())?;
    let mut entries = Vec::new();
    let mut bytes = 0;
    let mut truncated = false;
    for (scanned, item) in Dir::read_from(&dir).map_err(|_| unavailable())?.enumerate() {
        if scanned >= MAX_SCANNED {
            truncated = true;
            break;
        }
        let item = item.map_err(|_| unavailable())?;
        let Ok(name) = item.file_name().to_str() else { continue };
        if !visible(name) {
            continue;
        }
        let Ok(stat) = child_stat(&dir, name) else { continue };
        let Some(kind) = entry_kind(&stat, root.dev) else { continue };
        bytes += name.len();
        if entries.len() >= MAX_ENTRIES || bytes > MAX_NAMES_BYTES {
            truncated = true;
            break;
        }
        entries.push(ProjectEntry { name: name.to_owned(), kind });
    }
    let after = directory(root, path)?.metadata().map_err(|_| unavailable())?;
    if !unchanged(&before, &after) {
        return Err(unavailable());
    }
    entries.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(ProjectListing { entries, truncated, untrusted: true })
}

fn small_file(root: &Root, path: &str) -> Result<(File, Metadata)> {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let dir = directory(root, parent)?;
    let checked = child_stat(&dir, name)?;
    if !matches!(entry_kind(&checked, root.dev), Some(ProjectEntryKind::File))
        || !(0..=MAX_BYTES as i64).contains(&checked.st_size)
    {
        return Err(unavailable());
    }
    #[cfg(target_os = "linux")]
    let file = open_beneath(&open_root(root)?, path, READ)?;
    #[cfg(target_os = "macos")]
    let file = open_beneath(&dir, name, READ)?;
    let opened = fs::fstat(&file).map_err(|_| unavailable())?;
    let meta = file.metadata().map_err(|_| unavailable())?;
    if !matches!(entry_kind(&opened, root.dev), Some(ProjectEntryKind::File))
        || opened.st_ino != checked.st_ino
        || meta.len() > MAX_BYTES as u64
    {
        return Err(unavailable());
    }
    #[cfg(target_os = "macos")]
    check_name(&file, root, path)?;
    Ok((file, meta))
}

pub(super) fn read(root: &Root, path: &str) -> Result<ProjectFileText> {
    let (file, before) = small_file(root, path)?;
    let mut bytes = Vec::new();
    (&file).take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|_| unavailable())?;
    let (_, after) = small_file(root, path)?;
    if bytes.len() > MAX_BYTES || bytes.len() as u64 != before.len() || !unchanged(&before, &after) {
        return Err(unavailable());
    }
    let text = String::from_utf8(bytes).map_err(|_| unavailable())?;
    if text.chars().any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r')) {
        return Err(unavailable());
    }
    Ok(ProjectFileText { text, untrusted: true })
}
