//! Bringing back a window whose renderer died. The rules are portable so every system
//! tests them. Only macOS can report the death: Tauri has no such hook elsewhere.
#[cfg(target_os = "macos")]
mod mac;
#[cfg(any(target_os = "macos", test))]
mod policy;

#[cfg(target_os = "macos")]
pub use mac::{install, language, navigating, stop};
