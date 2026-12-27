//! Files in the private Claude home. An unmarked session or an arbitrary path is never a target.

use crate::runtime::SessionRemoval;
use chausar_kernel::Result;
#[cfg(not(unix))]
use std::fs;
#[cfg(not(unix))]
use std::io::{self, ErrorKind};
use std::path::Path;

#[cfg(unix)]
mod unix;

pub(super) fn valid_id(id: &str) -> bool {
    id.len() == 36 && uuid::Uuid::parse_str(id).is_ok()
}

#[cfg(not(unix))]
fn absent<T>(r: io::Result<T>) -> io::Result<Option<T>> {
    match r {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(unix)]
pub(super) fn remove(home: &Path, id: &str) -> Result<SessionRemoval> {
    unix::remove(home, id)
}

#[cfg(not(unix))]
pub(super) fn remove(home: &Path, id: &str) -> Result<SessionRemoval> {
    let projects = home.join("projects");
    for folder in [home, projects.as_path()] {
        match absent(fs::symlink_metadata(folder))? {
            None => return Ok(SessionRemoval::Deleted),
            Some(entry) if entry.is_dir() => {}
            Some(_) => return Ok(SessionRemoval::Retained),
        }
    }
    let filename = format!("{id}.jsonl");
    let mut retained = false;
    for entry in fs::read_dir(&projects)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if !kind.is_dir() {
            retained |= kind.is_symlink();
            continue;
        }
        let project = entry.path();
        let transcript = project.join(&filename);
        let helpers = project.join(id);
        let file = absent(fs::symlink_metadata(&transcript))?;
        let directory = absent(fs::symlink_metadata(&helpers))?;
        if file.as_ref().is_some_and(|m| !m.is_file()) || directory.as_ref().is_some_and(|m| !m.is_dir()) {
            retained = true;
            continue;
        }
        // Delete the helpers first so a failure cannot leave their contents behind unnoticed.
        if directory.is_some() {
            absent(fs::remove_dir_all(&helpers))?;
        }
        if file.is_some() {
            absent(fs::remove_file(&transcript))?;
        }
    }
    Ok(if retained { SessionRemoval::Retained } else { SessionRemoval::Deleted })
}
