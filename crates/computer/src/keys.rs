//! What a key or a combination would do, judged before it is pressed. It fails closed: plain moving
//! and editing inside a text field is using the app, Space and Return on a control are a press of
//! that control, deleting outside a text field is deleting, and anything else held with Command or
//! Control is sending unless it is on a short list that is harmless in every app. Some chords are
//! never sent at all, by anybody: they lock the Mac, log out, force apps to quit or reach the system
//! rather than the app.
//!
//! The lists of chords that are never sent follow freefall's `Executor.swift` (`sessionChords`,
//! `appOnlyChords`; MIT, Copyright (c) 2026 Freefall contributors, see THIRD_PARTY.md). They found
//! that Control+Command+Q posted to one process still locks the Mac.

use crate::judge;
use crate::platform::Node;
use chausar_kernel::{Code, Effect, Error, Result};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mod {
    Ctrl,
    Alt,
    Shift,
    Cmd,
}

/// A key with what is held with it. `key` is a normalized name: `return`, `space`, `delete`,
/// `forwarddelete`, `escape`, `tab`, arrows as `left`, `f5`, or one character such as `d` or `3`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub mods: BTreeSet<Mod>,
    pub key: String,
}

const NAMED: &[&str] = &[
    "return",
    "space",
    "tab",
    "delete",
    "forwarddelete",
    "escape",
    "left",
    "right",
    "up",
    "down",
    "home",
    "end",
    "pageup",
    "pagedown",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
];

fn norm_key(k: &str) -> Option<String> {
    let k = k.trim().to_lowercase();
    let n = match k.as_str() {
        "enter" | "numpadenter" | "\n" | "\r" => "return",
        "esc" => "escape",
        "backspace" => "delete",
        "del" | "forward_delete" | "forward delete" => "forwarddelete",
        " " => "space",
        "arrowleft" => "left",
        "arrowright" => "right",
        "arrowup" => "up",
        "arrowdown" => "down",
        "page_up" => "pageup",
        "page_down" => "pagedown",
        other => other,
    };
    if NAMED.contains(&n) || n.chars().count() == 1 && !n.chars().any(char::is_control) {
        Some(n.to_string())
    } else {
        None
    }
}

/// Read `cmd+shift+d`, `Return`, `ctrl+enter`. Modifiers are named as people and programs write them.
pub fn parse(combo: &str) -> Result<Chord> {
    let lower = combo.trim().to_lowercase();
    // A lone "+" is the key itself.
    let parts: Vec<&str> = if lower == "+" { vec!["+"] } else { lower.split('+').map(str::trim).collect() };
    let (mods, key) = parts.split_at(parts.len().saturating_sub(1));
    let mut set = BTreeSet::new();
    for m in mods {
        set.insert(match *m {
            "cmd" | "command" | "meta" | "super" => Mod::Cmd,
            "ctrl" | "control" => Mod::Ctrl,
            "alt" | "option" | "opt" => Mod::Alt,
            "shift" => Mod::Shift,
            other => return Err(Error::invalid(format!("Unknown modifier \"{other}\"."))),
        });
    }
    let k = key.first().copied().unwrap_or("");
    let key = norm_key(k).ok_or_else(|| Error::invalid(format!("Unknown key \"{k}\".")))?;
    Ok(Chord { mods: set, key })
}

fn chord(mods: &[Mod], key: &str) -> Chord {
    Chord { mods: mods.iter().copied().collect(), key: key.into() }
}

/// Lock, log out and Force Quit: these reach the system even when posted to one app.
fn session() -> Vec<Chord> {
    use Mod::*;
    vec![
        chord(&[Ctrl, Cmd], "q"),
        chord(&[Cmd, Shift], "q"),
        chord(&[Cmd, Alt, Shift], "q"),
        chord(&[Cmd, Alt], "escape"),
        chord(&[Cmd, Alt, Shift], "escape"),
    ]
}

