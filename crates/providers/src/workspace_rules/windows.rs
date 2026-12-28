//! Local NTFS only. Keep every directory open without delete sharing and hold the reviewed
//! file against writes and renames until publication. A parked version survives a restart.
mod native;
mod security;
#[cfg(test)]
mod tests;

use super::{LIMIT, NAMES, RulesFile, STAGE};
use chausar_kernel::{Code, Error, Result};
use native::{Open, info, open, remove, rename};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Component, Path, Prefix},
};
use windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION as Info;

const NEW: &str = "draft";
const PUBLISH: &str = "publish";
const LOCK: &str = "lock";

fn denied() -> Error {
    Error::new(Code::Denied, "Workspace instructions need owned folders and regular files without links.")
}

fn private() -> Error {
    Error::new(Code::Denied, "The workspace instruction file must be private to its owner.")
        .recovery("Check the Windows security settings. Only your account should have access, with inheritance disabled.")
}

fn conflict() -> Error {
    Error::conflict("The workspace instruction file changed. Reload it to review the latest version.")
}

fn recovery() -> Error {
    Error::conflict("A previous workspace instruction version is still in the recovery folder.")
        .recovery("Compare the file with the previous version in the hidden .chausar-rules folder beside it.")
}

fn component(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with([' ', '.'])
        && !name.contains(['/', '\\', ':', '~', '<', '>', '"', '|', '?', '*'])
        && !name.chars().any(char::is_control)
        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        && !["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
        })
}

fn identity(info: &Info) -> [u32; 5] {
    [
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.ftCreationTime.dwHighDateTime,
        info.ftCreationTime.dwLowDateTime,
    ]
}

struct Workspace {
    parents: Vec<File>,
    dir: File,
    stage: Option<File>,
    _lock: Option<File>,
}

impl Workspace {
    fn open(root: &Path, parts: [&str; 4], save: bool) -> Result<Self> {
        if !parts.iter().all(|name| component(name)) {
            return Err(denied());
        }
        let root = std::path::absolute(root)?;
        let mut path = root.components();
        let Some(Component::Prefix(prefix)) = path.next() else { return Err(denied()) };
        let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
            return Err(denied());
        };
        if path.next() != Some(Component::RootDir) {
            return Err(denied());
        }
        let mut dir = native::drive(letter)?;
        let mut parents = Vec::new();
        let mut path = path.peekable();
        if path.peek().is_none() {
            return Err(denied());
        }
        while let Some(part) = path.next() {
            let Component::Normal(part) = part else { return Err(denied()) };
            let mode = if path.peek().is_none() { Open::Home } else { Open::Ancestor };
            let next = open(&dir, part.to_str().ok_or_else(denied)?, mode)?.ok_or_else(denied)?;
            parents.push(dir);
            dir = next;
        }
        for part in parts {
            let next = open(&dir, part, Open::Directory)?.ok_or_else(denied)?;
            parents.push(dir);
            dir = next;
        }
        let stage = open(&dir, STAGE, Open::Stage(save))?;
        let lock = match &stage {
            Some(stage) => open(stage, LOCK, if save { Open::Lock } else { Open::Read })?,
            None => None,
        };
        Ok(Self { parents, dir, stage, _lock: lock })
    }

    fn revision(&self, name: &str, version: Option<(&Info, &str)>) -> Result<String> {
        let mut hash = Sha256::new();
        // Bind even an absent file to the exact home, workspace, Agents and agent directories.
        for dir in self.parents.iter().rev().take(4).chain([&self.dir]) {
            let at = info(dir, true)?;
            security::check(dir, true)?;
            hash.update(format!("{:?}", identity(&at)));
        }
        hash.update(name);
        if let Some((at, text)) = version {
            hash.update(format!(
                "{:?}:{}:{}:{}\n",
                identity(at),
                at.ftLastWriteTime.dwHighDateTime,
                at.ftLastWriteTime.dwLowDateTime,
                at.dwFileAttributes
            ));
            hash.update(text);
        }
        Ok(hex::encode(hash.finalize()))
    }

    fn entry(&self, dir: &File, name: &'static str, edit: bool) -> Result<Option<(RulesFile, File)>> {
        let Some(file) = open(dir, name, if edit { Open::Edit } else { Open::Read })? else {
            return Ok(None);
        };
        let text = contents(&file)?;
        let revision = self.revision(name, Some((&info(&file, false)?, &text)))?;
        Ok(Some((RulesFile { name, exists: true, text, revision }, file)))
    }

    fn snapshot(&self, edit: bool) -> Result<(RulesFile, Option<File>)> {
        for name in NAMES {
            if let Some((rules, file)) = self.entry(&self.dir, name, edit)? {
                return Ok((rules, Some(file)));
            }
            if !edit
                && let Some(stage) = &self.stage
                && let Some((rules, file)) = self.entry(stage, name, false)?
            {
                return Ok((rules, Some(file)));
            }
        }
        let name = NAMES[0];
        let revision = self.revision(name, None)?;
        Ok((RulesFile { name, exists: false, text: String::new(), revision }, None))
    }

    fn recover(&self, stage: &File) -> Result<()> {
        for name in NAMES {
            let Some((old, parked)) = self.entry(stage, name, true)? else { continue };
            if let Some((current, _held)) = self.entry(&self.dir, name, false)? {
                // Never discard an unrelated backup, even if the destination has our new text.
                let published = open(stage, PUBLISH, Open::Read)?.ok_or_else(recovery)?;
                if contents(&published)? != format!("{}:{}", old.revision, current.revision) {
                    return Err(recovery());
                }
                remove(parked)?;
            } else {
                rename(&parked, &self.dir, name).map_err(|_| recovery())?;
            }
        }
        Ok(())
    }
}

