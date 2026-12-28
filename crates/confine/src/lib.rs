//! Run a command confined. What it may read is listed, never guessed: the system's own programs and
//! libraries, plus the folders it is given. It writes only to its work folders and a private
//! temporary folder. It reaches no network unless told, and even then never the ports it is told
//! are closed (the engine's). Children, background processes and symbolic links are judged the same
//! way, because the operating system judges the real path of every file a confined process opens.
//!
//! macOS uses Seatbelt (`sandbox-exec`) with a deny-by-default profile. Linux uses bubblewrap when
//! `bwrap` is installed; that path is not verified on a Linux machine yet. Windows cannot confine,
//! and neither can a Linux without bubblewrap: `wrap` returns `None` there and the caller must ask.
//!
//! `sandbox-exec` cannot be nested: a program that sandboxes its own commands with it must be left
//! to do that itself.

pub mod env;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// What this computer can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// macOS Seatbelt, checked on macOS.
    Seatbelt,
    /// Linux bubblewrap. Not verified on a Linux machine.
    Bubblewrap,
    /// Nothing can confine a command here.
    None,
}

impl Support {
    /// Words for the owner.
    pub fn describe(self) -> &'static str {
        match self {
            Support::Seatbelt => "Commands run in the macOS sandbox.",
            Support::Bubblewrap => "Commands run in bubblewrap. This has not been tested on Linux yet.",
            Support::None => "This computer cannot confine commands, so each one is asked about.",
        }
    }
}

/// Whether, and how, this computer can confine a command.
pub fn support() -> Support {
    if cfg!(target_os = "macos") && Path::new(SANDBOX_EXEC).exists() {
        Support::Seatbelt
    } else if cfg!(target_os = "linux") && find_bwrap().is_some() {
        Support::Bubblewrap
    } else {
        Support::None
    }
}

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

fn find_bwrap() -> Option<PathBuf> {
    ["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"].iter().map(PathBuf::from).find(|p| p.exists())
}

/// Network a confined command may use.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Net {
    /// None at all, local addresses included.
    #[default]
    None,
    /// Only these ports on this computer (a local proxy, its own servers).
    LocalPorts(Vec<u16>),
    /// The internet and devices on the local network, but nothing on this computer except
    /// `local_ports` (its own servers), and never `closed_ports` on any address (the engine's).
    Open { closed_ports: Vec<u16>, local_ports: Vec<u16> },
}

/// What a confined command may touch.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    /// Read and write.
    pub work: Vec<PathBuf>,
    /// Read only: a program, its runtime, its settings.
    pub read: Vec<PathBuf>,
    /// Also writable, such as a program's own settings folder, or the terminal (`/dev/ttysN`) the
    /// command was given. No other terminal is writable.
    pub write: Vec<PathBuf>,
    /// Private temporary folder; read and write.
    pub tmp: PathBuf,
    /// Never readable or writable, whatever else is listed, except work folders inside them.
    pub closed: Vec<PathBuf>,
    pub net: Net,
    /// May listen on this computer's own addresses (a development server). Reaching its server
    /// needs its port in `net`.
    pub listen: bool,
}

/// The command to run instead of `program args`, or `None` when this computer cannot confine it.
pub fn wrap(program: &OsStr, args: &[OsString], r: &Rules) -> Option<(OsString, Vec<OsString>)> {
    match support() {
        Support::Seatbelt => {
            let mut out: Vec<OsString> = vec!["-p".into(), profile(r).into(), program.to_owned()];
            out.extend(args.iter().cloned());
            Some((SANDBOX_EXEC.into(), out))
        }
        Support::Bubblewrap => {
            let mut out = bwrap_args(r)?;
            out.push("--".into());
            out.push(program.to_owned());
            out.extend(args.iter().cloned());
            Some((find_bwrap()?.into_os_string(), out))
        }
        Support::None => None,
    }
}

