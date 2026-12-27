//! Did it work. After an action the app is read again and the answer says what was seen, in one of
//! a few fixed kinds: done (with what changed), or nothing visible changed. (Refusals say "the app
//! changed since it was read" or "not possible here" as errors before anything is done.) An unclear
//! result is never repeated by Chausar itself, and the same action asked for in the same place a
//! fourth time in a row is not done: the agent is told to look again or ask the owner. Text that the
//! field already holds after the same typing is not typed twice.
//!
//! The repeat guard follows DeskDive's `gate.rs` (`RepeatGuard`, four in a row; MIT or
//! Apache-2.0); comparing a field's text across editors follows freefall's `Executor.swift` (MIT).
//! See THIRD_PARTY.md.

use crate::judge;
use crate::keys;
use crate::platform::Computer;
use chausar_kernel::{Code, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

pub const REPEAT_LIMIT: usize = 4;
/// Points closer than this are the same place.
pub const SAME_PLACE: f64 = 8.0;

/// What was seen after an action.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Seen {
    /// `done` or `nothing_changed`.
    pub kind: String,
    pub what: String,
}

impl Seen {
    fn done(what: impl Into<String>) -> Seen {
        Seen { kind: "done".into(), what: what.into() }
    }
    fn nothing(what: impl Into<String>) -> Seen {
        Seen { kind: "nothing_changed".into(), what: what.into() }
    }
}

/// What the app showed, compared before and after.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Look {
    pub focus: Option<(String, String)>,
    pub field: Option<String>,
    pub windows: Vec<String>,
    pub sum: u64,
}

