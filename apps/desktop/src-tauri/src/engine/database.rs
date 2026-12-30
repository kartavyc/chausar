//! The recovery worker can only choose a checked date in this engine's home.
//! There is no path argument, implicit newest backup or fallback to empty.
use super::{Engine, quiet_status};
use serde::Deserialize;
use std::process::Stdio;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Backup {
    pub at: i64,
    pub when: String,
    pub files: Option<u64>,
    pub skipped: bool,
    review: String,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Reviewed {
    Backup(Backup),
    Fresh { review: String },
}

impl Reviewed {
    fn stamp(&self) -> &str {
        match self {
            Self::Backup(b) => &b.review,
            Self::Fresh { review } => review,
        }
    }

    fn valid(&self, fresh: bool, before: Option<i64>) -> bool {
        if self.stamp().len() != 64 || !self.stamp().bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        match self {
            Self::Fresh { .. } => fresh && before.is_none(),
            Self::Backup(b) => {
                !fresh
                    && b.at > 0
                    && before.is_none_or(|at| b.at < at)
                    && b.when.len() == 19
                    && b.when.bytes().zip(b"0000-00-00 00:00:00").all(|(a, &expected)| {
                        if expected == b'0' { a.is_ascii_digit() } else { a == expected }
                    })
            }
        }
    }
}

impl Engine {
    pub(crate) fn review_database(&self, fresh: bool, before: Option<i64>) -> Result<Reviewed, Option<i32>> {
        let mut cmd = self.cmd();
        cmd.arg("database-review").stdin(Stdio::null()).stderr(Stdio::null());
        if fresh {
            cmd.arg("--fresh");
        } else if let Some(at) = before {
            cmd.arg("--before").arg(at.to_string());
        }
        let out = cmd.output().map_err(|_| None)?;
        if !out.status.success() {
            return Err(out.status.code());
        }
        serde_json::from_slice::<Reviewed>(&out.stdout)
            .ok()
            .filter(|review| review.valid(fresh, before))
            .ok_or(None)
    }

    pub(crate) fn replace_database(&self, choice: Reviewed) -> Option<i32> {
        let _round = self.lifecycle.try_lock().ok()?;
        if self.stopping.load(std::sync::atomic::Ordering::SeqCst) || self.connection().is_some() {
            return None;
        }
        let mut cmd = self.cmd();
        cmd.arg("database-replace").arg("--review").arg(choice.stamp());
        match choice {
            Reviewed::Backup(b) => cmd.arg("--backup").arg(b.at.to_string()),
            Reviewed::Fresh { .. } => cmd.arg("--fresh"),
        };
        quiet_status(&mut cmd).ok()?.code()
    }
}