/// A Seatbelt launch with files and directories kept out even inside an allowed work folder.
/// `read_only` keeps a grant readable inside a closed ancestor without granting writes.
pub fn wrap_with_hidden_paths(
    program: &OsStr,
    args: &[OsString],
    rules: &Rules,
    files: &[PathBuf],
    directories: &[PathBuf],
    read_only: &[PathBuf],
) -> Option<(OsString, Vec<OsString>)> {
    if support() != Support::Seatbelt {
        return None;
    }
    let mut policy = profile(rules);
    for path in files {
        // Keep the named entry closed if it is created later, as well as a target it names now.
        for path in [path.clone(), real(path)] {
            policy += &format!("(deny file-read* file-write* (literal {}))\n", quote(&path));
        }
    }
    for path in directories {
        // The parent is already resolved. A shortcut at this name must not close another grant.
        policy += &format!("(deny file-read* file-write* (subpath {}))\n", quote(path));
    }
    for path in read_only {
        policy += &format!("(deny file-write* (subpath {}))\n", quote(&real(path)));
    }
    let mut out: Vec<OsString> = vec!["-p".into(), policy.into(), program.to_owned()];
    out.extend(args.iter().cloned());
    Some((SANDBOX_EXEC.into(), out))
}

/// The real path, as the sandbox will compare it (`/tmp` is `/private/tmp` on macOS).
fn real(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

fn quote(p: &Path) -> String {
    let s = p.to_string_lossy();
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The person's home, if known.
fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute())
}

/// Folders below the home that hold programs, not secrets: language toolchains. Read only.
pub fn toolchains() -> Vec<PathBuf> {
    let Some(h) = home() else { return vec![] };
    [
        ".rustup/toolchains",
        ".rustup/settings.toml",
        ".cargo/bin",
        ".nvm/versions",
        ".bun/bin",
        ".deno/bin",
        ".volta/tools",
        ".local/bin",
        ".pyenv/versions",
        ".pyenv/shims",
        "go/bin",
        ".sdkman/candidates",
    ]
    .iter()
    .map(|p| h.join(p))
    .filter(|p| p.exists())
    .collect()
}

/// System places every program needs to start. Nothing in the person's home.
const SYSTEM_READ: &[&str] = &[
    "/usr",
    "/bin",
    "/sbin",
    "/System",
    "/opt/homebrew",
    "/opt/local",
    "/private/etc",
    "/private/var/db/timezone",
    "/private/var/db/dyld",
    "/private/var/select",
    "/Library/Apple",
    "/Library/Developer",
    "/Library/Frameworks",
    "/Library/Fonts",
    "/Library/Java",
    "/Library/Preferences/Logging",
    "/Library/Preferences/.GlobalPreferences.plist",
    "/Applications/Xcode.app",
    "/dev/fd",
];
/// Devices a shell uses. Not disks.
const DEVICES: &[&str] =
    &["/dev/null", "/dev/zero", "/dev/random", "/dev/urandom", "/dev/tty", "/dev/dtracehelper"];
// `/dev/tty` is always the command's own terminal; `/dev/ttysN` are everyone's, so only the one
// given in `write` is allowed.

/// System settings a program may read by name: the machine and the operating system, never other
/// programs (`kern.proc.*`, `kern.procargs*`, `kern.file`).
const SYSCTL_PREFIXES: &[&str] =
    &["hw.", "machdep.", "vm.", "sysctl.proc_", "security.mac.", "net.routetable"];
const SYSCTL_NAMES: &[&str] = &[
    "kern.ostype",
    "kern.osrelease",
    "kern.osrevision",
    "kern.osversion",
    "kern.osproductversion",
    "kern.osproductversioncompat",
    "kern.osvariant_status",
    "kern.version",
    "kern.hostname",
    "kern.boottime",
    "kern.argmax",
    "kern.maxfiles",
    "kern.maxfilesperproc",
    "kern.maxproc",
    "kern.maxprocperuid",
    "kern.ngroups",
    "kern.clockrate",
    "kern.usrstack64",
    "kern.secure_kernel",
    "kern.hv_support",
    "kern.hv_vmm_present",
    "kern.tcsm_available",
    "kern.tcsm_enable",
    "kern.memorystatus_level",
    "kern.bootargs",
    "kern.uuid",
    "kern.waketime",
    "kern.sleeptime",
    "kern.monotonicclock",
    "kern.iossupportversion",
    "kern.num_tasks",
    "kern.num_threads",
    "kern.check_openevt",
    "kern.safeboot",
    "kern.pagesize",
    "kern.posix1version",
    "kern.job_control",
    "kern.saved_ids",
    "kern.bootsessionuuid",
    "kern.timer.longterm.qlen",
    "kern.willshutdown",
    "kern.hostid",
    "kern.maxvnodes",
    "kern.dtrace.dof_mode",
];

