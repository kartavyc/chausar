//! What pressing, clicking or a key would do in an app, judged like the browser's controls: `Act`
//! only when the control's kind shows it is harmless (a link, a tab, an expander, a menu opener,
//! choosing a field or a row, a search field). Anything else is `Send`, and so is anything that
//! cannot be found or read. Enter in a field is `Send` unless it is a search field; a field is
//! named by its title or description, never by what was typed into it. Words only raise.

use crate::platform::Node;
use chausar_kernel::Effect;

pub const UNKNOWN: &str = "Chausar cannot tell what this button does.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    /// A press or a click on a control.
    Press,
    /// Enter, or a line break typed, in the control that has the keyboard.
    Enter,
}

/// The control's own name: its title or description. Never its value.
pub fn label(n: &Node) -> String {
    n.title
        .clone()
        .or_else(|| n.description.clone())
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A control text is typed into.
pub fn editable(n: &Node) -> bool {
    matches!(
        n.role.as_str(),
        "AXTextField" | "AXTextArea" | "AXComboBox" | "AXSearchField" | "AXSecureTextField"
    )
}
fn search(n: &Node) -> bool {
    n.role == "AXSearchField" || n.subrole.as_deref() == Some("AXSearchField")
}

pub fn judge(g: Gesture, n: Option<&Node>) -> (Effect, String) {
    let Some(n) = n else {
        return (
            Effect::Send,
            "Nothing could be found there to look at, so this is treated as sending.".into(),
        );
    };
    let name = label(n);
    let base: (Effect, String) = if g == Gesture::Enter && editable(n) {
        if search(n) {
            (Effect::Act, "a search field".into())
        } else {
            let what = if name.is_empty() { "this field".to_string() } else { format!("\"{name}\"") };
            (Effect::Send, format!("Pressing Enter in {what} can send what was typed."))
        }
    } else {
        match (n.role.as_str(), n.subrole.as_deref()) {
            (r, _) if editable(n) && g == Gesture::Press => (Effect::Act, format!("choosing a field ({r})")),
            ("AXLink", _) => (Effect::Act, "following a link".into()),
            ("AXTab", _) | (_, Some("AXTabButton")) => (Effect::Act, "switching tabs".into()),
            ("AXDisclosureTriangle", _) => (Effect::Act, "opening or closing part of the window".into()),
            ("AXPopUpButton" | "AXMenuButton" | "AXMenuBarItem", _) => (Effect::Act, "opening a menu".into()),
            ("AXRow" | "AXCell" | "AXOutline" | "AXList", _) => {
                (Effect::Act, "choosing an item in a list".into())
            }
            ("AXScrollBar" | "AXScrollArea", _) => (Effect::Act, "scrolling".into()),
            _ => (Effect::Send, UNKNOWN.into()),
        }
    };
    match chausar_intent::words(&name, n.role == "AXLink") {
        Some((e, why)) if e >= base.0 && e > Effect::Act => (e, why),
        _ => base,
    }
}

/// What a form holds besides the control that is pressed: the fields (text, choices, ticks) in the
/// nearest enclosing part of the window that has any, found from the tree's depths. A press sends
/// all of them, so a yes to it is a yes to what they say. With no enclosing part the whole window
/// counts.
pub fn form_of<'a>(tree: &'a [Node], r: &str) -> Vec<&'a Node> {
    let Some(at) = tree.iter().position(|n| n.r#ref == r) else { return vec![] };
    let fields = |lo: usize, hi: usize| -> Vec<&Node> {
        tree[lo..hi]
            .iter()
            .enumerate()
            .filter(|(i, n)| lo + i != at && holds_input(n))
            .map(|(_, n)| n)
            .collect()
    };
    let mut depth = tree[at].depth;
    let mut from = at;
    while depth > 0 {
        // The nearest earlier control that is shallower contains this one.
        let Some(up) = tree[..from].iter().rposition(|n| n.depth < depth) else { break };
        let end =
            tree[up + 1..].iter().position(|n| n.depth <= tree[up].depth).map_or(tree.len(), |e| up + 1 + e);
        let found = fields(up + 1, end);
        if !found.is_empty() || matches!(tree[up].role.as_str(), "AXWindow" | "AXSheet" | "AXWebArea") {
            return found;
        }
        (depth, from) = (tree[up].depth, up);
    }
    fields(0, tree.len())
}

