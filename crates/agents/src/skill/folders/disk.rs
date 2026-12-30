//! Only the host's skills.read adapter opens these folders. In particular they
//! are never under a writable project, a shared login or an auto-discovery path.
use super::{Receipt, hash};
use rustix::{
    fs::{self, AtFlags, FileType, Mode, OFlags, RenameFlags, Stat},
    io::Errno,
    process::geteuid,
};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

const DIR: OFlags = OFlags::RDONLY.union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC).union(OFlags::DIRECTORY);
const SKILL: &str = "SKILL.md";
const RECORD: &str = "receipt.json";

fn check(ok: bool) -> io::Result<()> {
    ok.then_some(()).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn directory(parent: &File, name: &str, create: bool, exclusive: bool) -> io::Result<File> {
    if create {
        match fs::mkdirat(parent, name, Mode::RWXU) {
            Ok(()) => fs::fsync(parent)?,
            Err(Errno::EXIST) if !exclusive => {}
            Err(e) => return Err(e.into()),
        }
    }
    let dir = File::from(fs::openat(parent, name, DIR, Mode::empty())?);
    let info = fs::fstat(&dir)?;
    check(info.st_uid == geteuid().as_raw() && info.st_mode & 0o077 == 0)?;
    Ok(dir)
}

fn open(root: &Path, r: &Receipt, provider: &str, create: bool) -> io::Result<(File, File)> {
    let mut parent = File::from(fs::open(root, DIR, Mode::empty())?);
    // Even an imported workspace or agent ID is never a path component.
    for part in ["agent-skills", &hash(&r.workspace_id), &hash(&r.agent_id), provider, "skills"] {
        parent = directory(&parent, part, create, false)?;
    }
    let dir = directory(&parent, &hash(&r.id), create, true)?;
    Ok((parent, dir))
}

fn identity(info: &Stat) -> String {
    format!("{}:{}", info.st_dev, info.st_ino)
}

fn record(r: &Receipt, provider: &str, dir: &File, skill: &Stat, proof: &Stat) -> io::Result<String> {
    Ok(serde_json::json!({
        "receipt":r, "provider":provider, "directory":identity(&fs::fstat(dir)?),
        "file":identity(skill), "record":identity(proof)
    })
    .to_string())
}

fn create(dir: &File, name: &str) -> io::Result<File> {
    Ok(File::from(fs::openat(
        dir,
        name,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )?))
}

pub(super) fn publish(root: &Path, r: &Receipt, provider: &str, text: &str) -> io::Result<()> {
    let (_, dir) = open(root, r, provider, true)?;
    let mut skill = create(&dir, SKILL)?;
    let mut proof = create(&dir, RECORD)?;
    let receipt = record(r, provider, &dir, &fs::fstat(&skill)?, &fs::fstat(&proof)?)?;
    proof.write_all(receipt.as_bytes())?;
    proof.sync_all()?;
    skill.write_all(text.as_bytes())?;
    skill.sync_all()?;
    fs::fsync(&dir)?;
    Ok(())
}

fn text(dir: &File, name: &str, limit: u64) -> io::Result<(Stat, String)> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let before = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
    check(FileType::from_raw_mode(before.st_mode) == FileType::RegularFile)?;
    let file = File::from(fs::openat(dir, name, flags, Mode::empty())?);
    let info = fs::fstat(&file)?;
    check(
        identity(&info) == identity(&before)
            && info.st_nlink == 1
            && info.st_uid == geteuid().as_raw()
            && info.st_mode & 0o7777 == 0o600,
    )?;
    let mut bytes = String::new();
    file.take(limit + 1).read_to_string(&mut bytes)?;
    check(bytes.len() as u64 <= limit)?;
    Ok((info, bytes))
}

fn verified(dir: &File, r: &Receipt, provider: &str, name: &str, receipt: &str) -> io::Result<String> {
    let (proof, saved) = text(dir, receipt, 16_384)?;
    let (skill, body) = text(dir, name, 256_000)?;
    check(saved == record(r, provider, dir, &skill, &proof)? && hash(&body) == r.sha256)?;
    Ok(body)
}

pub(super) fn read(root: &Path, r: &Receipt, provider: &str) -> io::Result<String> {
    let (_, dir) = open(root, r, provider, false)?;
    verified(&dir, r, provider, SKILL, RECORD)
}

// Never delete a directory tree. Park just the two expected entries and check
// them again under fresh names so a concurrent replacement stays untouched.
pub(super) fn remove(root: &Path, r: &Receipt, provider: &str) -> io::Result<()> {
    let (parent, dir) = open(root, r, provider, false)?;
    verified(&dir, r, provider, SKILL, RECORD)?;
    let park = |from: &str, to: &str| fs::renameat_with(&dir, from, &dir, to, RenameFlags::NOREPLACE);
    let a = chausar_kernel::new_id("skill");
    let b = chausar_kernel::new_id("receipt");
    park(SKILL, &a)?;
    if let Err(e) = park(RECORD, &b) {
        let _ = park(&a, SKILL);
        return Err(e.into());
    }
    if let Err(e) = verified(&dir, r, provider, &a, &b) {
        let _ = park(&a, SKILL);
        let _ = park(&b, RECORD);
        return Err(e);
    }
    fs::unlinkat(&dir, &a, AtFlags::empty())?;
    fs::unlinkat(&dir, &b, AtFlags::empty())?;
    let name = hash(&r.id);
    let here = fs::statat(&parent, &name, AtFlags::SYMLINK_NOFOLLOW)?;
    if identity(&here) == identity(&fs::fstat(&dir)?) {
        fs::unlinkat(&parent, &name, AtFlags::REMOVEDIR)?;
    }
    Ok(())
}