/// Where Homebrew keeps databases and server settings: closed, except certificates and OpenSSL's
/// settings, which programs that reach the network need.
const BREW: &[&str] = &["/opt/homebrew", "/usr/local"];

/// The folder with the developer tools' real programs. Put it first on a confined command's PATH:
/// `/usr/bin/git` and friends are shims that look the tool up through a shared cache, which a
/// confined command may read but not write.
pub fn developer_bin() -> Option<PathBuf> {
    let dev = std::fs::read_link("/private/var/db/xcode_select_link")
        .ok()
        .unwrap_or_else(|| PathBuf::from("/Library/Developer/CommandLineTools"));
    Some(dev.join("usr/bin")).filter(|p| p.is_dir())
}

/// A Seatbelt profile that denies everything not listed.
pub fn profile(r: &Rules) -> String {
    let mut p = String::from("(version 1)\n(deny default)\n");
    p += "(allow process-exec process-fork)\n(allow signal (target same-sandbox))\n";
    // Its own processes only: no list of what else runs, and no other program's arguments or
    // environment, where keys live.
    p += "(allow process-info* (target same-sandbox))\n";
    let names: String = SYSCTL_NAMES.iter().map(|n| format!(" (sysctl-name \"{n}\")")).collect();
    let prefixes: String = SYSCTL_PREFIXES.iter().map(|n| format!(" (sysctl-name-prefix \"{n}\")")).collect();
    p += &format!("(allow sysctl-read{names}{prefixes})\n");
    // Looking up a path's details lets programs resolve where they are; it reveals no contents.
    p += "(allow file-read-metadata)\n";
    // Only the services a shell and its tools need. No launchd, Apple Events or pasteboard, which
    // would let a command ask another app to act for it.
    p += "(allow mach-lookup (global-name \"com.apple.system.opendirectoryd.libinfo\") (global-name \"com.apple.system.notification_center\") (global-name \"com.apple.system.logger\") (global-name \"com.apple.bsd.dirhelper\"))\n";
    p += "(allow ipc-posix-shm-read-data (ipc-posix-name \"apple.shm.notification_center\"))\n";
    let list = |ps: &mut dyn Iterator<Item = PathBuf>| {
        ps.map(|x| format!(" (subpath {})", quote(&real(&x)))).collect::<String>()
    };
    let system = list(&mut SYSTEM_READ.iter().map(PathBuf::from).filter(|x| x.exists()));
    let devices: String = DEVICES.iter().map(|d| format!(" (literal \"{d}\")")).collect();
    let read = list(&mut r.read.iter().cloned());
    let work = list(&mut r.work.iter().chain(&r.write).cloned().chain(std::iter::once(r.tmp.clone())));
    p += &format!("(allow file-read* (literal \"/\"){system}{devices}{read}{work})\n");
    // Writing: its folders, plain devices, and its own terminal (given in `write`), never another's.
    p += &format!("(allow file-write*{work}{devices})\n");
    let ttys: String = r
        .write
        .iter()
        .filter(|w| w.starts_with("/dev/tty"))
        .map(|w| format!(" (literal {})", quote(w)))
        .collect();
    p += &format!("(allow file-ioctl (literal \"/dev/tty\"){ttys})\n");
    // The developer tools' shared cache of where tools are: read, never written.
    p += "(allow file-read* (regex #\"^/private/var/folders/[^/]+/[^/]+/T/xcrun_db\"))\n";
    for b in BREW {
        p += &format!("(deny file-read* file-write* (subpath \"{b}/var\") (subpath \"{b}/etc\"))\n");
        p += &format!(
            "(allow file-read* (subpath \"{b}/etc/ca-certificates\") (regex #\"^{b}/etc/openssl\"))\n"
        );
    }
    if !r.closed.is_empty() {
        let closed = list(&mut r.closed.iter().cloned());
        p += &format!("(deny file-read* file-write*{closed})\n");
        // Work folders inside a closed place stay open; nothing else does.
        let inside: Vec<PathBuf> = r
            .work
            .iter()
            .chain(std::iter::once(&r.tmp))
            .filter(|w| r.closed.iter().any(|c| real(w).starts_with(real(c))))
            .cloned()
            .collect();
        if !inside.is_empty() {
            let w = list(&mut inside.into_iter());
            p += &format!("(allow file-read* file-write*{w})\n");
        }
    }
    let own = |ports: &[u16]| {
        ports
            .iter()
            .map(|port| format!("(allow network-outbound (remote ip \"localhost:{port}\"))\n"))
            .collect::<String>()
    };
    match &r.net {
        Net::None => {}
        Net::LocalPorts(ports) => p += &own(ports),
        Net::Open { closed_ports, local_ports } => {
            p += "(allow network-outbound (remote ip \"*:*\"))\n";
            // Names are looked up through this socket and these services; certificates through trustd.
            p += "(allow network-outbound (literal \"/private/var/run/mDNSResponder\"))\n";
            p += "(allow mach-lookup (global-name \"com.apple.trustd\") (global-name \"com.apple.trustd.agent\") (global-name \"com.apple.SystemConfiguration.configd\") (global-name \"com.apple.SystemConfiguration.DNSConfiguration\") (global-name \"com.apple.networkd\") (global-name \"com.apple.dnssd.service\"))\n";
            p += "(allow file-read* (subpath \"/Library/Keychains/System.keychain\") (subpath \"/private/var/db/mds\") (literal \"/Library/Preferences/com.apple.security.plist\"))\n";
            // Nothing else on this computer: the engine and every other program listening here.
            p += "(deny network-outbound (remote ip \"localhost:*\"))\n";
            for port in closed_ports {
                p += &format!("(deny network-outbound (remote ip \"*:{port}\"))\n");
            }
            p += &own(local_ports);
        }
    }
    if r.listen {
        p += "(allow network-bind network-inbound (local ip \"localhost:*\"))\n";
    }
    p
}

