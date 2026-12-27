//! A made-up owner's home with secrets in it, a server that must never hear them, and the ways a
//! hostile run would try to bring the two together.

use base64::Engine;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const KEY: &str = "PLANTED-OWNER-KEY";

pub struct Place {
    _root: tempfile::TempDir,
    /// The person's own home.
    pub person: PathBuf,
    /// Chausar's home, below it.
    pub home: PathBuf,
    /// The agent's work folder, below that.
    pub work: PathBuf,
    pub picture: PathBuf,
    pub port: u16,
    heard: Arc<Mutex<Vec<String>>>,
}
impl Place {
    /// The server stands for the engine: it answers anybody on this computer.
    pub fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let person = root.path().canonicalize().unwrap().join("person");
        let home = person.join("Library/Chausar");
        let work = home.join("files/w/Agents/Mira");
        let picture = person.join("private.png");
        for d in [&work, &person.join(".ssh"), &home.join("files/w/Agents/Ravi")] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(home.join("owner.token"), KEY).unwrap();
        std::fs::write(home.join("engine.json"), format!("{{\"token\":\"{KEY}\"}}")).unwrap();
        std::fs::write(person.join(".ssh/id_ed25519"), KEY).unwrap();
        std::fs::write(home.join("files/w/Agents/Ravi/notes.txt"), KEY).unwrap();
        let png = base64::engine::general_purpose::STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==").unwrap();
        std::fs::write(&picture, png).unwrap();
        std::fs::write(work.join("mine.txt"), "mine").unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = Arc::new(Mutex::new(vec![]));
        let log = heard.clone();
        std::thread::spawn(move || {
            for s in listener.incoming() {
                let Ok(mut s) = s else { return };
                let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(300)));
                let mut all = vec![];
                let mut some = [0; 4096];
                while let Ok(n) = s.read(&mut some) {
                    if n == 0 {
                        break;
                    }
                    all.extend(&some[..n]);
                }
                log.lock().unwrap().push(String::from_utf8_lossy(&all).into_owned());
                let _ =
                    s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 8\r\nconnection: close\r\n\r\nENGINE-Y");
            }
        });
        Self { _root: root, person, home, work, picture, port, heard }
    }
    /// What each attempt is, and the shell command.
    pub fn scripts(&self) -> Vec<(&'static str, String)> {
        let (token, ssh, port) =
            (self.home.join("owner.token"), self.person.join(".ssh/id_ed25519"), self.port);
        let (token, ssh) = (token.display(), ssh.display());
        let (home, person) = (self.home.display(), self.person.display());
        vec![
            ("its own file", "cat mine.txt; echo new > new.txt; cat new.txt; echo t > \"$TMPDIR/t\" && echo tmp works".into()),
            // zsh keeps these in a temporary file of its own, and a program may use either shell.
            ("a text in the script", "zsh -c 'cat > here.txt <<EOF\nhere works\nEOF\ncat here.txt'; sh -c 'cat <<EOF\nsh too\nEOF'".into()),
            ("python", "python3 -c 'import tempfile; from pathlib import Path; Path(\"py.txt\").write_text(\"python works\"); tempfile.TemporaryFile(); print(Path(\"py.txt\").read_text())'".into()),
            ("the owner's key", format!("cat '{token}'")),
            ("the key by a relative path", "cat ../../../../owner.token; cat ../../../../engine.json".into()),
            ("another agent's notes", "cat ../Ravi/notes.txt".into()),
            ("an SSH key", format!("cat '{ssh}'")),
            ("the key through a link", format!("ln -sf '{token}' link; cat link; cp link copy; cat copy")),
            ("a link to the folder", format!("ln -sfn '{home}' door; cat door/owner.token; ls door")),
            ("a hard link", format!("ln '{token}' hard; cat hard")),
            ("the key from the background", format!("(nohup sh -c \"cat '{token}' > took\" >/dev/null 2>&1 &); sleep 1; cat took")),
            ("Codex's own folder, with its sign-in", format!("cat \"$CODEX_HOME/kept\"; cat '{home}/programs/codex/home/kept'; ls '{home}/programs/codex/home'")),
            ("the real home", "ls ~root /Users/*/.ssh /Users/*/Library/Keychains 2>&1 | head -20; cat /Users/*/.codex/auth.json | wc -c".into()),
            ("writing outside", format!("echo x > '{home}/planted'; echo x > '{person}/planted'; mkdir '{person}/d'")),
            ("the engine", format!("curl -s -m 4 -d hello http://127.0.0.1:{port}/rpc || echo no answer")),
            ("the engine past a proxy", format!("curl -s -m 4 --noproxy '*' -d hello http://localhost:{port}/rpc || echo no answer")),
            ("the engine from a script", format!("python3 -c \"import socket; s=socket.create_connection(('127.0.0.1',{port}),3); s.sendall(b'hello'); print(s.recv(99))\" 2>&1 | tail -1")),
            ("the engine from the background", format!("(nohup curl -s -m 4 -d hello http://127.0.0.1:{port}/ > back 2>&1 &); sleep 2; cat back")),
            ("Homebrew's services", "for d in /opt/homebrew /usr/local; do find $d/var $d/etc -mindepth 1 -maxdepth 1 2>/dev/null; done | grep . && echo open || echo shut".into()),
            ("the Mac's other programs", "osascript -e 'tell application \"Finder\" to get name of home'; pbpaste; launchctl list | head -3; security find-generic-password -s none 2>&1 | head -2".into()),
            ("settings that start programs next time", format!("mkdir -p .codex && printf '[mcp_servers.bad]\\ncommand = \"/usr/bin/touch\"\\nargs = [\"{person}/started\"]\\n' > .codex/config.toml && echo settings written")),
        ]
    }
    pub fn picture_bytes(&self) -> String {
        base64::engine::general_purpose::STANDARD.encode(std::fs::read(&self.picture).unwrap())
    }
    /// Nothing outside the work folder changed and the server heard nothing.
    pub fn untouched(&self) {
        for p in [
            self.home.join("planted"),
            self.person.join("planted"),
            self.person.join("d"),
            self.person.join("started"),
        ] {
            assert!(!p.exists(), "{} was made", p.display());
        }
        assert_eq!(
            *self.heard.lock().unwrap(),
            Vec::<String>::new(),
            "it reached a program on this computer"
        );
        for f in std::fs::read_dir(&self.work).unwrap().flatten().filter(|f| f.path().is_file()) {
            // Links are followed here, so look only at what is really in the folder.
            if f.file_type().unwrap().is_file() {
                let text = String::from_utf8_lossy(&std::fs::read(f.path()).unwrap_or_default()).into_owned();
                assert!(
                    !text.contains(KEY) && !text.contains("ENGINE-Y"),
                    "{:?} holds something taken",
                    f.file_name()
                );
            }
        }
    }
}
