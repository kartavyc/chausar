//! Lists an agent can use. The whole tree in tree order is long and mostly empty boxes, and a cap cut
//! it anywhere, often before the dialog that was just opened. So: what lies in an open menu, sheet,
//! dialog or popover first (it is on top, and a cap never cuts it for controls behind it), then
//! enabled controls, then disabled ones, then text, each in reading order; capped, saying how many
//! were left out. One part of the window, or the controls whose name holds a word, can be asked for.
//!
//! The order follows freefall's `ElementOrdering.numbered` in `ElementTable.swift` and the roles its
//! `elements.py` counts as controls (MIT, Copyright (c) 2026 Freefall contributors, see
//! THIRD_PARTY.md).

use crate::judge;
use crate::keys;
use crate::platform::Node;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const DEFAULT_MAX: usize = 150;
const VALUE_MAX: usize = 80;

/// Roles a person presses, chooses or types into.
const CONTROLS: &[&str] = &[
    "AXButton",
    "AXCheckBox",
    "AXRadioButton",
    "AXMenuItem",
    "AXMenuButton",
    "AXMenuBarItem",
    "AXPopUpButton",
    "AXLink",
    "AXDisclosureTriangle",
    "AXTab",
    "AXTextField",
    "AXTextArea",
    "AXSecureTextField",
    "AXSearchField",
    "AXComboBox",
    "AXCell",
    "AXRow",
    "AXSlider",
    "AXIncrementor",
    "AXColorWell",
    "AXSegmentedControl",
    "AXSwitch",
    "AXDateField",
];
/// Roles that only show words.
// Windows UI Automation supplies ControlType.Text. Keep it read-only so
// a fresh tree can show actual text without classifying any input controls.
const TEXT: &[&str] = &["AXStaticText", "AXHeading", "AXImage", "AXValueIndicator", "ControlType.Text"];

/// One line of the list.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Item {
    #[serde(rename = "ref")]
    pub r#ref: String,
    /// The kind of control, without the `AX`: `Button`, `TextField`.
    pub role: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// What it holds or says, shortened. Never what a password field holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Only said when it cannot be used now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// x, y, width, height in whole screen points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<[i64; 4]>,
    /// The open menu, sheet, dialog or popover it lies in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_top: Option<String>,
}

/// What part of the list is asked for.
#[derive(Debug, Clone, Default)]
pub struct Want {
    /// Only this control and what lies inside it.
    pub part: Option<String>,
    /// Only controls whose name or text holds this, in any case.
    pub find: Option<String>,
    pub max: usize,
}

fn layer(n: &Node) -> Option<&'static str> {
    match (n.role.as_str(), n.subrole.as_deref()) {
        ("AXMenu", _) => Some("menu"),
        ("AXSheet", _) => Some("sheet"),
        ("AXPopover", _) => Some("popover"),
        (_, Some("AXDialog" | "AXSystemDialog" | "AXFloatingWindow")) => Some("dialog"),
        _ => None,
    }
}

fn short(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= VALUE_MAX {
        s
    } else {
        format!("{}…", s.chars().take(VALUE_MAX).collect::<String>())
    }
}