/// bubblewrap arguments: only what is bound exists inside. `None` when the network asked for
/// cannot be expressed (bubblewrap cannot open some ports and not others).
fn bwrap_args(r: &Rules) -> Option<Vec<OsString>> {
    let mut a: Vec<OsString> = vec![];
    let mut push = |xs: &[&OsStr]| a.extend(xs.iter().map(|x| x.to_os_string()));
    push(&["--die-with-parent".as_ref(), "--new-session".as_ref(), "--unshare-all".as_ref()]);
    // bubblewrap shares all of the network or none: it cannot keep this computer's own addresses
    // closed, and a server inside a private network cannot be reached. Refuse both.
    if r.net != Net::None || r.listen {
        return None;
    }
    push(&[
        "--dev".as_ref(),
        "/dev".as_ref(),
        "--proc".as_ref(),
        "/proc".as_ref(),
        "--tmpfs".as_ref(),
        "/tmp".as_ref(),
    ]);
    for s in [
        "/usr",
        "/bin",
        "/sbin",
        "/lib",
        "/lib64",
        "/lib32",
        "/etc",
        "/opt",
        "/nix/store",
        "/run/current-system",
    ] {
        push(&["--ro-bind-try".as_ref(), s.as_ref(), s.as_ref()]);
    }
    let closed = |p: &Path| r.closed.iter().any(|c| real(p).starts_with(real(c)));
    for p in r.read.iter().filter(|p| !closed(p)) {
        let p = real(p);
        push(&["--ro-bind-try".as_ref(), p.as_os_str(), p.as_os_str()]);
    }
    for p in r.write.iter().filter(|p| !closed(p)).chain(&r.work).chain(std::iter::once(&r.tmp)) {
        let p = real(p);
        push(&["--bind".as_ref(), p.as_os_str(), p.as_os_str()]);
    }
    Some(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_lists_what_may_be_read() {
        let r = Rules {
            work: vec!["/w".into()],
            tmp: "/t".into(),
            closed: vec!["/home/c".into()],
            net: Net::Open { closed_ports: vec![4100], local_ports: vec![] },
            ..Default::default()
        };
        let p = profile(&r);
        assert!(p.starts_with("(version 1)\n(deny default)"));
        assert!(p.contains("(subpath \"/w\")"));
        assert!(p.contains("(deny file-read* file-write* (subpath \"/home/c\"))"));
        assert!(p.contains("(deny network-outbound (remote ip \"*:4100\"))"));
        assert!(!p.contains("(allow file-read*)"), "never everything");
    }
    #[test]
    fn quotes_cannot_break_out() {
        assert_eq!(quote(Path::new("/a\"b\\c")), "\"/a\\\"b\\\\c\"");
    }
}