/// Read the app now. Never fails: what cannot be read is left empty.
pub fn look(c: &dyn Computer, pid: i32, field: Option<&str>) -> Look {
    let tree = c.tree(pid, 800).unwrap_or_default();
    let mut h = DefaultHasher::new();
    for n in &tree {
        n.role.hash(&mut h);
        judge::label(n).hash(&mut h);
        if !keys::secret(n) {
            n.value.hash(&mut h);
        }
        n.enabled.hash(&mut h);
    }
    let focus = c.focused(pid).ok().flatten();
    let field_value = match field {
        Some(r) => tree.iter().find(|n| n.r#ref == r).cloned(),
        None => focus.clone(),
    }
    .filter(|n| !keys::secret(n))
    .and_then(|n| n.value);
    let mut windows: Vec<String> = c
        .windows()
        .unwrap_or_default()
        .into_iter()
        .filter(|w| w.pid == pid)
        .map(|w| w.title.unwrap_or_default())
        .collect();
    windows.sort();
    Look {
        focus: focus.map(|n| (n.r#ref.clone(), judge::label(&n))),
        field: field_value,
        windows,
        sum: h.finish(),
    }
}

/// Text as editors store it differs from what was typed: other spaces and quotes, line ends,
/// invisible marks. Compared after making those the same.
pub fn same_text(s: &str) -> String {
    s.replace("\r\n", "\n")
        .chars()
        .filter(|c| !matches!(c, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}'))
        .map(|c| match c {
            '\u{a0}' | '\u{2007}' | '\u{202f}' => ' ',
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' => '"',
            '\u{2013}' | '\u{2014}' => '-',
            '\r' => '\n',
            c => c,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether the field holds the text that was typed.
pub fn holds(field: Option<&str>, text: &str) -> bool {
    let want = same_text(text);
    !want.is_empty() && field.is_some_and(|f| same_text(f).contains(&want))
}

pub fn compare(before: &Look, after: &Look, kind: &str, text: Option<&str>) -> Seen {
    if matches!(kind, "type" | "set_value")
        && let Some(t) = text
    {
        return if holds(after.field.as_deref(), t) {
            Seen::done("The field now holds the text.")
        } else if after.field.is_none() {
            Seen::nothing(
                "What the field holds could not be read. Read the field before typing anything again.",
            )
        } else {
            Seen::nothing(
                "The field does not show the text. It was not typed again; read the field before deciding.",
            )
        };
    }
    if before.windows != after.windows {
        let titles = after.windows.iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(", ");
        return Seen::done(if titles.is_empty() {
            "A window or sheet opened or closed.".to_string()
        } else {
            format!("A window or sheet opened or closed. Windows now: {titles}.")
        });
    }
    if before.focus != after.focus
        && let Some((_, name)) = &after.focus
    {
        return Seen::done(format!("The keyboard moved to \"{name}\"."));
    }
    if before.sum != after.sum {
        return Seen::done("The app's window changed.");
    }
    Seen::nothing("Nothing visible changed. It was not repeated; look at the app again before doing more.")
}

/// The last action per workspace, and how often it came in a row.
#[derive(Default)]
pub struct Repeats(Mutex<HashMap<String, Last>>);

#[derive(Default)]
struct Last {
    key: String,
    at: Option<(f64, f64)>,
    count: usize,
    typed: bool,
}

/// The same action: the same key, and points no further apart than `SAME_PLACE`.
pub struct Act<'a> {
    pub key: &'a str,
    pub at: Option<(f64, f64)>,
}

/// What makes two actions the same: the kind, the app, the control or the place, and what is typed.
pub fn key_of(kind: &str, pid: i32, r: Option<&str>, more: &str) -> String {
    format!("{kind}|{pid}|{}|{more}", r.unwrap_or_default())
}

impl Repeats {
    /// Before acting: `Err` on the fourth time in a row, or when the same text was typed and the
    /// field holds it.
    pub fn before(&self, ws: &str, a: Act, typing: bool) -> Result<()> {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let e = g.entry(ws.to_string()).or_default();
        let near = match (e.at, a.at) {
            (Some((x0, y0)), Some((x1, y1))) => {
                (x0 - x1).abs() <= SAME_PLACE && (y0 - y1).abs() <= SAME_PLACE
            }
            (None, None) => true,
            _ => false,
        };
        if e.key == a.key && near {
            if typing && e.typed {
                return Err(Error::new(
                    Code::NotAllowedNow,
                    "This text was just typed and the field holds it. It is not typed twice.",
                )
                .recovery("Read the field. Type only what is missing."));
            }
            if e.count + 1 >= REPEAT_LIMIT {
                return Err(Error::new(
                    Code::NotAllowedNow,
                    "The same action in the same place was asked for four times in a row. It is not done again.",
                )
                .recovery("Look at the app again and try another way, or ask the owner with computer.hand_over."));
            }
            e.count += 1;
        } else {
            *e = Last { key: a.key.to_string(), at: a.at, count: 1, typed: false };
        }
        Ok(())
    }

    /// After acting: whether the text was seen in the field.
    pub fn after(&self, ws: &str, done_typing: bool) {
        if let Some(e) = self.0.lock().unwrap_or_else(|e| e.into_inner()).get_mut(ws) {
            e.typed = done_typing;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editors_store_text_differently() {
        assert!(holds(Some("Dear\u{a0}Asha,\r\n\u{201c}hi\u{201d}\u{200b}"), "Dear Asha,\n\"hi\""));
        assert!(!holds(Some("Dear"), "Dear Asha"));
        assert!(!holds(Some("anything"), "  "));
    }
    #[test]
    fn the_fourth_time_is_refused() {
        let r = Repeats::default();
        let k = key_of("click", 1, None, "");
        let at = |x, y| Act { key: &k, at: Some((x, y)) };
        r.before("ws", at(100.0, 100.0), false).unwrap();
        r.before("ws", at(103.0, 96.0), false).unwrap();
        r.before("ws", at(100.0, 100.0), false).unwrap();
        assert!(r.before("ws", at(99.0, 101.0), false).is_err());
        // Somewhere else, or something else, in between starts again.
        r.before("ws", at(200.0, 100.0), false).unwrap();
        r.before("ws", Act { key: "other", at: None }, false).unwrap();
        r.before("ws", at(100.0, 100.0), false).unwrap();
    }
}
