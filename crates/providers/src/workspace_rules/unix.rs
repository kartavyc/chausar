//! Pin each directory before looking up the next one. Never pass an opened file's name back to
//! a path-based writer. Publication uses no-replace renames, including when recovering a file.

use super::{LIMIT, NAMES, RulesFile, STAGE};
use chausar_kernel::{Code, Error, Result};
use rustix::{
    fs::{self, AtFlags, FileType, FlockOperation, Mode, OFlags, RenameFlags, Stat},
    io::Errno,
    process::geteuid,
};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const PRIVATE: Mode = Mode::RUSR.union(Mode::WUSR);
const DIRECTORY: OFlags =
    OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);
const NEW: &str = "draft";
const PUBLISH: &str = "publish";

fn redirect() -> Error {
    Error::new(Code::Denied, "Workspace instructions need owned folders and regular files without links.")
}

fn private() -> Error {
    Error::new(Code::Denied, "The workspace instruction file must be private to its owner.")
        .recovery("Set the file permissions to 600 and open workspace instructions again.")
}

fn conflict() -> Error {
    Error::conflict("The workspace instruction file changed. Reload it to review the latest version.")
}

fn recover_conflict() -> Error {
    Error::conflict("A previous workspace instruction version is still in the recovery folder.")
        .recovery("Compare the file with the previous version in the hidden .chausar-rules folder beside it.")
}

fn io(error: Errno) -> Error {
    match error {
        Errno::LOOP | Errno::NOTDIR => redirect().detail(error),
        _ => std::io::Error::from(error).into(),
    }
}

fn lock(dir: &File, operation: FlockOperation) -> Result<()> {
    fs::flock(dir, operation).map_err(|error| if error == Errno::WOULDBLOCK { conflict() } else { io(error) })
}

fn stat(file: &File) -> Result<Stat> {
    fs::fstat(file).map_err(io)
}

fn same_file(a: &Stat, b: &Stat) -> bool {
    (a.st_dev, a.st_ino) == (b.st_dev, b.st_ino)
}

fn directory(root: &Path, parts: [&str; 4], create: bool) -> Result<File> {
    let mut folder = File::from(fs::open(root, DIRECTORY, Mode::empty()).map_err(io)?);
    for part in parts {
        if part.is_empty() || part == "." || part == ".." || part.contains(['/', '\\']) {
            return Err(redirect());
        }
        let next = match fs::openat(&folder, part, DIRECTORY, Mode::empty()) {
            Err(Errno::NOENT) if create => {
                match fs::mkdirat(&folder, part, Mode::RWXU) {
                    Ok(()) | Err(Errno::EXIST) => {}
                    Err(error) => return Err(io(error)),
                }
                fs::openat(&folder, part, DIRECTORY, Mode::empty())
            }
            result => result,
        };
        folder = File::from(next.map_err(io)?);
        let info = stat(&folder)?;
        if info.st_uid != geteuid().as_raw() || info.st_mode & 0o022 != 0 {
            return Err(redirect());
        }
    }
    Ok(folder)
}

pub(super) fn managed_directory(root: &Path, parts: [&str; 4]) -> Result<PathBuf> {
    let dir = directory(root, parts, true)?;
    // Use a physical path for provider sandboxes, including when the host's temporary
    // directory is reached through an alias. The workspace's own components cannot be aliases.
    let mut path = root.canonicalize()?;
    if !same_file(&stat(&dir)?, &stat(&directory(&path, parts, false)?)?) {
        return Err(conflict());
    }
    path.extend(parts);
    Ok(path)
}

fn entry(dir: &File, name: &str) -> Result<Option<Stat>> {
    match fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(info) => Ok(Some(info)),
        Err(Errno::NOENT) => Ok(None),
        Err(error) => Err(io(error)),
    }
}

fn checked(info: &Stat) -> Result<()> {
    if FileType::from_raw_mode(info.st_mode) != FileType::RegularFile
        || info.st_nlink != 1
        || info.st_uid != geteuid().as_raw()
    {
        return Err(redirect());
    }
    if info.st_mode & 0o7077 != 0 {
        return Err(private());
    }
    Ok(())
}

fn unchanged(a: &Stat, b: &Stat) -> bool {
    same_file(a, b)
        && (a.st_mtime, a.st_mtime_nsec, a.st_size, a.st_mode)
            == (b.st_mtime, b.st_mtime_nsec, b.st_size, b.st_mode)
}

fn file(dir: &File, name: &str) -> Result<Option<(Stat, String)>> {
    let Some(before) = entry(dir, name)? else { return Ok(None) };
    checked(&before)?;
    let f = File::from(
        fs::openat(
            dir,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(io)?,
    );
    let opened = stat(&f)?;
    checked(&opened)?;
    if !unchanged(&before, &opened) {
        return Err(conflict());
    }
    let mut bytes = Vec::new();
    (&f).take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(Error::invalid("Choose a text file up to 64 KB."));
    }
    let after = stat(&f)?;
    checked(&after)?;
    if !unchanged(&opened, &after) || !entry(dir, name)?.is_some_and(|at| unchanged(&after, &at)) {
        return Err(conflict());
    }
    let text = String::from_utf8(bytes).map_err(|_| Error::invalid("Use a UTF-8 text file."))?;
    Ok(Some((after, text)))
}

fn revision(folder: &Stat, name: &str, version: Option<&(Stat, String)>) -> String {
    let mut hash = Sha256::new();
    hash.update(format!("{}:{}:{name}\n", folder.st_dev, folder.st_ino));
    if let Some((info, text)) = version {
        hash.update(format!(
            "{}:{}:{}:{}:{}\n",
            info.st_dev, info.st_ino, info.st_mtime, info.st_mtime_nsec, info.st_mode
        ));
        hash.update(text);
    }
    hex::encode(hash.finalize())
}