/// The system's own shortcuts: app search, the app switcher, screenshots, the Dock, VoiceOver,
/// the keyboard focus keys, other desktops, the input source, and hiding every other app.
fn system() -> Vec<Chord> {
    use Mod::*;
    let mut v = vec![
        chord(&[Cmd], "space"),
        chord(&[Cmd, Alt], "space"),
        chord(&[Ctrl], "space"),
        chord(&[Ctrl, Alt], "space"),
        chord(&[Cmd], "tab"),
        chord(&[Cmd, Shift], "tab"),
        chord(&[Cmd, Alt], "d"),
        chord(&[Cmd], "f5"),
        chord(&[Cmd, Alt], "f5"),
        chord(&[Ctrl], "f2"),
        chord(&[Ctrl], "f3"),
        chord(&[Ctrl], "f8"),
        chord(&[Cmd, Alt], "h"),
    ];
    for k in ["3", "4", "5", "6"] {
        v.push(chord(&[Cmd, Shift], k));
        v.push(chord(&[Cmd, Shift, Ctrl], k));
    }
    for k in ["left", "right", "up", "down"] {
        v.push(chord(&[Ctrl], k));
    }
    v
}

/// Why this chord is never sent, by anybody, at any level.
pub fn never(c: &Chord) -> Option<Error> {
    if session().contains(c) {
        return Some(
            Error::new(
                Code::Denied,
                "This key combination locks the computer, logs out or forces apps to quit. Chausar never presses it.",
            )
            .recovery("Ask the owner to do it."),
        );
    }
    if system().contains(c) {
        return Some(
            Error::new(
                Code::Denied,
                "This key combination works the system, not the app. Chausar never presses it.",
            )
            .recovery("Ask the owner to do it."),
        );
    }
    None
}

/// Shortcuts that do the same harmless thing in every app: copy, select all, undo, redo, find,
/// find again, and moving between tabs.
pub fn harmless(c: &Chord) -> bool {
    use Mod::*;
    [
        chord(&[Cmd], "c"),
        chord(&[Cmd], "a"),
        chord(&[Cmd], "z"),
        chord(&[Cmd, Shift], "z"),
        chord(&[Cmd], "f"),
        chord(&[Cmd], "g"),
        chord(&[Cmd, Shift], "g"),
        chord(&[Ctrl], "tab"),
        chord(&[Ctrl, Shift], "tab"),
    ]
    .contains(c)
}

const MOVES: &[&str] = &["left", "right", "up", "down", "home", "end", "pageup", "pagedown", "tab", "escape"];

/// What the app itself says a shortcut does: the menu command with these keys.
#[derive(Debug, Clone)]
pub struct MenuSays {
    /// "Message > Send".
    pub path: String,
}

/// The keys, in words a person knows: `Command+Shift+D`.
pub fn spoken(c: &Chord) -> String {
    let mut parts: Vec<String> = c
        .mods
        .iter()
        .rev()
        .map(|m| {
            match m {
                Mod::Cmd => "Command",
                Mod::Shift => "Shift",
                Mod::Alt => "Option",
                Mod::Ctrl => "Control",
            }
            .to_string()
        })
        .collect();
    let key = match c.key.as_str() {
        "return" => "Return".to_string(),
        "space" => "Space".to_string(),
        "tab" => "Tab".to_string(),
        "delete" => "Delete".to_string(),
        "forwarddelete" => "Forward Delete".to_string(),
        "escape" => "Escape".to_string(),
        "left" => "Left Arrow".to_string(),
        "right" => "Right Arrow".to_string(),
        "up" => "Up Arrow".to_string(),
        "down" => "Down Arrow".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "pageup" => "Page Up".to_string(),
        "pagedown" => "Page Down".to_string(),
        k if k.starts_with('f') && k.len() > 1 => k.to_uppercase(),
        k => k.to_uppercase(),
    };
    parts.push(key);
    parts.join("+")
}

/// What the clipboard holds, for a paste: its text, nothing, or that it could not be read.
#[derive(Debug, Clone)]
pub enum Clip {
    Text(String),
    Unreadable,
}

