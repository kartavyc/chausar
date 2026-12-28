//! The operations. Types here are what the app, agents and other modules see.

mod agent_waits;
mod current_retry;
pub mod draft;
pub mod guide;
pub mod hooks;
pub mod library;
pub mod palette;
pub mod routines;
pub mod runs;
pub mod tests;
mod web_routines;
mod yes;

use chausar_kernel::Setup;

pub fn register(s: &mut Setup) {
    library::register(s);
    palette::register(s);
    runs::register(s);
    current_retry::register(s);
    tests::register(s);
    draft::register(s);
    hooks::register(s);
    routines::register(s);
    web_routines::register(s);
}
