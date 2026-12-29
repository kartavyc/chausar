//! Save proof before giving the folder to the child. Never infer ownership from
//! a generated path found during a restart or a later agent deletion.
use super::{Candidate, JOB, Node, command_key};
use chausar_kernel::{Error, Kernel, NewJob, Result, Tx};
use std::path::PathBuf;

pub(crate) fn prepare_command(k: &Kernel, id: &str) -> Result<(PathBuf, NewJob)> {
    let root = k.home().dir("terminals")?;
    let expected = root.canonicalize()?.join("tmp").join(id);
    let tmp = root.join("tmp");
    if !root.symlink_metadata()?.is_dir() {
        return Err(Error::internal("command folder redirected"));
    }
    match std::fs::create_dir(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    let parent = tmp.symlink_metadata()?;
    if !parent.is_dir() {
        return Err(Error::internal("command folder redirected"));
    }
    let folder = tmp.join(id);
    std::fs::create_dir(&folder)?;
    let child = folder.symlink_metadata()?;
    if !child.is_dir()
        || folder.canonicalize()? != expected
        || Node::of(&tmp.symlink_metadata()?)? != Node::of(&parent)?
        || Node::of(&folder.symlink_metadata()?)? != Node::of(&child)?
    {
        return Err(Error::internal("command folder changed"));
    }
    let candidate =
        Candidate::Command { id: id.into(), node: Some(Node::of(&child)?), parent: Some(Node::of(&parent)?) };
    let mut job = NewJob::new("", JOB, serde_json::to_value(candidate)?).dedupe(command_key(id)).attempts(20);
    job.workspace_id = None;
    Ok((expected, job))
}

// Only older commands lack an existing job. Record the disposition without
// retroactively authorizing deletion of anything now at the same path.
pub(crate) fn queue_command(tx: &Tx, id: &str) -> Result<()> {
    if tx
        .prepare_cached(
            "SELECT 1 FROM terminals WHERE id=?1 AND confinement<>'none'
        AND NOT EXISTS(SELECT 1 FROM jobs WHERE kind='files.cleanup'
          AND (dedupe=?2 OR payload->>'$.Command.id'=?1))",
        )?
        .exists((id, command_key(id)))?
    {
        Candidate::Command { id: id.into(), node: None, parent: None }.queue(tx)?;
    }
    Ok(())
}

#[cfg(not(unix))]
pub(super) fn remove(_: &Kernel, _: &str, _: Option<Node>, _: Option<Node>) -> Result<&'static str> {
    Ok("retained")
}

#[cfg(unix)]
pub(super) fn remove(k: &Kernel, id: &str, node: Option<Node>, parent: Option<Node>) -> Result<&'static str> {
    use rustix::fs::{self, AtFlags, Mode, OFlags};
    use rustix::io::Errno;
    let (Some(node), Some(parent)) = (node, parent) else { return Ok("retained") };
    if !id.strip_prefix("term_").is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Ok("retained");
    }
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let matches = |s: fs::Stat, n: Node| {
        i128::from(s.st_dev) == i128::from(n.node.0) && i128::from(s.st_ino) == i128::from(n.node.1)
    };
    let result = (|| {
        let home = fs::open(k.home().root(), flags, Mode::empty())?;
        let root = fs::openat(&home, "terminals", flags, Mode::empty())?;
        let tmp = fs::openat(&root, "tmp", flags, Mode::empty())?;
        if !matches(fs::fstat(&tmp)?, parent) {
            return Ok("retained");
        }
        let child = fs::openat(&tmp, id, flags, Mode::empty())?;
        if !matches(fs::fstat(&child)?, node)
            || !matches(fs::statat(&tmp, id, AtFlags::SYMLINK_NOFOLLOW)?, node)
        {
            return Ok("retained");
        }
        // rmdir itself rejects a late write, including a link. Never walk the tree.
        fs::unlinkat(&tmp, id, AtFlags::REMOVEDIR)?;
        Ok("removed")
    })();
    match result {
        Ok(state) => Ok(state),
        Err(Errno::NOENT) => Ok("absent"),
        Err(Errno::NOTDIR | Errno::LOOP | Errno::NOTEMPTY | Errno::EXIST) => Ok("retained"),
        Err(e) => Err(std::io::Error::from(e).into()),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use chausar_kernel::{new_id, testkit};
    use std::{fs, os::unix::fs::symlink};

    #[tokio::test(flavor = "multi_thread")]
    async fn the_original_empty_directory_is_the_only_eligible_command_artifact() {
        let k = testkit::kernel(vec![]).await;
        let outside = k.home().dir("evidence").unwrap();
        for case in ["empty", "written", "moved", "link", "inner_link", "legacy", "parent"] {
            let id = new_id("term");
            let (dir, job) = prepare_command(&k, &id).unwrap();
            let Candidate::Command { node, parent, .. } = serde_json::from_value(job.payload).unwrap() else {
                panic!()
            };
            let moved = dir.with_extension("old");
            match case {
                "written" => fs::write(dir.join("late"), "keep").unwrap(),
                "inner_link" => symlink(&outside, dir.join("link")).unwrap(),
                "moved" | "link" => {
                    fs::rename(&dir, &moved).unwrap();
                    if case == "link" {
                        symlink(&outside, &dir).unwrap()
                    } else {
                        fs::create_dir(&dir).unwrap()
                    }
                }
                "parent" => {
                    let tmp = dir.parent().unwrap();
                    let held = tmp.with_extension("held");
                    fs::rename(tmp, &held).unwrap();
                    symlink(&held, tmp).unwrap();
                }
                _ => {}
            }
            let proof = if case == "legacy" { None } else { parent };
            let state = remove(&k, &id, node, proof).unwrap();
            if case == "empty" {
                assert_eq!(state, "removed");
                assert!(!dir.exists());
                assert_eq!(remove(&k, &id, node, proof).unwrap(), "absent");
            } else {
                assert_eq!(state, "retained", "{case}");
                assert!(dir.exists() && outside.exists());
                if case == "written" {
                    assert_eq!(fs::read_to_string(dir.join("late")).unwrap(), "keep");
                }
                if case == "inner_link" {
                    assert!(dir.join("link").is_symlink());
                }
            }
        }
        k.shutdown().await;
    }
}