/// A field that takes a password, a code or a PIN: only the owner types into it.
pub fn secret(n: &Node) -> bool {
    if n.role == "AXSecureTextField" || n.subrole.as_deref() == Some("AXSecureTextField") {
        return true;
    }
    if !judge::editable(n) {
        return false;
    }
    let name = judge::label(n).to_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |w: &str| {
        if w.contains(' ') { name.contains(w) } else { words.contains(&w) }
    };
    [
        "password",
        "passcode",
        "passphrase",
        "otp",
        "totp",
        "pin",
        "mpin",
        "upi pin",
        "cvv",
        "cvc",
        "verification code",
        "security code",
        "one time code",
        "one time password",
        "authentication code",
        "card number",
    ]
    .iter()
    .any(|w| has(w))
}

/// What only the owner types: passwords, codes and card numbers.
pub fn only_the_owner() -> Error {
    Error::new(Code::Denied, "This takes a password, a code or a card number. Only the owner types those.")
        .recovery("Hand the computer to the owner with computer.hand_over, and say what to type.")
}

/// Digits that form a payment card number (13 to 19 digits that pass the check digit), anywhere in
/// the text: only the owner types those.
pub fn has_card_number(text: &str) -> bool {
    let mut run: Vec<u32> = vec![];
    let mut found = false;
    let mut check = |run: &mut Vec<u32>| {
        if (13..=19).contains(&run.len()) && luhn(run) && run.windows(2).any(|w| w[0] != w[1]) {
            found = true;
        }
        run.clear();
    };
    for ch in text.chars() {
        match ch {
            '0'..='9' => run.push(ch as u32 - '0' as u32),
            ' ' | '-' if !run.is_empty() => {}
            _ => check(&mut run),
        }
    }
    check(&mut run);
    found
}