fn holds_input(n: &Node) -> bool {
    editable(n)
        || matches!(
            n.role.as_str(),
            "AXCheckBox" | "AXRadioButton" | "AXPopUpButton" | "AXSlider" | "AXSwitch" | "AXDateField"
        )
}

/// Whether typed text holds a line break, which in most apps presses Enter.
pub fn has_break(text: &str) -> bool {
    text.contains(['\n', '\r'])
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
            value: Some("search for nothing".into()),
            description: None,
            frame: None,
            enabled: Some(true),
            depth: 0,
        }
    }
    #[test]
    fn a_form_is_what_the_press_would_send() {
        let at = |r: &str, role: &str, depth: usize, value: &str| Node {
            r#ref: r.into(),
            depth,
            value: Some(value.into()),
            ..node(role, "")
        };
        let tree = vec![
            at("w", "AXWindow", 0, ""),
            at("w.0", "AXGroup", 1, ""),
            at("w.0.0", "AXTextField", 2, "asha"),
            at("w.0.1", "AXButton", 2, ""),
            at("w.1", "AXGroup", 1, ""),
            at("w.1.0", "AXTextField", 2, "elsewhere"),
            at("w.1.1", "AXButton", 2, ""),
        ];
        let of = |r: &str| form_of(&tree, r).iter().map(|n| n.r#ref.clone()).collect::<Vec<_>>();
        assert_eq!(of("w.0.1"), ["w.0.0"], "only its own group's fields");
        assert_eq!(of("w.1.1"), ["w.1.0"]);
        assert!(of("nowhere").is_empty());
        // A group with no fields of its own reaches up to the window.
        let tree2 = vec![
            at("w", "AXWindow", 0, ""),
            at("w.0", "AXTextField", 1, "x"),
            at("w.1", "AXGroup", 1, ""),
            at("w.1.0", "AXButton", 2, ""),
        ];
        assert_eq!(form_of(&tree2, "w.1.0").len(), 1);
    }
    fn e(g: Gesture, n: &Node) -> Effect {
        judge(g, Some(n)).0
    }
    #[test]
    fn unclear_is_sending() {
        assert_eq!(judge(Gesture::Press, None).0, Effect::Send, "a click where nothing can be read");
        assert_eq!(e(Gesture::Press, &node("AXButton", "")), Effect::Send, "an icon-only button");
        assert_eq!(e(Gesture::Press, &node("AXButton", "भुगतान करें")), Effect::Spend);
        assert_eq!(e(Gesture::Press, &node("AXButton", "Enviar")), Effect::Send);
        assert_eq!(e(Gesture::Press, &node("AXButton", "Show more")), Effect::Send);
        assert_eq!(e(Gesture::Press, &node("AXCheckBox", "Notifications")), Effect::Send);
        // Enter in a text area, judged by its name and not by the "search" typed into it.
        assert_eq!(e(Gesture::Enter, &node("AXTextArea", "Message")), Effect::Send);
        assert_eq!(e(Gesture::Enter, &node("AXTextField", "")), Effect::Send);
    }
    #[test]
    fn structure_shows_what_is_harmless() {
        assert_eq!(e(Gesture::Press, &node("AXLink", "Pricing")), Effect::Act);
        assert_eq!(e(Gesture::Press, &node("AXLink", "Unsubscribe")), Effect::Send);
        assert_eq!(e(Gesture::Press, &node("AXTab", "General")), Effect::Act);
        assert_eq!(e(Gesture::Press, &node("AXPopUpButton", "")), Effect::Act);
        assert_eq!(e(Gesture::Press, &node("AXRow", "")), Effect::Act);
        assert_eq!(e(Gesture::Press, &node("AXTextArea", "Message")), Effect::Act, "clicking into a field");
        let mut s = node("AXTextField", "Search");
        s.subrole = Some("AXSearchField".into());
        assert_eq!(e(Gesture::Enter, &s), Effect::Act);
        assert!(has_break("a\nb") && has_break("a\r") && !has_break("ab"));
    }
}
