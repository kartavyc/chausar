use crate::runtime::SessionRemoval;
use chausar_kernel::Result;
use rustix::fd::AsFd;
use rustix::fs::{self, AtFlags, Dir, FileType, Mode, OFlags};
use rustix::io::Errno;
use rustix::process::geteuid;
use std::{ffi::CStr, io, path::Path};

const DIRECTORY: OFlags =
    OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);

fn missing(result: rustix::io::Result<()>) -> io::Result<()> {
    match result {
        Ok(()) | Err(Errno::NOENT) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn kind(dir: impl AsFd, name: impl rustix::path::Arg) -> io::Result<Option<FileType>> {
    match fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => {
            let ty = FileType::from_raw_mode(stat.st_mode);
            let owned =
                stat.st_uid == geteuid().as_raw() && (ty != FileType::RegularFile || stat.st_nlink == 1);
            Ok(Some(if owned { ty } else { FileType::Unknown }))
        }
        Err(Errno::NOENT) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn private(dir: impl AsFd) -> io::Result<bool> {
    let stat = fs::fstat(dir)?;
    Ok(stat.st_uid == geteuid().as_raw() && stat.st_mode & 0o022 == 0)
}

/// Remove the private helper tree through directory descriptors. Keep any unrecognised entries.
fn helpers(parent: impl AsFd, name: &CStr) -> io::Result<bool> {
    let dir = match fs::openat(&parent, name, DIRECTORY, Mode::empty()) {
        Ok(dir) if private(&dir)? => dir,
        Ok(_) | Err(Errno::LOOP | Errno::NOTDIR) => return Ok(false),
        Err(Errno::NOENT) => return Ok(true),
        Err(e) => return Err(e.into()),
    };
    let mut complete = true;
    for entry in Dir::read_from(&dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        match kind(&dir, name)? {
            Some(FileType::Directory) => complete &= helpers(&dir, name)?,
            Some(FileType::RegularFile) => missing(fs::unlinkat(&dir, name, AtFlags::empty()))?,
            None => {}
            Some(_) => complete = false,
        }
    }
    if complete {
        missing(fs::unlinkat(&parent, name, AtFlags::REMOVEDIR))?;
    }
    Ok(complete)
}

pub(super) fn remove(home: &Path, id: &str) -> Result<SessionRemoval> {
    let open_projects = || {
        let home = fs::open(home, DIRECTORY, Mode::empty())?;
        if !private(&home)? {
            return Err(io::Error::from(Errno::NOTDIR));
        }
        Ok(fs::openat(home, "projects", DIRECTORY, Mode::empty())?)
    };
    let projects = match open_projects() {
        Ok(dir) if private(&dir)? => dir,
        Ok(_) => return Ok(SessionRemoval::Retained),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(SessionRemoval::Deleted),
        Err(e) if matches!(e.raw_os_error(), Some(code) if code == Errno::LOOP.raw_os_error() || code == Errno::NOTDIR.raw_os_error()) =>
        {
            return Ok(SessionRemoval::Retained);
        }
        Err(e) => return Err(e.into()),
    };
    let transcript = format!("{id}.jsonl");
    let helper_name = std::ffi::CString::new(id).expect("a UUID is a filename");
    let mut complete = true;
    for entry in Dir::read_from(&projects).map_err(io::Error::from)? {
        let entry = entry.map_err(io::Error::from)?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let project = match kind(&projects, name)? {
            Some(FileType::Directory) => match fs::openat(&projects, name, DIRECTORY, Mode::empty()) {
                Ok(dir) if private(&dir)? => dir,
                Err(Errno::NOENT) => continue,
                Ok(_) | Err(Errno::LOOP | Errno::NOTDIR) => {
                    complete = false;
                    continue;
                }
                Err(e) => return Err(io::Error::from(e).into()),
            },
            Some(FileType::Symlink | FileType::Unknown) => {
                complete = false;
                continue;
            }
            _ => continue,
        };
        let found = kind(&project, transcript.as_str())?;
        if !matches!(found, Some(FileType::RegularFile) | None) || !helpers(&project, &helper_name)? {
            complete = false;
            continue;
        }
        if found.is_some() {
            missing(fs::unlinkat(&project, transcript.as_str(), AtFlags::empty()))?;
        }
    }
    Ok(if complete { SessionRemoval::Deleted } else { SessionRemoval::Retained })
}
