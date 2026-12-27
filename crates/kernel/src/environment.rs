//! The environment every program Chausar starts gets from Chausar's own: AI programs, MCP servers
//! and the rest. Only plain names: any other could hold a key.

/// What a program learns from the environment Chausar was started in. Any other name could hold a
/// key, and every program on the computer can read the environment and the arguments of the rest, a
/// confined one included. So keys never go into either: they are told over a pipe, or lie in a file
/// in a `Private` folder.
pub const KNOWN: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "TERM",
    "TMPDIR",
    // Not CODEX_HOME or CLAUDE_CONFIG_DIR: those programs get folders of Chausar's own.
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    // Certificates of a company's own network.
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    // Windows.
    "SystemRoot",
    "SystemDrive",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "ProgramFiles",
    "TEMP",
    "TMP",
];
/// A proxy's address can hold a password; then it is left out.
const PROXIES: &[&str] = &[
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
];
/// The environment of every program we start, before what it is given by name.
pub fn environment() -> Vec<(String, String)> {
    let had = |k: &&str| Some((k.to_string(), std::env::var(k).ok()?));
    let proxies = PROXIES.iter().filter_map(had).filter(|(_, v)| !v.contains('@'));
    KNOWN.iter().filter_map(had).chain(proxies).collect()
}
