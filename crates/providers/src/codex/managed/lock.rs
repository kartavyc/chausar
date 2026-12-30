//! The library and the check preferences have independent locks so withdrawal
//! remains possible throughout a download, even from another manager.
use super::{bad, package};
use chausar_kernel::Result;
use std::{
    fs::{File, TryLockError},
    path::Path,
};

pub(super) struct StoreLock(File);

impl StoreLock {
    pub(super) fn acquire(root: &Path, name: &str) -> Result<Option<Self>> {
        package::dir(root)?;
        let path = root.join(name);
        if path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Err(bad());
        }
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
        }
        let lock = options.open(path)?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self(lock))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }
}

impl Drop for StoreLock {
    fn drop(&mut self) {
        // Do not leave a lock with a concurrently forked child until it execs.
        let _ = self.0.unlock();
    }
}

#[cfg(test)]
#[test]
fn a_duplicate_descriptor_does_not_keep_the_next_operation_out() {
    let tmp = tempfile::tempdir().unwrap();
    let take = || StoreLock::acquire(tmp.path(), "test.lock").unwrap();
    let first = take().unwrap();
    let _inherited = first.0.try_clone().unwrap();
    assert!(take().is_none());
    drop(first);
    assert!(take().is_some());
}
