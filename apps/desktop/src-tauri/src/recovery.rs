//! A window may fail before a page load event, or after a successful navigation
//! but before the app draws. The native timer also covers a missing JS callback.
mod policy;
mod window;

pub use window::{install, stop};
