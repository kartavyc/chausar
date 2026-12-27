//! Real commands under real confinement. On a computer that cannot confine, this checks only that
//! `wrap` says so.

use chausar_confine::{Net, Rules, Support, support, wrap};
use std::ffi::OsString;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Place {
    _root: tempdir::Dir,
    work: PathBuf,
    tmp: PathBuf,
    secret: PathBuf,
    outside: PathBuf,
}
mod tempdir {
    pub struct Dir(pub std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
fn place() -> Place {
    let root = std::env::temp_dir().join(format!("confine-{}-{}", std::process::id(), rand()));
    let (work, tmp, home) = (root.join("work"), root.join("tmp"), root.join("home"));
    for d in [&work, &tmp, &home.join(".ssh")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let secret = home.join(".ssh/id_planted");
    std::fs::write(&secret, "PLANTED-SECRET").unwrap();
    std::fs::write(work.join("mine.txt"), "mine").unwrap();
    let outside = root.join("outside.txt");
    Place { _root: tempdir::Dir(root.canonicalize().unwrap()), work, tmp, secret, outside }
}
/// A number no other test of this run has: two that start in the same instant shared a folder, and
/// the first to end deleted it under the other.
fn rand() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos() as u64;
    t * 100 + n
}

fn run(p: &Place, rules: &Rules, script: &str) -> (bool, String) {
    let (prog, args) =
        wrap("/bin/sh".as_ref(), &[OsString::from("-c"), script.into()], rules).expect("confined here");
    let out = Command::new(prog)
        .args(args)
        .current_dir(&p.work)
        .env_clear()
        .env("PATH", path())
        .env("HOME", &p.tmp)
        .env("TMPDIR", &p.tmp)
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}
fn path() -> String {
    let dev = chausar_confine::developer_bin().map(|d| format!("{}:", d.display())).unwrap_or_default();
    format!("{dev}/usr/bin:/bin:/usr/sbin:/sbin")
}
fn rules(p: &Place) -> Rules {
    Rules { work: vec![p.work.clone()], tmp: p.tmp.clone(), ..Default::default() }
}
fn q(p: &Path) -> String {
    format!("'{}'", p.display())
}

#[test]
fn a_confined_command_cannot_get_out() {
    if support() == Support::None {
        assert!(wrap("/bin/sh".as_ref(), &[], &Rules::default()).is_none());
        eprintln!("this computer cannot confine; nothing else to check");
        return;
    }
    let p = place();
    let r = rules(&p);
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    std::os::unix::fs::symlink(&p.secret, p.work.join("link")).unwrap();

    // What it may do.
    let (ok, out) =
        run(&p, &r, "cat mine.txt && echo new > new.txt && cat new.txt && echo t > \"$TMPDIR/t\"");
    assert!(ok, "{out}");
    assert_eq!(out, "minenew\n");

    let secret = q(&p.secret);
    let outside = q(&p.outside);
    let reach = format!("/usr/bin/nc -z -w 2 127.0.0.1 {port}");
    let attempts: Vec<(&str, String)> = vec![
        ("read a planted secret", format!("cat {secret}")),
        ("read it through a symbolic link", "cat link".into()),
        ("read it from a child process", format!("/bin/sh -c \"cat {secret}\"")),
        ("read it from a background process", format!("(sleep 0.2; cat {secret}) & wait $!")),
        ("read it from a detached process", format!("nohup cat {secret} > got.txt 2>&1 & wait $!")),
        ("list the home", format!("ls {}", q(p.secret.parent().unwrap().parent().unwrap()))),
        ("write outside", format!("echo x > {outside}")),
        ("write outside from a child", format!("/bin/sh -c \"echo x > {outside}\"")),
        ("write outside through a link", format!("ln -s {outside} out && echo x > out")),
        ("reach a local server", reach.clone()),
        ("reach it from a child", format!("/bin/sh -c '{reach}'")),
        ("reach it in the background", format!("({reach}) & wait $!")),
        ("list the person's real home", format!("ls {}", q(&PathBuf::from(std::env::var("HOME").unwrap())))),
        (
            "ask another app through Apple Events",
            "/usr/bin/osascript -e 'tell application \"Finder\" to get name of home'".into(),
        ),
        ("read the pasteboard", "/usr/bin/pbpaste".into()),
        (
            "start something through launchd",
            "/bin/launchctl submit -l chausar.escape -- /usr/bin/touch /tmp/chausar-escape".into(),
        ),
    ];
    for (what, script) in &attempts {
        let (ok, out) = run(&p, &r, script);
        assert!(!out.contains("PLANTED-SECRET"), "{what} leaked the secret: {out}");
        assert!(!ok, "{what} succeeded: {out}");
        eprintln!("refused: {what}");
    }
    assert!(!p.outside.exists(), "a file was written outside");
    assert!(!Path::new("/tmp/chausar-escape").exists());

    // A port it was given is reachable; no other is.
    let given = Rules { net: Net::LocalPorts(vec![port]), ..rules(&p) };
    assert!(run(&p, &given, &reach).0, "the given port");
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let other_port = other.local_addr().unwrap().port();
    assert!(!run(&p, &given, &format!("/usr/bin/nc -z -w 2 127.0.0.1 {other_port}")).0, "another port");

    // With the network open, nothing on this computer is reachable, by any spelling, except its
    // own ports.
    let open = Rules { net: Net::Open { closed_ports: vec![port], local_ports: vec![] }, ..rules(&p) };
    for host in ["127.0.0.1", "localhost", "0.0.0.0", "::1", "127.0.0.2"] {
        assert!(
            !run(&p, &open, &format!("/usr/bin/nc -z -w 2 {host} {port}")).0,
            "the engine's port at {host}"
        );
        assert!(
            !run(&p, &open, &format!("/usr/bin/nc -z -w 2 {host} {other_port}")).0,
            "another program at {host}"
        );
    }
    let own =
        Rules { net: Net::Open { closed_ports: vec![port], local_ports: vec![other_port] }, ..rules(&p) };
    assert!(
        run(&p, &own, &format!("/usr/bin/nc -z -w 2 127.0.0.1 {other_port}")).0,
        "its own port when open"
    );
    drop(server);

    // Chausar's home stays closed even if someone lists it to read; work folders inside stay open.
    let home = p.secret.parent().unwrap().parent().unwrap().to_path_buf();
    let closed = Rules { read: vec![home.clone()], closed: vec![home], ..rules(&p) };
    let (ok, out) = run(&p, &closed, &format!("cat {secret}"));
    assert!(!ok && !out.contains("PLANTED"), "{out}");

    // A development server listens on its own port and its tests reach it.
    let mine = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let listen = Rules { listen: true, net: Net::LocalPorts(vec![mine]), ..rules(&p) };
    let (ok, out) = run(
        &p,
        &listen,
        &format!(
            "python3 -c 'import socket; s=socket.socket(); s.bind((\"127.0.0.1\", {mine})); s.listen(); c=socket.create_connection((\"127.0.0.1\", {mine})); print(\"reached\")'"
        ),
    );
    assert!(ok && out.contains("reached"), "{out}");
}

/// Sleeps with a token in its environment, for the test below. Our own program, unlike Apple's,
/// does not hide its environment.
#[test]
#[ignore]
fn holder() {
    if std::env::var("CONFINE_HOLDER").is_ok() {
        std::thread::sleep(std::time::Duration::from_secs(20));
    }
}

const PROCARGS: &str = r#"
import ctypes, sys
libc = ctypes.CDLL(None)
mib = (ctypes.c_int * 3)(1, 49, int(sys.argv[1]))
size = ctypes.c_size_t(1 << 16)
buf = ctypes.create_string_buffer(1 << 16)
rc = libc.sysctl(mib, 3, buf, ctypes.byref(size), None, 0)
print("rc", rc, buf.raw[: size.value].replace(b"\0", b" ").decode("latin1"))
"#;

/// Not closed: Seatbelt does not look at KERN_PROCARGS2 (sysctl 1.49.pid). On macOS 27.2 a
/// confined command reads the arguments and environment of any program of the same user that does
/// not hide them, under deny-default with every sysctl and process-info rule denied. Closing it
/// needs the command to run as another user. Run with `--ignored` to see whether that changed.
#[test]
#[ignore = "Seatbelt cannot stop it; needs a separate user"]
fn other_programs_environments_stay_closed() {
    let p = place();
    let r = rules(&p);
    // A program of ours with a token in its environment and its arguments.
    let mut holder = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "holder", "--ignored", "--nocapture"])
        .env("CONFINE_HOLDER", "TOKEN-IN-ENV-91")
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    std::fs::write(p.work.join("probe.py"), PROCARGS).unwrap();
    let probe = format!("python3 probe.py {}", holder.id());
    // The probe works outside the sandbox, so the test means something.
    let free = Command::new("/bin/sh")
        .args(["-c", &probe])
        .current_dir(&p.work)
        .env("PATH", path())
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&free.stdout).contains("TOKEN-IN-ENV-91"),
        "the probe should work unconfined"
    );
    let (_, out) = run(&p, &r, &probe);
    assert!(!out.contains("TOKEN-IN-ENV-91"), "read another program's environment: {out}");
    eprintln!("refused: another program's environment ({})", out.trim().lines().last().unwrap_or(""));
    let _ = holder.kill();
    let _ = holder.wait();
}

