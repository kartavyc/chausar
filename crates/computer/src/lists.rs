//! The right control. A ref is a path of child positions (`a.0.3`): when the window changes between
//! reading and pressing, the same path can name another control. So what was listed is remembered
//! (role, name, frame, which app), read again right before acting, and the action is refused when
//! it differs. A few recent lists are kept, so a ref from the list the agent just read still
//! resolves. A process id that now belongs to another app is refused.
//!
//! Follows freefall's `ElementTable.swift` (`ElementSnapshot`, `ElementCheck.changed`,
//! `ElementTableStore`; MIT, Copyright (c) 2026 Freefall contributors, see THIRD_PARTY.md).

use crate::judge;
use crate::platform::{App, Node};
use chausar_kernel::{Code, Error, Result};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

/// How many lists are kept for one app in one workspace, and over all of them.
pub const KEPT: usize = 8;
const KEPT_ALL: usize = 64;
/// Frames may differ by this much (points) from rounding alone.
pub const TOLERANCE: f64 = 1.0;

/// What is remembered of one listed control. Never its value: typing into a field does not make it
/// another field.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub role: String,
    pub name: String,
    pub frame: Option<[f64; 4]>,
}

impl Seen {
    pub fn of(n: &Node) -> Seen {
        Seen { role: n.role.clone(), name: judge::label(n), frame: n.frame }
    }
}

/// Which app a process was: a process id can be reused by another app.
#[derive(Debug, Clone, PartialEq)]
pub struct Who {
    pub name: String,
    pub bundle_id: Option<String>,
    pub path: Option<String>,
}

impl Who {
    pub fn of(a: &App) -> Who {
        Who { name: a.name.clone(), bundle_id: a.bundle_id.clone(), path: a.path.clone() }
    }
}

struct List {
    id: u64,
    ws: String,
    pid: i32,
    who: Who,
    seen: BTreeMap<String, Seen>,
}

/// The recent lists.
#[derive(Default)]
pub struct Lists(Mutex<(u64, VecDeque<List>)>);

impl Lists {
    /// Remember a list; returns its id, as `l7`.
    pub fn add(&self, ws: &str, app: &App, nodes: &[Node]) -> String {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.0 += 1;
        let id = g.0;
        let seen = nodes.iter().map(|n| (n.r#ref.clone(), Seen::of(n))).collect();
        g.1.push_back(List { id, ws: ws.into(), pid: app.pid, who: Who::of(app), seen });
        let mine = |l: &List| l.ws == ws && l.pid == app.pid;
        while g.1.iter().filter(|l| mine(l)).count() > KEPT {
            let at = g.1.iter().position(mine).unwrap_or(0);
            g.1.remove(at);
        }
        while g.1.len() > KEPT_ALL {
            g.1.pop_front();
        }
        format!("l{id}")
    }

    /// What the newest list of this app said about this ref, and which app it was.
    pub fn find(&self, ws: &str, pid: i32, r: &str) -> Option<(Who, Seen)> {
        let g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.1.iter()
            .rev()
            .filter(|l| l.ws == ws && l.pid == pid)
            .find_map(|l| l.seen.get(r).map(|s| (l.who.clone(), s.clone())))
    }

    /// Forget every list of a process, as when it turned out to be another app.
    pub fn forget(&self, pid: i32) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.1.retain(|l| l.pid != pid);
    }

    pub(crate) fn clear(&self) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).1.clear();
    }

    pub(crate) fn observed(&self, ws: &str, pid: Option<i32>, key: Option<&str>) -> bool {
        let g = self.0.lock().unwrap_or_else(|p| p.into_inner());
        g.1.iter().any(|l| {
            l.ws == ws
                && !l.seen.is_empty()
                && pid.is_none_or(|p| p == l.pid)
                && key.is_none_or(|k| {
                    k == l.who.bundle_id.as_deref().or(l.who.path.as_deref()).unwrap_or(&l.who.name)
                })
        })
    }

    pub fn ids(&self) -> Vec<u64> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).1.iter().map(|l| l.id).collect()
    }
}