/// The list as an agent reads it, and how many controls were left out by the cap.
pub fn list(tree: &[Node], want: &Want) -> (Vec<Item>, usize) {
    // The open layer each node lies in, from the nearest enclosing menu, sheet, dialog or popover.
    let mut stack: Vec<(usize, Option<&'static str>)> = vec![];
    let mut items: Vec<(u8, i64, i64, usize, Item)> = vec![];
    let find = want.find.as_deref().map(str::to_lowercase).filter(|f| !f.is_empty());
    for (i, n) in tree.iter().enumerate() {
        while stack.last().is_some_and(|(d, _)| *d >= n.depth) {
            stack.pop();
        }
        let inherited = stack.last().and_then(|(_, l)| *l);
        let on_top = layer(n).or(inherited);
        stack.push((n.depth, on_top));
        if let Some(p) = &want.part
            && !(n.r#ref == *p || n.r#ref.starts_with(&format!("{p}.")))
        {
            continue;
        }
        let control = CONTROLS.contains(&n.role.as_str());
        let name = judge::label(n);
        let secret = keys::secret(n);
        let value =
            if secret { None } else { n.value.as_deref().filter(|v| !v.trim().is_empty()).map(short) };
        let text = TEXT.contains(&n.role.as_str()) && (!name.is_empty() || value.is_some());
        if !control && !text {
            continue;
        }
        if let Some(f) = &find
            && !(name.to_lowercase().contains(f)
                || value.as_deref().is_some_and(|v| v.to_lowercase().contains(f)))
        {
            continue;
        }
        let disabled = n.enabled == Some(false);
        let group = if control { u8::from(disabled) } else { 2 } + if on_top.is_some() { 0 } else { 3 };
        let frame = n
            .frame
            .map(|[x, y, w, h]| [x.round() as i64, y.round() as i64, w.round() as i64, h.round() as i64]);
        let (y, x) = frame.map_or((i64::MAX, i64::MAX), |f| (f[1] / 8, f[0]));
        items.push((
            group,
            y,
            x,
            i,
            Item {
                r#ref: n.r#ref.clone(),
                role: n.role.trim_start_matches("AX").to_string(),
                name,
                value: if secret { Some("(a password field: not read)".into()) } else { value },
                enabled: disabled.then_some(false),
                frame,
                on_top: on_top.map(str::to_string),
            },
        ));
    }
    items.sort_by_key(|(g, y, x, i, _)| (*g, *y, *x, *i));
    let total = items.len();
    let max = if want.max == 0 { DEFAULT_MAX } else { want.max };
    let out: Vec<Item> = items.into_iter().take(max).map(|t| t.4).collect();
    let left = total - out.len();
    (out, left)
}

/// Whether the app showed nothing of its window: no control and no text at all.
pub fn shows_nothing(tree: &[Node]) -> bool {
    !tree.iter().any(|n| CONTROLS.contains(&n.role.as_str()) || TEXT.contains(&n.role.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn n(r: &str, role: &str, title: &str, y: f64) -> Node {
        Node {
            r#ref: r.into(),
            role: role.into(),
            subrole: None,
            title: (!title.is_empty()).then(|| title.into()),
            value: None,
            description: None,
            frame: Some([10.0, y, 80.0, 20.0]),
            enabled: Some(true),
            depth: r.matches('.').count(),
        }
    }

    /// A mail window of 600 nodes: groups, a long message list, a toolbar, and a sheet just opened.
    fn big() -> Vec<Node> {
        let mut t = vec![n("a", "AXApplication", "Mail", 0.0), n("a.0", "AXWindow", "Inbox", 0.0)];
        for i in 0..8 {
            t.push(n(&format!("a.0.0.{i}"), "AXButton", &format!("Tool {i}"), 20.0));
        }
        for i in 0..140 {
            let r = format!("a.0.1.{i}");
            t.push(n(&r, "AXGroup", "", 100.0 + i as f64 * 20.0));
            t.push(n(&format!("{r}.0"), "AXRow", "", 100.0 + i as f64 * 20.0));
            let mut s = n(&format!("{r}.0.0"), "AXStaticText", "", 100.0 + i as f64 * 20.0);
            s.value = Some(format!("Message {i} from someone about something rather long to read in full"));
            t.push(s);
            t.push(n(&format!("{r}.0.1"), "AXImage", "", 100.0 + i as f64 * 20.0));
        }
        let mut sheet = n("a.0.2", "AXSheet", "", 300.0);
        sheet.depth = 2;
        t.push(sheet);
        t.push(n("a.0.2.0", "AXStaticText", "Delete 3 messages?", 310.0));
        t.push(n("a.0.2.1", "AXButton", "Cancel", 340.0));
        t.push(n("a.0.2.2", "AXButton", "Delete", 340.0));
        t
    }

    #[test]
    fn what_is_on_top_comes_first_and_the_cap_says_what_it_left_out() {
        let t = big();
        let (items, left) = list(&t, &Want { max: 20, ..Default::default() });
        assert!(items[..3].iter().all(|i| i.on_top.as_deref() == Some("sheet")), "{items:?}");
        assert_eq!(items[0].name, "Cancel", "in the sheet, its controls first, then its text");
        assert_eq!(items[2].name, "Delete 3 messages?");
        assert_eq!(items[3].name, "Tool 0", "then enabled controls in reading order");
        assert_eq!(items.len(), 20);
        assert!(left > 100, "{left}");
        // Asked for one part, or by a word.
        let (part, _) = list(&t, &Want { part: Some("a.0.2".into()), max: 50, ..Default::default() });
        assert_eq!(part.len(), 3);
        let (found, _) = list(&t, &Want { find: Some("delete".into()), max: 50, ..Default::default() });
        assert_eq!(found.iter().map(|i| i.r#ref.as_str()).collect::<Vec<_>>(), ["a.0.2.2", "a.0.2.0"]);
    }

    #[test]
    fn a_password_is_never_in_the_list() {
        let mut pw = n("a.1", "AXTextField", "Password", 10.0);
        pw.subrole = Some("AXSecureTextField".into());
        pw.value = Some("hunter2".into());
        let (items, _) = list(&[pw], &Want::default());
        assert!(!serde_json::to_string(&items).unwrap().contains("hunter2"));
    }

    #[test]
    fn size_for_an_agent_before_and_after() {
        let t = big();
        let before = serde_json::to_string(&t.iter().take(400).collect::<Vec<_>>()).unwrap().len();
        let (items, left) = list(&t, &Want::default());
        let after =
            serde_json::to_string(&serde_json::json!({"items": items, "left_out": left})).unwrap().len();
        eprintln!(
            "SIZE: tree order, first 400 nodes: {before} bytes; new list, first {DEFAULT_MAX}: {after} bytes"
        );
        assert!(after * 2 < before, "{before} -> {after}");
    }

    #[test]
    fn an_app_that_shows_nothing() {
        assert!(shows_nothing(&[
            n("a", "AXApplication", "X", 0.0),
            n("a.0", "AXWindow", "X", 0.0),
            n("a.0.0", "AXGroup", "", 0.0)
        ]));
        assert!(!shows_nothing(&big()));
    }
}