fn stage(dir: &File, create: bool) -> Result<Option<File>> {
    if create {
        match fs::mkdirat(dir, STAGE, Mode::RWXU) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(error) => return Err(io(error)),
        }
    }
    let stage = match fs::openat(dir, STAGE, DIRECTORY, Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(Errno::NOENT) if !create => return Ok(None),
        Err(error) => return Err(io(error)),
    };
    let info = stat(&stage)?;
    if info.st_uid != geteuid().as_raw() || info.st_mode & 0o077 != 0 {
        return Err(redirect());
    }
    if !entry(dir, STAGE)?.is_some_and(|at| same_file(&at, &info)) {
        return Err(conflict());
    }
    Ok(Some(stage))
}

fn move_to(from: &File, old: &str, to: &File, name: &str) -> Result<()> {
    fs::renameat_with(from, old, to, name, RenameFlags::NOREPLACE).map_err(|error| match error {
        Errno::NOENT | Errno::EXIST => conflict(),
        _ => io(error),
    })
}

fn remove(dir: &File, name: &str) -> Result<()> {
    match fs::unlinkat(dir, name, AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT) => Ok(()),
        Err(error) => Err(io(error)),
    }
}

fn write_private(dir: &File, name: &str, text: &str) -> Result<File> {
    remove(dir, name)?;
    let mut out = File::from(
        fs::openat(
            dir,
            name,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            PRIVATE,
        )
        .map_err(io)?,
    );
    fs::fchmod(&out, PRIVATE).map_err(io)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    Ok(out)
}

fn recover(dir: &File, stage: &File, folder: &Stat) -> Result<()> {
    let published = file(stage, PUBLISH)?.map(|(_, revision)| revision);
    for name in NAMES {
        if entry(stage, name)?.is_none() {
            continue;
        }
        // A restart after publication can clean up only if the exact published inode is still here.
        let current = file(dir, name)?;
        if let (Some(current), Some(published)) = (current.as_ref(), published.as_deref())
            && revision(folder, name, Some(current)) == published
        {
            fs::fsync(dir).map_err(io)?;
            remove(stage, name)?;
            continue;
        }
        move_to(stage, name, dir, name)
            .map_err(|error| if error.code == Code::Conflict { recover_conflict() } else { error })?;
    }
    Ok(())
}

// A parked file uses its real name, so a restart can still show it without mutating the disk.
fn snapshot(dir: &File, undo: Option<&File>) -> Result<RulesFile> {
    let folder = stat(dir)?;
    for name in NAMES {
        let active = file(dir, name)?;
        let version = match (active, undo) {
            (None, Some(stage)) => file(stage, name)?,
            (current, _) => current,
        };
        if let Some(version) = version {
            let revision = revision(&folder, name, Some(&version));
            return Ok(RulesFile { name, exists: true, text: version.1, revision });
        }
    }
    let name = NAMES[0];
    Ok(RulesFile { name, exists: false, text: String::new(), revision: revision(&folder, name, None) })
}

pub(super) fn read(root: &Path, parts: [&str; 4]) -> Result<RulesFile> {
    let dir = directory(root, parts, true)?;
    lock(&dir, FlockOperation::NonBlockingLockShared)?;
    let snapshot = snapshot(&dir, stage(&dir, false)?.as_ref())?;
    if !same_file(&stat(&dir)?, &stat(&directory(root, parts, false)?)?) {
        return Err(conflict());
    }
    Ok(snapshot)
}

pub(super) fn save(root: &Path, parts: [&str; 4], expected: &str, text: &str) -> Result<RulesFile> {
    let dir = directory(root, parts, true)?;
    lock(&dir, FlockOperation::NonBlockingLockExclusive)?;
    let stage = stage(&dir, true)?.ok_or_else(conflict)?;
    let folder = stat(&dir)?;
    recover(&dir, &stage, &folder)?;
    let before = snapshot(&dir, None)?;
    if before.revision != expected {
        return Err(conflict());
    }
    if before.exists && before.text == text {
        return Ok(before);
    }

    let name = before.name;
    let draft = write_private(&stage, NEW, text)?;
    let staged = file(&stage, NEW)?.ok_or_else(conflict)?;
    if staged.1 != text || !same_file(&staged.0, &stat(&draft)?) {
        return Err(conflict());
    }
    let published_revision = revision(&folder, name, Some(&staged));
    write_private(&stage, PUBLISH, &published_revision)?;
    fs::fsync(&stage).map_err(io)?;

    let stage_info = stat(&stage)?;
    if !same_file(&stat(&dir)?, &stat(&directory(root, parts, false)?)?)
        || !entry(&dir, STAGE)?.is_some_and(|at| same_file(&stage_info, &at))
        || snapshot(&dir, None)?.revision != expected
    {
        return Err(conflict());
    }
    if before.exists {
        move_to(&dir, name, &stage, name)?;
        if !snapshot(&dir, Some(&stage)).is_ok_and(|current| current.revision == expected) {
            move_to(&stage, name, &dir, name).map_err(|_| recover_conflict())?;
            return Err(conflict());
        }
    }
    // An editor that writes after we parked the old version wins. Its entry is never replaced.
    if let Err(error) = move_to(&stage, NEW, &dir, name) {
        if before.exists {
            move_to(&stage, name, &dir, name).map_err(|_| recover_conflict())?;
        }
        return Err(error);
    }
    let saved = snapshot(&dir, None)?;
    if saved.revision != published_revision {
        return Err(conflict());
    }
    fs::fsync(&dir).map_err(io)?;
    if before.exists {
        remove(&stage, name)?;
    }
    remove(&stage, PUBLISH)?;
    fs::fsync(&stage).map_err(io)?;
    Ok(saved)
}