fn luhn(d: &[u32]) -> bool {
    let sum: u32 = d
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &x)| {
            if i % 2 == 1 {
                let y = x * 2;
                if y > 9 { y - 9 } else { y }
            } else {
                x
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

/// What pressing `c` would do, with the control that has the keyboard (`None` when nothing has it
/// or it cannot be read), what a paste would put in, and what the app's own menu says the keys do.
/// `Err` when the keys are never pressed, or only the owner may press them here.
pub fn judge_key(
    c: &Chord,
    focus: Option<&Node>,
    clip: Option<&Clip>,
    menu: Option<&MenuSays>,
    app: &str,
) -> Result<(Effect, String)> {
    if let Some(e) = never(c) {
        return Err(e);
    }
    let keys = spoken(c);
    let cmd = c.mods.contains(&Mod::Cmd) || c.mods.contains(&Mod::Ctrl);
    let field = focus.filter(|n| judge::editable(n));
    let typing = !cmd
        && (c.key.chars().count() == 1 || c.key == "space" || c.key == "delete" || c.key == "forwarddelete");
    if let Some(f) = focus
        && secret(f)
        && (typing || c.key == "v" && cmd)
    {
        return Err(only_the_owner());
    }
    let base: (Effect, String) = match c.key.as_str() {
        "return" => match focus {
            Some(n) if judge::editable(n) => judge::judge(judge::Gesture::Enter, Some(n)),
            Some(n) if !cmd => judge::judge(judge::Gesture::Press, Some(n)),
            _ => (
                Effect::Send,
                format!("{keys} where no text field has the keyboard can send or confirm in {app}."),
            ),
        },
        "space" if !cmd => match focus {
            Some(n) if judge::editable(n) => (Effect::Act, "typing a space".into()),
            Some(n) => judge::judge(judge::Gesture::Press, Some(n)),
            None => (
                Effect::Send,
                format!("Nothing could be found with the keyboard in {app}, so Space is treated as sending."),
            ),
        },
        k if MOVES.contains(&k) && !cmd => (Effect::Act, "moving around".into()),
        k if MOVES.contains(&k) && field.is_some() && !c.mods.contains(&Mod::Ctrl) => {
            (Effect::Act, "moving inside a text field".into())
        }
        "delete" | "forwarddelete" if field.is_some() => (Effect::Act, "deleting text in a field".into()),
        "delete" | "forwarddelete" => {
            (Effect::Delete, format!("{keys} outside a text field can delete what is chosen in {app}."))
        }
        "v" if cmd && c.mods.len() == 1 && c.mods.contains(&Mod::Cmd) => match (field, clip) {
            (None, _) => {
                (Effect::Send, format!("Pasting outside a text field can copy or move things in {app}."))
            }
            (Some(_), None | Some(Clip::Unreadable)) => (
                Effect::Send,
                "What would be pasted could not be read, so pasting is treated as sending.".into(),
            ),
            (Some(f), Some(Clip::Text(t))) if judge::has_break(t) => {
                let (e, why) = judge::judge(judge::Gesture::Enter, Some(f));
                (
                    e,
                    if e > Effect::Act {
                        format!("The text to paste holds a line break. {why}")
                    } else {
                        why
                    },
                )
            }
            (Some(_), Some(Clip::Text(_))) => (Effect::Act, "pasting text into a field".into()),
        },
        "x" if cmd && c.mods.len() == 1 && c.mods.contains(&Mod::Cmd) && field.is_some() => {
            (Effect::Act, "cutting text in a field".into())
        }
        _ if harmless(c) => (Effect::Act, format!("{keys} does the same harmless thing in every app")),
        _ if cmd => (Effect::Send, format!("{keys} is a shortcut that can do anything in {app}.")),
        _ if typing && field.is_some() => (Effect::Act, "typing".into()),
        _ => (Effect::Send, format!("{keys} outside a text field can be one of {app}'s own shortcuts.")),
    };
    // The app's own menu names the command: its words only raise, and the owner reads them.
    Ok(match menu {
        Some(m) => {
            let raised =
                chausar_intent::words(&m.path, false).filter(|(e, _)| *e >= base.0 && *e > Effect::Act);
            let (e, why) = raised.unwrap_or(base);
            (e, format!("In {app}, {keys} is \"{}\". {why}", m.path))
        }
        None => base,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn node(role: &str, title: &str) -> Node {
        Node {
            r#ref: "a.0".into(),
            role: role.into(),
            subrole: None,
            title: (!title.is_empty()).then(|| title.into()),
            value: None,
            description: None,
            frame: None,
            enabled: Some(true),
            depth: 0,
        }
    }
    fn e(k: &str, focus: Option<&Node>) -> Result<Effect> {
        judge_key(&parse(k)?, focus, Some(&Clip::Text("plain".into())), None, "Mail").map(|x| x.0)
    }
    #[test]
    fn never_for_anybody() {
        for k in [
            "ctrl+cmd+q",
            "cmd+ctrl+q",
            "cmd+shift+q",
            "cmd+alt+escape",
            "cmd+space",
            "cmd+tab",
            "cmd+shift+3",
            "cmd+shift+ctrl+4",
            "ctrl+left",
            "cmd+alt+d",
            "ctrl+f2",
            "cmd+option+h",
        ] {
            let err = e(k, Some(&node("AXTextArea", "Message"))).unwrap_err();
            assert_eq!(err.code, Code::Denied, "{k}");
        }
    }
    #[test]
    fn keys_that_do_things_ask() {
        let msg = node("AXTextArea", "Message");
        let send = node("AXButton", "Send");
        let row = node("AXRow", "");
        assert_eq!(e("space", Some(&send)).unwrap(), Effect::Send, "Space on a focused Send button");
        assert_eq!(e("return", Some(&send)).unwrap(), Effect::Send);
        assert_eq!(e("cmd+shift+d", Some(&msg)).unwrap(), Effect::Send);
        assert_eq!(e("cmd+delete", Some(&row)).unwrap(), Effect::Delete, "Finder: move to the trash");
        assert_eq!(e("delete", None).unwrap(), Effect::Delete);
        assert_eq!(e("cmd+q", Some(&msg)).unwrap(), Effect::Send);
        assert_eq!(e("cmd+s", Some(&msg)).unwrap(), Effect::Send);
        assert_eq!(e("cmd+v", Some(&row)).unwrap(), Effect::Send, "paste outside a field");
        assert_eq!(e("cmd+x", Some(&row)).unwrap(), Effect::Send);
        assert_eq!(e("d", Some(&row)).unwrap(), Effect::Send, "a letter can be a shortcut");
        assert_eq!(e("f5", None).unwrap(), Effect::Send);
        assert_eq!(e("cmd+return", Some(&msg)).unwrap(), Effect::Send);
        assert_eq!(e("cmd+down", Some(&row)).unwrap(), Effect::Send, "opens the item in Finder");
        // Paste that carries a line break into a message box.
        let c = parse("cmd+v").unwrap();
        let (eff, why) =
            judge_key(&c, Some(&msg), Some(&Clip::Text("hi\nthere".into())), None, "Mail").unwrap();
        assert_eq!(eff, Effect::Send, "{why}");
        assert!(why.contains("line break"));
        let (eff, _) = judge_key(&c, Some(&msg), Some(&Clip::Unreadable), None, "Mail").unwrap();
        assert_eq!(eff, Effect::Send);
    }
    #[test]
    fn moving_and_editing_in_a_field_is_using_the_app() {
        let msg = node("AXTextArea", "Message");
        for k in [
            "left",
            "shift+right",
            "alt+left",
            "tab",
            "shift+tab",
            "escape",
            "home",
            "end",
            "pagedown",
            "a",
            "shift+a",
            "1",
            "delete",
            "alt+delete",
            "cmd+delete",
            "cmd+a",
            "cmd+c",
            "cmd+v",
            "cmd+x",
            "cmd+z",
            "cmd+shift+z",
            "cmd+f",
            "cmd+left",
            "space",
        ] {
            assert_eq!(e(k, Some(&msg)).unwrap(), Effect::Act, "{k}");
        }
        assert_eq!(e("down", Some(&node("AXRow", ""))).unwrap(), Effect::Act, "arrows in a list");
        assert_eq!(e("ctrl+tab", None).unwrap(), Effect::Act);
    }
    #[test]
    fn the_menu_only_raises_and_is_named() {
        let msg = node("AXTextArea", "Message");
        let c = parse("cmd+shift+d").unwrap();
        let m = MenuSays { path: "Message > Send".into() };
        let (eff, why) = judge_key(&c, Some(&msg), None, Some(&m), "Mail").unwrap();
        assert_eq!(eff, Effect::Send);
        assert!(why.contains("Message > Send") && why.contains("Command+Shift+D"), "{why}");
        let m = MenuSays { path: "Edit > Copy".into() };
        let c = parse("cmd+k").unwrap();
        assert_eq!(
            judge_key(&c, Some(&msg), None, Some(&m), "Mail").unwrap().0,
            Effect::Send,
            "a kind name never lowers"
        );
        let m = MenuSays { path: "Store > Buy now".into() };
        let c = parse("cmd+c").unwrap();
        assert_eq!(
            judge_key(&c, Some(&msg), None, Some(&m), "Shop").unwrap().0,
            Effect::Spend,
            "words raise a harmless chord"
        );
        let m = MenuSays { path: "Edit > Copy".into() };
        let c = parse("ctrl+cmd+q").unwrap();
        assert!(
            judge_key(&c, None, None, Some(&m), "Mail").is_err(),
            "a kind name never allows a refused chord"
        );
    }
    #[test]
    fn secrets_are_the_owners() {
        let mut pw = node("AXTextField", "");
        pw.subrole = Some("AXSecureTextField".into());
        assert_eq!(e("a", Some(&pw)).unwrap_err().code, Code::Denied);
        assert_eq!(e("cmd+v", Some(&pw)).unwrap_err().code, Code::Denied);
        assert_eq!(e("tab", Some(&pw)).unwrap(), Effect::Act, "moving away is fine");
        assert!(secret(&node("AXTextField", "Enter OTP")));
        assert!(!secret(&node("AXTextField", "Pincode area")), "pin code is an address word only as \"pin\"");
        assert!(has_card_number("pay with 4111 1111 1111 1111 now"));
        assert!(!has_card_number("order 1234567890123"));
        assert!(!has_card_number("call 9876543210"));
    }
    #[test]
    fn words_people_know() {
        assert_eq!(spoken(&parse("cmd+shift+d").unwrap()), "Command+Shift+D");
        assert_eq!(spoken(&parse("ctrl+alt+delete").unwrap()), "Option+Control+Delete");
        assert_eq!(spoken(&parse("Return").unwrap()), "Return");
    }
}
