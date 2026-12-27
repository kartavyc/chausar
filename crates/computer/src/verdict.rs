//! What an action in an app would do, judged from what the app itself says before anything is
//! pressed: the control, the field with the keyboard, the keys and what the app's own menu calls
//! them, a menu command by its name. `Err` for what is never done, or only the owner does.

use crate::ops::{ActIn, Native, blocking};
use crate::platform::{App, MenuCmd, Node};
use crate::{judge, keys};
use chausar_kernel::{Code, Effect, Error, Result};
use std::sync::Arc;

/// What doing it would mean, and why: `Err` for what is never done, or only the owner does.
pub(crate) async fn judged(
    n: &Arc<Native>,
    i: &ActIn,
    kind: &str,
    node: Option<&Node>,
    app: &App,
) -> Result<(Effect, String)> {
    Ok(match kind {
        "click" if i.right => (Effect::Act, "opening a menu".into()),
        "click" if i.double => {
            // A double click opens what is under it: a file, a script, another app.
            match node {
                Some(f) if judge::editable(f) => (Effect::Act, "choosing a word in a field".into()),
                _ => {
                    let (e, why) = judge::judge(judge::Gesture::Press, node);
                    if e >= Effect::Send {
                        (e, why)
                    } else {
                        (
                            Effect::Send,
                            "A double click opens what is under it, which can start another program.".into(),
                        )
                    }
                }
            }
        }
        "press" | "click" => judge::judge(judge::Gesture::Press, node),
        "set_value" => {
            let f = node.ok_or_else(|| {
                Error::new(Code::NotFound, "That control is no longer there.")
                    .recovery("Read the app's controls again.")
            })?;
            if keys::secret(f) {
                return Err(keys::only_the_owner());
            }
            if !judge::editable(f) {
                return Err(Error::invalid("Only text fields are filled in this way.")
                    .recovery("Use computer.press or computer.click for other controls."));
            }
            if keys::has_card_number(i.text.as_deref().unwrap_or("")) {
                return Err(keys::only_the_owner());
            }
            (Effect::Act, "filling in a field".into())
        }
        "type" => {
            let text = i.text.as_deref().unwrap_or("");
            typed(text)?;
            if keys::has_card_number(text) {
                return Err(keys::only_the_owner());
            }
            let n2 = n.clone();
            if blocking(move || n2.0.shortcut_held()).await.unwrap_or(true) {
                return Err(Error::new(
                    Code::NotAllowedNow,
                    "Text is not typed while Command or Control is held down.",
                )
                .recovery("Wait until the owner lets go of the keys, then try again."));
            }
            match node {
                Some(f) if keys::secret(f) => return Err(keys::only_the_owner()),
                Some(f) if judge::editable(f) => {
                    if judge::has_break(text) {
                        judge::judge(judge::Gesture::Enter, Some(f))
                    } else {
                        (Effect::Act, "typing into a field".into())
                    }
                }
                _ => (
                    Effect::Send,
                    format!(
                        "No text field has the keyboard in {}, so typed letters can work its shortcuts.",
                        app.name
                    ),
                ),
            }
        }
        "key" => {
            let c = keys::parse(i.key.as_deref().ok_or_else(|| Error::invalid("Say which key."))?)?;
            let paste = c.key == "v" && c.mods.contains(&keys::Mod::Cmd);
            let (n2, pid) = (n.clone(), i.pid);
            let (clip, menus) = blocking(move || {
                let clip = paste.then(|| match n2.0.clipboard_text() {
                    Ok(t) => keys::Clip::Text(t.unwrap_or_default()),
                    Err(_) => keys::Clip::Unreadable,
                });
                Ok((clip, n2.0.menus(pid).unwrap_or_default()))
            })
            .await?;
            let menu = menu_for(&menus, &c).map(|m| keys::MenuSays { path: m.path.join(" > ") });
            keys::judge_key(&c, node, clip.as_ref(), menu.as_ref(), &app.name)?
        }
        "menu" => {
            let path = menu_path(i)?;
            let (n2, pid) = (n.clone(), i.pid);
            let menus = blocking(move || n2.0.menus(pid)).await?;
            let m = menus.iter().find(|m| m.path == path).ok_or_else(|| {
                Error::new(Code::NotFound, format!("That command is not in the menus of {}.", app.name))
                    .recovery("Read the app's menus again with computer.menus.")
            })?;
            menu_judge(m)?
        }
        _ => (Effect::Act, "using the app".into()),
    })
}

/// Typed text is letters and line breaks: no control characters, and no Tab, which would move to
/// another control in the middle of the text and type the rest there.
fn typed(text: &str) -> Result<()> {
    if text.contains('\t') {
        return Err(Error::invalid("Type into one field at a time.")
            .recovery("Press Tab with computer.key between fields."));
    }
    if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r')) {
        return Err(Error::invalid("The text holds control characters, which are keys rather than letters.")
            .recovery("Type the letters, and press keys with computer.key."));
    }
    Ok(())
}

/// The menu command with exactly these keys, as the app itself names it.
pub(crate) fn menu_for<'a>(menus: &'a [MenuCmd], c: &keys::Chord) -> Option<&'a MenuCmd> {
    menus.iter().find(|m| m.keys.as_deref().and_then(|k| keys::parse(k).ok()).as_ref() == Some(c))
}

pub(crate) fn menu_path(i: &ActIn) -> Result<Vec<String>> {
    let p = i
        .path
        .as_deref()
        .ok_or_else(|| Error::invalid("Say which menu command, as \"File > Export as PDF\"."))?;
    let parts: Vec<String> = p
        .split('>')
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() < 2 {
        return Err(Error::invalid("Say which menu command, as \"File > Export as PDF\"."));
    }
    Ok(parts)
}

/// A menu command, judged by its name and its keys. Harmless by the keys on our own list, or by
/// what menus that only show things are for; otherwise sending. Its words only raise. The Apple
/// menu, and anything with keys that are never pressed, is the owner's.
pub(crate) fn menu_judge(m: &MenuCmd) -> Result<(Effect, String)> {
    let name = m.path.join(" > ");
    if m.path.first().is_some_and(|t| t == "Apple" || t.is_empty()) {
        return Err(Error::new(
            Code::Denied,
            "The Apple menu works the whole computer. Chausar never uses it.",
        )
        .recovery("Ask the owner to do it."));
    }
    let chord = m.keys.as_deref().and_then(|k| keys::parse(k).ok());
    if let Some(e) = chord.as_ref().and_then(keys::never) {
        return Err(e);
    }
    if !m.enabled {
        return Err(Error::new(Code::NotAllowedNow, format!("\"{name}\" cannot be chosen now.")));
    }
    let leaf = m.path.last().cloned().unwrap_or_default();
    let base = if chord.as_ref().is_some_and(keys::harmless) {
        (Effect::Act, format!("\"{name}\" does the same harmless thing in every app"))
    } else if matches!(m.path[0].as_str(), "View" | "Window" | "Help") {
        (Effect::Act, format!("\"{name}\" changes what is shown"))
    } else if leaf.ends_with('…') || leaf.ends_with("...") {
        (Effect::Act, format!("\"{name}\" opens a window that asks for more"))
    } else {
        (Effect::Send, format!("Chausar cannot tell what \"{name}\" does."))
    };
    Ok(match chausar_intent::words(&leaf, false) {
        Some((e, why)) if e >= base.0 && e > Effect::Act => (e, why),
        _ => base,
    })
}