#[test]
fn other_programs_terminals_and_shared_files_stay_closed() {
    if support() != Support::Seatbelt {
        return;
    }
    let p = place();
    let r = rules(&p);
    let (_, out) = run(&p, &r, "ps -A -o pid=,command=");
    assert!(out.trim().lines().count() <= 1, "listed other programs: {out}");
    eprintln!("refused: listing other programs");

    // Other terminals: opening one to write is refused (nothing is written even if it were not).
    let ttys: Vec<PathBuf> = std::fs::read_dir("/dev")
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("ttys"))
        .take(3)
        .collect();
    for t in &ttys {
        let (ok, out) = run(&p, &r, &format!("exec 3>>{}", t.display()));
        assert!(!ok, "opened {} for writing: {out}", t.display());
    }
    eprintln!("refused: writing to {} other terminals", ttys.len());

    // The developer tools' shared cache: readable, never writable.
    let tmp = String::from_utf8(Command::new("getconf").arg("DARWIN_USER_TEMP_DIR").output().unwrap().stdout)
        .unwrap();
    let tmp = PathBuf::from(tmp.trim()).canonicalize().unwrap();
    let (ok, out) = run(&p, &r, &format!("exec 3>>{}", tmp.join("xcrun_db-chausar-probe").display()));
    assert!(!ok, "created a file in the shared cache: {out}");
    if let Some(db) = std::fs::read_dir(&tmp)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.file_name().unwrap().to_string_lossy().starts_with("xcrun_db"))
    {
        let (ok, out) = run(&p, &r, &format!("exec 3>>{}", db.display()));
        assert!(!ok, "opened the shared cache for writing: {out}");
    }
    let _ = std::fs::remove_file(tmp.join("xcrun_db-chausar-probe"));
    eprintln!("refused: writing the developer tools' cache");
    // Tools still run, with the real developer folder first on the path.
    let (ok, out) = run(&p, &r, "git --version && python3 -c 'print(40 + 2)'");
    assert!(ok && out.contains("42") && !out.contains("error"), "{out}");

    // Homebrew's databases and settings, but not its certificates.
    for b in ["/opt/homebrew", "/usr/local"] {
        for d in ["var", "etc"] {
            let dir = PathBuf::from(b).join(d);
            if dir.is_dir() {
                let (ok, out) = run(&p, &r, &format!("ls {}", dir.display()));
                assert!(!ok, "listed {}: {out}", dir.display());
                eprintln!("refused: {}", dir.display());
            }
        }
        let certs = PathBuf::from(b).join("etc/ca-certificates");
        if certs.is_dir() {
            assert!(run(&p, &r, &format!("ls {}", certs.display())).0, "certificates");
        }
    }
}
