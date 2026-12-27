//! What Codex's own tools may reach, in the form of one of its permission profiles.
//!
//! Its older `workspace-write` sandbox lets commands read the whole computer, sign-ins and
//! Chausar's own key included, and with the network on it lets them talk to every program on this
//! computer. A profile lists what may be read, and its network goes through Codex's own gate, which
//! refuses this computer and the local network. All of it was measured: `tests/codex_reach.rs`.

use crate::jail;
use crate::runtime::{Input, TurnRequest};
use serde_json::{Map, Value, json};
use std::path::Path;

// A loaded thread can keep its previous profile on resume. A writable profile must
// never count as confirmation that this turn is read-only.
fn profile(req: &TurnRequest) -> &'static str {
    if req.own_tools { "chausar" } else { "chausar-read-only" }
}

/// Settings that go with a conversation. `private` is the turn's own home and temporary folder.
pub fn rules(req: &TurnRequest, private: &Path) -> Value {
    let mut files = Map::new();
    let mut put = |p: &Path, how: &str| files.insert(p.to_string_lossy().into_owned(), how.into());
    for p in jail::tools() {
        put(&p, "read");
    }
    for i in &req.input {
        if let Input::Image { path, .. } | Input::File { path, .. } = i {
            put(path, "read");
        }
    }
    // The most exact path wins, so a work folder inside a closed place stays open.
    for p in jail::closed() {
        put(&p, "deny");
    }
    let work = if req.own_tools { "write" } else { "read" };
    for d in std::iter::once(&req.cwd).chain(&req.extra_dirs) {
        put(d, work);
        // Codex reads its settings from here the next time, and those can start programs.
        put(&d.join(".codex"), "read");
    }
    put(private, work);
    // What a Mac's and Linux's programs need to start. It brings a writable `/tmp`, shared with
    // every program on the computer, so that goes again.
    files.insert(":minimal".into(), "read".into());
    files.insert(":slash_tmp".into(), "deny".into());

    let online = req.network && req.own_tools;
    let mut env = json!({ "HOME": private });
    for (k, v) in jail::temporary(private) {
        env[k] = v.into();
    }
    if let Ok(p) = std::env::join_paths(jail::path()) {
        env["PATH"] = p.to_string_lossy().into();
    }
    if let Some(p) = jail::rustup_home() {
        env["RUSTUP_HOME"] = json!(p);
    }
    let name = profile(req);
    json!({
        "default_permissions": name,
        "permissions": { name: {
            "filesystem": files,
            "network": { "enabled": online, "domains": { "*": "allow" }, "allow_local_binding": false },
        } },
        // A login shell would only put the system's folders back in front.
        "allow_login_shell": false,
        "shell_environment_policy": { "inherit": "core", "set": env },
        // Settings an agent left in its folder must not count.
        "projects": { req.cwd.to_string_lossy(): { "trust_level": "untrusted" } },
    })
}
/// Whether Codex really took the rules. An older one ignores names it does not know.
pub fn took(started: &Value, req: &TurnRequest) -> bool {
    started["activePermissionProfile"]["id"] == profile(req)
}
