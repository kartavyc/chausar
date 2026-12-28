//! Tiny stdio fixture compiled directly by mcp_repair. No external dependencies.
use std::io::{self, BufRead, Write};

fn main() {
    assert_eq!(std::env::args().count(), 1);
    assert!(std::env::var_os("FIXTURE_KEY").is_none());
    for line in io::stdin().lock().lines() {
        let request = line.unwrap();
        let Some((_, rest)) = request.split_once("\"id\":") else { continue };
        let id = rest.split([',', '}']).next().unwrap();
        let result = if request.contains("\"initialize\"") {
            r#"{"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}"#
        } else if request.contains("\"tools/list\"") {
            r#"{"tools":[{"name":"lookup","inputSchema":{"type":"object","properties":{}}}]}"#
        } else {
            continue;
        };
        println!(r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#);
        io::stdout().flush().unwrap();
    }
}
