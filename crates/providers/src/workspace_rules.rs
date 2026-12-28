//! The two standing-rule files at the root of a managed agent working directory.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;

use chausar_kernel::Result;
use schemars::JsonSchema;
use serde::Serialize;
use std::path::Path;

pub(crate) const NAMES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];
pub(crate) const STAGE: &str = ".chausar-rules";
pub const LIMIT: usize = 64 * 1024;
pub const SUPPORTED: bool = cfg!(any(target_os = "linux", target_os = "macos"));

#[derive(Debug, Serialize, JsonSchema)]
pub struct RulesFile {
    pub name: &'static str,
    pub exists: bool,
    pub text: String,
    pub revision: String,
}

/// Resolve the provider's working directory using the same checks as the file editor.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn managed_directory(root: &Path, parts: [&str; 4]) -> Result<std::path::PathBuf> {
    unix::managed_directory(root, parts)
}

pub fn read(root: &Path, parts: [&str; 4]) -> Result<RulesFile> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        unix::read(root, parts)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (root, parts);
        Err(unsupported())
    }
}

pub fn save(root: &Path, parts: [&str; 4], expected: &str, text: &str) -> Result<RulesFile> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        unix::save(root, parts, expected, text)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (root, parts, expected, text);
        Err(unsupported())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn unsupported() -> chausar_kernel::Error {
    chausar_kernel::Error::unavailable("Workspace instruction files need a Mac or Linux host.")
}