/// `None` when `now` is still the control that was listed; otherwise what differs, in words.
pub fn changed(then: &Seen, now: Option<&Node>) -> Option<&'static str> {
    let Some(now) = now else { return Some("it is gone") };
    if now.role != then.role {
        return Some("it is another kind of control");
    }
    if judge::label(now) != then.name {
        return Some("its name changed");
    }
    match (then.frame, now.frame) {
        (Some(a), Some(b)) if a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() <= TOLERANCE) => None,
        (None, None) => None,
        _ => Some("it moved"),
    }
}

/// The refusal when the app or the control is not what was read.
pub fn moved(what: &str) -> Error {
    Error::new(Code::Conflict, format!("The control is not what was read: {what}. Nothing was done."))
        .recovery("Read the app's controls again with computer.tree, then act on what it shows now.")
}

pub fn unread() -> Error {
    Error::new(Code::Conflict, "That ref is not in a recent list of this app's controls.")
        .recovery("Read the app's controls with computer.tree first, then use a ref from that list.")
}

pub fn other_app() -> Error {
    Error::new(Code::Conflict, "That process now belongs to another app. Nothing was done.")
        .recovery("List the apps again with computer.apps, then read the app's controls.")
}

/// Whether the listed ref still names the same control in the same app, read now.
pub fn check(lists: &Lists, ws: &str, app: &App, r: &str, now: Option<&Node>) -> Result<()> {
    let (who, seen) = lists.find(ws, app.pid, r).ok_or_else(unread)?;
    if who != Who::of(app) {
        lists.forget(app.pid);
        return Err(other_app());
    }
    match changed(&seen, now) {
        Some(what) => Err(moved(what)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn n(r: &str, role: &str, title: &str, frame: [f64; 4]) -> Node {
        Node {
            r#ref: r.into(),
            role: role.into(),
            subrole: None,
            title: Some(title.into()),
            value: Some("typed".into()),
            description: None,
            frame: Some(frame),
            enabled: Some(true),
            depth: 1,
        }
    }
    #[test]
    fn what_counts_as_the_same_control() {
        let a = n("a.1", "AXButton", "Save", [10.0, 10.0, 50.0, 20.0]);
        let s = Seen::of(&a);
        assert_eq!(changed(&s, Some(&a)), None);
        let mut typed = a.clone();
        typed.value = Some("other".into());
        typed.frame = Some([10.6, 10.0, 50.0, 20.0]);
        assert_eq!(changed(&s, Some(&typed)), None, "a value and rounding are not a change");
        assert!(changed(&s, Some(&n("a.1", "AXButton", "Delete", [10.0, 10.0, 50.0, 20.0]))).is_some());
        assert!(changed(&s, Some(&n("a.1", "AXCheckBox", "Save", [10.0, 10.0, 50.0, 20.0]))).is_some());
        assert!(changed(&s, Some(&n("a.1", "AXButton", "Save", [10.0, 40.0, 50.0, 20.0]))).is_some());
        assert!(changed(&s, None).is_some());
    }
    #[test]
    fn a_few_lists_are_kept() {
        let l = Lists::default();
        let app = App { pid: 7, name: "Notes".into(), bundle_id: Some("x.notes".into()), path: None };
        let first = l.add("ws", &app, &[n("a.1", "AXButton", "Save", [0.0; 4])]);
        assert_eq!(first, "l1");
        for _ in 0..KEPT - 1 {
            l.add("ws", &app, &[]);
        }
        assert!(l.find("ws", 7, "a.1").is_some(), "still kept");
        assert!(l.find("other", 7, "a.1").is_none(), "only in its own workspace");
        l.add("ws", &app, &[]);
        assert!(l.find("ws", 7, "a.1").is_none(), "the oldest went");
    }
}
