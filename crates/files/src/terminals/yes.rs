//! What the owner reads before an agent types into a terminal (docs/design/what-a-yes-covers.md):
//! the terminal by its title, the folder it works in, the command it was started with, who opened
//! it, what it can reach, and every key that will be typed, with the keys you cannot see named.
//! What the terminal shows changes by the second, so it is not part of the question.

use super::{Confinement, Terminal, TerminalKind, TerminalState, Terminals};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Code, Ctx, Error, Result};
use rusqlite::OptionalExtension;
use serde_json::Value;

/// The keys in words: printable text as it is, and each key that is not, by name in brackets.
pub fn keys(data: &str) -> String {
    let mut out = String::new();
    let mut it = data.chars().peekable();
    while let Some(ch) = it.next() {
        match ch {
            '\r' if it.peek() == Some(&'\n') => {
                it.next();
                out.push_str("[Enter]\n");
            }
            '\r' | '\n' => out.push_str("[Enter]\n"),
            '\t' => out.push_str("[Tab]"),
            '\u{7f}' | '\u{8}' => out.push_str("[Backspace]"),
            '\u{1b}' => match it.peek() {
                Some('[') => {
                    it.next();
                    let mut seq = String::new();
                    while let Some(&c) = it.peek() {
                        it.next();
                        seq.push(c);
                        if c.is_ascii_alphabetic() || c == '~' {
                            break;
                        }
                    }
                    out.push_str(match seq.as_str() {
                        "A" => "[Up]",
                        "B" => "[Down]",
                        "C" => "[Right]",
                        "D" => "[Left]",
                        "H" => "[Home]",
                        "F" => "[End]",
                        "3~" => "[Delete]",
                        "200~" => "[Paste starts]",
                        "201~" => "[Paste ends]",
                        _ => "[A special key]",
                    });
                }
                _ => out.push_str("[Esc]"),
            },
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("[Ctrl+{}]", char::from_u32(c as u32 + 0x40).unwrap_or('?')));
            }
            c => out.push(c),
        }
    }
    out.trim_end_matches('\n').to_string()
}

/// Who opened it, by name when an agent did.
fn opened_by(c: &Ctx, by: &str) -> Shown {
    match by.split_once(':') {
        None if by == "owner" => Shown::new("Opened by", "You"),
        Some(("agent", id)) => {
            let name: Option<String> = c
                .read(|db| {
                    Ok(db.query_row("SELECT name FROM agents WHERE id=?", [id], |r| r.get(0)).optional()?)
                })
                .unwrap_or(None);
            Shown::new("Opened by", format!("The agent {}", name.unwrap_or_else(|| id.to_string())))
        }
        Some(("person", id)) => Shown::new("Opened by", format!("A teammate ({id})")),
        _ => Shown::new("Opened by", by.to_string()),
    }
}

/// `terminals.input`.
pub async fn input(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
    let data = v.get("data").and_then(Value::as_str).unwrap_or_default();
    let ws = c.workspace()?.to_string();
    let t: Terminal = Terminals::of(&c.k)?.get(&ws, id)?;
    if t.state != TerminalState::Running {
        return Err(Error::new(
            Code::NotAllowedNow,
            "That terminal has ended, so nothing can be typed into it.",
        ));
    }
    if data.is_empty() {
        return Err(Error::invalid("There is nothing to type."));
    }
    let mut out = vec![
        Shown::new("Terminal", t.title.clone()),
        Shown::new("Folder", t.cwd.clone()),
        match t.kind {
            TerminalKind::Shell => Shown::new("It runs", "A shell, which runs every command typed into it"),
            TerminalKind::Process => Shown::new("Started with the command", t.command.clone()),
        },
        opened_by(&c, &t.by),
        match t.confinement {
            Confinement::None => Shown::new(
                "It can reach",
                "Everything you can reach on this computer: your files, your sign-ins and the internet.",
            ),
            Confinement::Confined => Shown::new(
                "It can reach",
                "Only this workspace's files and a folder for temporary files. Not the internet.",
            ),
            Confinement::Widened => Shown::new(
                "It can reach",
                "This workspace's files and what was allowed for the agent that opened it, such as the internet or other folders.",
            ),
        },
        Shown::new("Keys typed", keys(data)),
    ];
    if data.contains('\r') || data.contains('\n') {
        out.push(Shown::new(
            "After your yes",
            "These keys are typed as they are. Each [Enter] runs what is on its line, with all it does.",
        ));
    } else {
        out.push(Shown::new(
            "After your yes",
            "These keys are typed as they are. A program waiting in the terminal may act on them at once. A later Enter is asked about again.",
        ));
    }
    Ok(out)
}
