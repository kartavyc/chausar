use std::fs::{File, Metadata};
use std::io::Read;
use std::path::Path;

pub(super) const MAX_CSV_BYTES: u64 = 256 * 1024;

pub(super) fn read(path: &Path) -> Option<String> {
    if !path.is_absolute() || !bounded_regular(&path.symlink_metadata().ok()?) {
        return None;
    }
    let file = open_selected(path)?;
    if !bounded_regular(&file.metadata().ok()?) {
        return None;
    }
    // Bound the read even if the file has grown since it was opened.
    let mut bytes = Vec::new();
    file.take(MAX_CSV_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_CSV_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn bounded_regular(info: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        const FILE_ATTRIBUTE_DEVICE: u32 = 0x40;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if info.file_attributes() & (FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return false;
        }
    }
    info.is_file() && info.len() <= MAX_CSV_BYTES
}

#[cfg(any(
    target_os = "macos",
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn open_selected(path: &Path) -> Option<File> {
    use std::os::unix::fs::OpenOptionsExt;

    // OS ABI flags for the desktop targets. Reject a symlink swapped into the
    // selected path and avoid blocking on a FIFO before the open-file check.
    #[cfg(target_os = "macos")]
    const FLAGS: i32 = 0x0100 | 0x0004; // O_NOFOLLOW | O_NONBLOCK
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    const FLAGS: i32 = 0x2_0000 | 0x0800;
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    const FLAGS: i32 = 0x8000 | 0x0800;

    File::options().read(true).custom_flags(FLAGS).open(path).ok()
}

#[cfg(windows)]
fn open_selected(path: &Path) -> Option<File> {
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    File::options().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path).ok()
}

#[cfg(not(any(
    windows,
    target_os = "macos",
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))
)))]
fn open_selected(_: &Path) -> Option<File> {
    None
}

#[cfg(test)]
pub(super) struct Fixture(pub(super) std::path::PathBuf);

#[cfg(test)]
impl Fixture {
    pub(super) fn new() -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};

        static NEXT_FIXTURE: AtomicU32 = AtomicU32::new(0);

        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let index = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "chausar-import-{}-{}-{index}",
            std::process::id(),
            now.as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        Self(directory)
    }
}

#[cfg(test)]
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bounded_regular_utf8_files_are_read() {
        let dir = Fixture::new();
        let path = dir.0.join("fixture.csv");
        assert!(read(&path).is_none());
        assert!(read(&dir.0).is_none());
        assert!(read(Path::new("fixture.csv")).is_none());

        let fixture = "url,username,password\r\nhttps://fixture.test,synthetic,user-provided\r\n";
        std::fs::write(&path, fixture).unwrap();
        assert_eq!(read(&path).as_deref(), Some(fixture));
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(read(&path).is_none());

        let file = File::create(&path).unwrap();
        file.set_len(MAX_CSV_BYTES).unwrap();
        assert_eq!(read(&path).unwrap().len() as u64, MAX_CSV_BYTES);
        file.set_len(MAX_CSV_BYTES + 1).unwrap();
        assert!(read(&path).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_named_pipe_is_not_opened_for_import() {
        let dir = Fixture::new();
        let path = dir.0.join("pipe.csv");
        assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
        assert!(read(&path).is_none());
    }
}
