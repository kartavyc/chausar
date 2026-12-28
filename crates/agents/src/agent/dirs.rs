//! Extra folders are grants to the resolved paths the owner reviews.
use chausar_kernel::{
    Error, Facts, Result,
    shown::{self, Item, Shown},
};
use rusqlite::Connection;
use std::path::{Component, Path, PathBuf};

/// Extra folders must be real, absolute and not somewhere that would hand over the computer.
pub(crate) fn resolve(c: &Connection, dirs: &mut [String]) -> Result<()> {
    if dirs.is_empty() {
        return Ok(());
    }
    if dirs.len() > 32 {
        return Err(Error::invalid("An agent can have up to 32 extra folders."));
    }
    resolve_with_home(c, dirs, std::env::home_dir())
}

fn resolve_with_home(c: &Connection, dirs: &mut [String], home: Option<PathBuf>) -> Result<()> {
    let home = home.map(|h| h.canonicalize().unwrap_or(h));
    // Chausar's own home, where its database is: a program given it would read the keys, the
    // sign-ins of its programs and every workspace's files.
    let ours = database_home(c).and_then(|p| p.canonicalize().ok());
    for d in dirs {
        let real = real_folder(d)?;
        if private_folder(&real, false) || home.as_ref().is_some_and(|h| h.starts_with(&real)) {
            return Err(Error::invalid(format!("\"{d}\" is too broad or holds private settings."))
                .recovery("Choose the project folder itself."));
        }
        if ours.as_ref().is_some_and(|o| real.starts_with(o) || o.starts_with(&real))
            || chausar_providers::jail::reaches_closed(&real)
        {
            return Err(Error::invalid(format!("\"{d}\" is Chausar's own folder, or holds it."))
                .recovery("Choose a folder of your own, outside Chausar's."));
        }
        // Lossy conversion could grant a different directory with a similar name.
        *d = real
            .into_os_string()
            .into_string()
            .map_err(|_| Error::invalid(format!("\"{d}\" is not a full folder path.")))?;
    }
    Ok(())
}

/// Copy this path before leaving the database snapshot. Resolution can block on a mounted drive.
pub(crate) fn database_home(c: &Connection) -> Option<PathBuf> {
    c.path().filter(|p| !p.is_empty()).and_then(|p| Path::new(p).parent()).map(Path::to_path_buf)
}

/// Reserve only immediate names, including files and broken links. Never open their contents.
pub(super) fn reserve_existing(home: &Path, ws: &str, mut reserve: impl FnMut(&str)) -> Result<()> {
    if ws.contains(['/', '\\']) || !matches!(Path::new(ws).components().next(), Some(Component::Normal(_))) {
        return Err(super::bad_agent_dir());
    }
    #[cfg(unix)]
    {
        use rustix::fs::{self, Dir, Mode, OFlags};
        use rustix::io::Errno;
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut dir = fs::open(home, flags, Mode::empty()).map_err(std::io::Error::from)?;
        for part in ["files", ws, "Agents"] {
            dir = match fs::openat(&dir, part, flags, Mode::empty()) {
                Ok(next) => next,
                Err(Errno::NOENT) => return Ok(()),
                Err(_) => return Err(super::bad_agent_dir()),
            };
        }
        for entry in Dir::read_from(&dir).map_err(std::io::Error::from)? {
            let entry = entry.map_err(std::io::Error::from)?;
            if let Ok(name) = entry.file_name().to_str() {
                reserve(name);
            }
        }
    }
    #[cfg(not(unix))]
    {
        let mut dir = home.to_path_buf();
        for part in ["files", ws, "Agents"] {
            dir.push(part);
            match std::fs::symlink_metadata(&dir) {
                Ok(info) if info.is_dir() && !info.is_symlink() =>
                {
                    #[cfg(windows)]
                    if std::os::windows::fs::MetadataExt::file_attributes(&info) & 0x400 != 0 {
                        return Err(super::bad_agent_dir());
                    }
                }
                Ok(_) => return Err(super::bad_agent_dir()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e.into()),
            }
        }
        for entry in std::fs::read_dir(dir)? {
            if let Some(name) = entry?.file_name().to_str() {
                reserve(name);
            }
        }
    }
    Ok(())
}