fn contents(file: &File) -> Result<String> {
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(Error::invalid("Choose a text file up to 64 KB."));
    }
    info(file, false)?;
    security::check(file, false)?;
    String::from_utf8(bytes).map_err(|_| Error::invalid("Use a UTF-8 text file."))
}

fn write_private(stage: &File, name: &str, text: &str) -> Result<File> {
    if let Some(old) = open(stage, name, Open::Edit)? {
        remove(old)?;
    }
    let mut file = open(stage, name, Open::Create)?.ok_or_else(conflict)?;
    let id = identity(&info(&file, false)?);
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    // NTFS finalizes the last-write timestamp on closing the writer. Bind the reopened
    // version to the original file identity as well as its exact bytes.
    drop(file);
    let file = open(stage, name, Open::Edit)?.ok_or_else(conflict)?;
    if identity(&info(&file, false)?) != id || contents(&file)? != text {
        return Err(conflict());
    }
    Ok(file)
}

pub(super) fn read(root: &Path, parts: [&str; 4]) -> Result<RulesFile> {
    let workspace = Workspace::open(root, parts, false)?;
    Ok(workspace.snapshot(false)?.0)
}

pub(super) fn save(root: &Path, parts: [&str; 4], expected: &str, text: &str) -> Result<RulesFile> {
    if text.len() > LIMIT {
        return Err(Error::invalid("Choose a text file up to 64 KB."));
    }
    let workspace = Workspace::open(root, parts, true)?;
    let stage = workspace.stage.as_ref().ok_or_else(conflict)?;
    if workspace.snapshot(false)?.0.revision != expected {
        return Err(conflict());
    }
    workspace.recover(stage)?;
    let (before, old) = workspace.snapshot(true)?;
    if before.revision != expected {
        return Err(conflict());
    }
    if before.exists && before.text == text {
        return Ok(before);
    }
    let name = before.name;
    let draft = write_private(stage, NEW, text)?;
    let revision = workspace.revision(name, Some((&info(&draft, false)?, text)))?;
    let marker = write_private(stage, PUBLISH, &format!("{expected}:{revision}"))?;
    security::check(stage, false)?;
    info(stage, true)?;
    if (old.is_none() && workspace.snapshot(false)?.0.revision != expected)
        || (name != NAMES[0] && open(&workspace.dir, NAMES[0], Open::Read)?.is_some())
    {
        return Err(conflict());
    }
    security::check(&draft, false)?;
    if workspace.revision(name, Some((&info(&draft, false)?, text)))? != revision {
        return Err(conflict());
    }
    if let Some(file) = &old {
        security::check(file, false)?;
        if workspace.revision(name, Some((&info(file, false)?, &before.text)))? != expected {
            return Err(conflict());
        }
        rename(file, stage, name)?;
    }
    // A concurrent creator wins. Preserve the parked copy if the original name is now occupied.
    if let Err(error) = rename(&draft, &workspace.dir, name) {
        if let Some(file) = &old {
            rename(file, &workspace.dir, name).map_err(|_| recovery())?;
        }
        return Err(error);
    }
    drop(draft);
    let (saved, _held) = workspace.snapshot(false)?;
    if saved.revision != revision {
        return Err(conflict());
    }
    if let Some(file) = old {
        remove(file)?;
    }
    remove(marker)?;
    Ok(saved)
}
