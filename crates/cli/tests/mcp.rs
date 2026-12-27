//! `chausar mcp` as an AI program starts it: no home, nothing but protocol on standard output.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

/// Answers every request with its own token and path, in the shape of a tool server.
fn engine() -> (u16, std::thread::JoinHandle<String>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let heard = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut head = String::new();
        let mut r = BufReader::new(s.try_clone().unwrap());
        while !head.ends_with("\r\n\r\n") {
            assert_ne!(r.read_line(&mut head).unwrap(), 0);
        }
        let small = head.to_lowercase();
        let length = small.split("content-length: ").nth(1).unwrap().split("\r\n").next().unwrap();
        let mut body = vec![0; length.parse().unwrap()];
        r.read_exact(&mut body).unwrap();
        let answer = r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#;
        let n = answer.len();
        write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {n}\r\n\r\n{answer}")
            .unwrap();
        head
    });
    (port, heard)
}

#[test]
fn it_passes_messages_on_and_needs_no_home() {
    let dir = std::env::temp_dir().join(format!("chausar-mcp-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (port, heard) = engine();
    let file = dir.join("tools.json");
    std::fs::write(&file, format!(r#"{{"url":"http://127.0.0.1:{port}/mcp","token":"only-here"}}"#)).unwrap();
    let home = dir.join("home");
    let mut child = Command::new(env!("CARGO_BIN_EXE_chausar"))
        .arg("mcp")
        .env("CHAUSAR_HOME", &home)
        .env("CHAUSAR_MCP_FILE", &file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, r#"{{"jsonrpc":"2.0","id":1,"method":"tools/list"}}"#).unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut line).unwrap();
    let line: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(line, serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": { "tools": [] } }));
    let head = heard.join().unwrap();
    assert!(head.starts_with("POST /mcp ") && head.contains("Bearer only-here"), "{head}");
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success() && out.stdout.is_empty(), "{out:?}");
    assert!(!home.exists(), "it made a home");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn by_hand_it_says_what_it_is() {
    let out = Command::new(env!("CARGO_BIN_EXE_chausar"))
        .arg("mcp")
        .env_remove("CHAUSAR_MCP_FILE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(said.contains("Chausar starts this by itself"), "{said}");
}