pub(crate) fn real_folder(d: &str) -> Result<PathBuf> {
    let p = Path::new(d);
    if !p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(Error::invalid(format!("\"{d}\" is not a full folder path.")));
    }
    p.canonicalize().ok().filter(|path| path.is_dir()).ok_or_else(|| {
        Error::invalid(format!("The folder \"{d}\" is not there."))
            .recovery("Choose the project folder itself.")
    })
}

pub(crate) fn private_folder(real: &Path, ignore_ascii_case: bool) -> bool {
    let private =
        [".ssh", ".aws", ".gnupg", ".codex", ".claude", ".config", "Library", "AppData", "Keychains"];
    real.components().count() < 3
        || real.components().any(|c| {
            private.iter().any(|name| {
                c.as_os_str() == *name || (ignore_ascii_case && c.as_os_str().eq_ignore_ascii_case(name))
            })
        })
}

// Bind the list itself, even if two different lists look alike when joined with commas.
fn items(dirs: &[String]) -> Vec<Item> {
    dirs.iter()
        .enumerate()
        .map(|(n, dir)| Item { id: n.to_string(), version: dir.clone(), ..Default::default() })
        .collect()
}

pub(super) fn shown(text: String, dirs: &[String]) -> Shown {
    let mut line = Shown::new("Folders on this computer", text);
    if !dirs.is_empty() {
        line.digest = Some(shown::whole(&items(dirs)));
    }
    line
}

/// A link can move even between the kernel's last approval check and the write.
pub(super) fn hold(agreed: Option<&Facts>, dirs: &[String]) -> Result<()> {
    if agreed.is_some() && !dirs.is_empty() {
        shown::hold_to_all(agreed, "Folders on this computer", &items(dirs))?;
    }
    Ok(())
}

/// A legacy alias or a saved directory since replaced by a link needs a fresh choice.
pub(crate) fn for_turn(dirs: &[String]) -> Vec<PathBuf> {
    dirs.iter()
        .map(PathBuf::from)
        .filter(|d| d.canonicalize().is_ok_and(|real| real == *d && real.is_dir()))
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use chausar_kernel::{Code, testkit};
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn a_linked_home_and_its_parent_are_protected_but_a_project_is_allowed() {
        let db = Connection::open_in_memory().unwrap();
        let outside = testkit::temp_home();
        let project = outside.dir("people/mira/project").unwrap().canonicalize().unwrap();
        let home = project.parent().unwrap();
        let link = outside.root().join("home");
        symlink(home, &link).unwrap();
        for p in [home, home.parent().unwrap(), &link] {
            let mut dirs = [p.to_str().unwrap().to_owned()];
            let err = resolve_with_home(&db, &mut dirs, Some(link.clone())).unwrap_err();
            assert_eq!(err.code, Code::InvalidInput);
        }
        let mut dirs = [link.join("project").to_str().unwrap().to_owned()];
        resolve_with_home(&db, &mut dirs, Some(link)).unwrap();
        assert_eq!(for_turn(&dirs), [project]);
        fs::remove_dir_all(outside.root()).unwrap();
    }

    #[test]
    fn a_replaced_directory_or_legacy_alias_is_left_out_of_the_turn() {
        let outside = testkit::temp_home();
        let original = outside.dir("project").unwrap().canonicalize().unwrap();
        let other = outside.dir("other").unwrap().canonicalize().unwrap();
        let dirs = [original.to_str().unwrap().to_owned(), other.to_str().unwrap().to_owned()];
        fs::remove_dir(&original).unwrap();
        symlink(&other, &original).unwrap();
        assert_eq!(for_turn(&dirs), std::slice::from_ref(&other));
        fs::remove_file(&original).unwrap();
        fs::write(&original, "not a folder").unwrap();
        assert_eq!(for_turn(&dirs), [other]);
        fs::remove_dir_all(outside.root()).unwrap();
    }
}
