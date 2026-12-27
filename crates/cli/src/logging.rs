//! Log files: `<home>/logs/engine.log`, rotated by size, with secrets redacted before anything
//! reaches the disk or the terminal. Rotation keeps `engine.log.1` (newest) to `engine.log.N`.

use regex::Regex;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

pub const MAX_BYTES: u64 = 10 * 1024 * 1024;
pub const KEEP: usize = 5;

/// Patterns for things that must never be written down: bearer tokens, API keys, passwords and
/// secrets in key=value or JSON form, signed URL parameters, and long opaque tokens.
static PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let r = |p: &str| Regex::new(p).expect("valid redaction pattern");
    vec![
        (r(r"(?i)\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]{8,}"), "$1 [redacted]"),
        (
            r(
                r#"(?i)("?(?:[a-z_]*token|secret|password|passwd|pwd|api[_-]?key|authorization|cookie|private[_-]?key|client[_-]?secret)"?\s*[:=]\s*"?)[^\s",}&]+"#,
            ),
            "${1}[redacted]",
        ),
        (r(r"(?i)([?&](?:token|key|code|sig|signature|access_token|auth)=)[^&\s]+"), "${1}[redacted]"),
        (r(r"\b(sk|pk|rk|ghp|gho|ghs|xox[abp]|AKIA)[-_A-Za-z0-9]{12,}"), "[redacted]"),
        (r(r"\b[A-Fa-f0-9]{48,}\b"), "[redacted]"),
        (r(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+"), "[redacted]"),
    ]
});

pub fn redact(text: &str) -> String {
    let mut out = std::borrow::Cow::Borrowed(text);
    for (re, with) in PATTERNS.iter() {
        if re.is_match(&out) {
            out = std::borrow::Cow::Owned(re.replace_all(&out, *with).into_owned());
        }
    }
    out.into_owned()
}

struct Inner {
    path: PathBuf,
    file: Option<File>,
    size: u64,
    max: u64,
    keep: usize,
}

/// A size-rotated, redacting log file. Cheap to clone; one file handle shared by all writers.
#[derive(Clone)]
pub struct RotatingFile(Arc<Mutex<Inner>>);

impl RotatingFile {
    pub fn open(dir: &Path, name: &str, max: u64, keep: usize) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(name);
        let file = open_append(&path)?;
        let size = file.metadata()?.len();
        Ok(Self(Arc::new(Mutex::new(Inner { path, file: Some(file), size, max, keep }))))
    }
}
fn open_append(path: &Path) -> std::io::Result<File> {
    let mut o = OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)
}
impl Inner {
    fn rotate(&mut self) -> std::io::Result<()> {
        self.file = None;
        let name = |i: usize| PathBuf::from(format!("{}.{i}", self.path.display()));
        let _ = std::fs::remove_file(name(self.keep));
        for i in (1..self.keep).rev() {
            let _ = std::fs::rename(name(i), name(i + 1));
        }
        std::fs::rename(&self.path, name(1))?;
        self.file = Some(open_append(&self.path)?);
        self.size = 0;
        Ok(())
    }
}

impl Write for RotatingFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let text = redact(&String::from_utf8_lossy(buf));
        let mut g = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if g.size + text.len() as u64 > g.max && g.size > 0 {
            // A full disk must not take the engine down with it: drop the line instead.
            if g.rotate().is_err() {
                return Ok(buf.len());
            }
        }
        if let Some(f) = g.file.as_mut() {
            match f.write_all(text.as_bytes()) {
                Ok(()) => g.size += text.len() as u64,
                Err(e) if is_disk_full(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        let mut g = self.0.lock().unwrap_or_else(|p| p.into_inner());
        g.file.as_mut().map_or(Ok(()), |f| f.flush())
    }
}

pub fn is_disk_full(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded)
}

/// Stderr, through the same redaction.
#[derive(Clone, Copy)]
pub struct RedactedStderr;
impl Write for RedactedStderr {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        std::io::stderr().write_all(redact(&String::from_utf8_lossy(buf)).as_bytes())?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        std::io::stderr().flush()
    }
}

/// Set up tracing: stderr always, plus the rotating file when `dir` is given.
pub fn init(dir: Option<&Path>) -> anyhow::Result<()> {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    let filter = || {
        std::env::var("CHAUSAR_LOG")
            .ok()
            .and_then(|v| tracing_subscriber::EnvFilter::try_new(v).ok())
            .or_else(|| tracing_subscriber::EnvFilter::try_from_default_env().ok())
            .unwrap_or_else(|| "info".into())
    };
    let stderr = tracing_subscriber::fmt::layer().with_writer(|| RedactedStderr).with_filter(filter());
    let file = match dir {
        Some(d) => {
            let f = RotatingFile::open(d, "engine.log", MAX_BYTES, KEEP)?;
            Some(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(move || f.clone())
                    .with_filter(filter()),
            )
        }
        None => None,
    };
    tracing_subscriber::registry().with(stderr).with(file).try_init()?;
    Ok(())
}
use tracing_subscriber::Layer;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_reach_the_log() {
        let cases = [
            ("Authorization: Bearer abcdef0123456789xyz", "abcdef0123456789xyz"),
            (r#"{"token":"s3cr3t-value","x":1}"#, "s3cr3t-value"),
            ("password=hunter2 user=bob", "hunter2"),
            ("GET /pair?code=K7M2Q9XD&x=1", "K7M2Q9XD"),
            ("key sk-proj-ABCDEFGHIJKLMNOPQRST used", "sk-proj-ABCDEFGHIJKLMNOPQRST"),
            (
                "owner 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "0123456789abcdef0123",
            ),
            ("api_key: AKIA1234567890ABCDEF", "AKIA1234567890ABCDEF"),
        ];
        for (input, secret) in cases {
            let out = redact(input);
            assert!(!out.contains(secret), "{input} -> {out}");
            assert!(out.contains("[redacted]"), "{out}");
        }
        assert_eq!(redact("engine started on 127.0.0.1:4680"), "engine started on 127.0.0.1:4680");
    }

    #[test]
    fn rotates_by_size_and_keeps_n() {
        let dir = std::env::temp_dir().join(format!("chausar-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut f = RotatingFile::open(&dir, "engine.log", 100, 3).unwrap();
        for i in 0..40 {
            writeln!(f, "line number {i:04} with some padding").unwrap();
        }
        let mut names: Vec<_> =
            std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["engine.log", "engine.log.1", "engine.log.2", "engine.log.3"]);
        assert!(std::fs::metadata(dir.join("engine.log")).unwrap().len() <= 100);
        let newest = std::fs::read_to_string(dir.join("engine.log")).unwrap();
        assert!(newest.contains("0039"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
