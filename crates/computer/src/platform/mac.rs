//! macOS: accessibility for reading and pressing controls, Core Graphics events for input,
//! in-memory window capture for pictures, `open` for launching.

use super::sys::{self, Element};
use super::{
    App, Capture, Computer, MARK, MenuCmd, Node, Permissions, Window, ax_guide, no_permission, path_of,
    screen_guide,
};
use chausar_kernel::{Code, Error, Result};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField, ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use std::process::Command;

pub struct Mac;

fn need_control() -> Result<()> {
    if sys::accessibility_trusted() { Ok(()) } else { Err(no_permission("Accessibility", &ax_guide())) }
}
fn source() -> Result<CGEventSource> {
    CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|_| Error::unavailable("Could not create input events."))
}
/// Marks an event as Chausar's own, so the watch on the owner's input passes over it.
fn marked(e: CGEvent) -> CGEvent {
    e.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, MARK);
    e
}

/// Walk to the element a ref names.
fn resolve(pid: i32, r: &str) -> Result<Element> {
    let mut e = Element::application(pid).ok_or_else(|| Error::not_found("app", &pid.to_string()))?;
    for i in path_of(r)? {
        e = e.children().into_iter().nth(i).ok_or_else(|| {
            Error::new(Code::NotFound, "That control is no longer there.")
                .recovery("Read the app's controls again with computer.tree.")
        })?;
    }
    Ok(e)
}

/// Mac virtual key codes for the keys people name.
fn keycode(k: &str) -> Option<u16> {
    Some(match k {
        "return" | "enter" => 36,
        "tab" => 48,
        "space" => 49,
        "delete" | "backspace" => 51,
        "escape" | "esc" => 53,
        "left" => 123,
        "right" => 124,
        "down" => 125,
        "up" => 126,
        "home" => 115,
        "end" => 119,
        "a" => 0,
        "s" => 1,
        "d" => 2,
        "f" => 3,
        "h" => 4,
        "g" => 5,
        "z" => 6,
        "x" => 7,
        "c" => 8,
        "v" => 9,
        "b" => 11,
        "q" => 12,
        "w" => 13,
        "e" => 14,
        "r" => 15,
        "y" => 16,
        "t" => 17,
        "o" => 31,
        "u" => 32,
        "i" => 34,
        "p" => 35,
        "l" => 37,
        "j" => 38,
        "k" => 40,
        "n" => 45,
        "m" => 46,
        "1" => 18,
        "2" => 19,
        "3" => 20,
        "4" => 21,
        "5" => 23,
        "6" => 22,
        "7" => 26,
        "8" => 28,
        "9" => 25,
        "0" => 29,
        "forwarddelete" => 117,
        "pageup" => 116,
        "pagedown" => 121,
        "-" => 27,
        "=" => 24,
        "[" => 33,
        "]" => 30,
        ";" => 41,
        "'" => 39,
        "," => 43,
        "." => 47,
        "/" => 44,
        "`" => 50,
        "\\" => 42,
        "f1" => 122,
        "f2" => 120,
        "f3" => 99,
        "f4" => 118,
        "f5" => 96,
        "f6" => 97,
        "f7" => 98,
        "f8" => 100,
        "f9" => 101,
        "f10" => 109,
        "f11" => 103,
        "f12" => 111,
        _ => return None,
    })
}

fn identify(pid: i32, name: String) -> App {
    let path = app_path(pid);
    let bundle_id = path.as_deref().and_then(bundle_of);
    App { pid, name, bundle_id, path }
}

impl Computer for Mac {
    fn mac_session(&self) -> Option<super::windows::Session> {
        Some(sys::console())
    }
    fn window_reader(&self, window: &Window) -> Option<std::sync::Arc<dyn super::WindowReader>> {
        let interruptions = sys::interruptions();
        let root = reviewed_root(window)?;
        Some(std::sync::Arc::new(ReviewedWindow {
            window: window.clone(),
            interruptions,
            root: std::sync::Mutex::new(sys::WindowPin::new(root)),
        }))
    }

    fn process_start(&self, pid: i32) -> Option<u64> {
        sys::process_start(pid)
    }
    fn targets_keyboard(&self) -> bool {
        true
    }
    fn permissions(&self) -> Permissions {
        let control = sys::accessibility_trusted();
        let screen = sys::screen_capture_allowed();
        let mut guidance = vec![];
        if !control {
            guidance.push(ax_guide());
        }
        if !screen {
            guidance.push(screen_guide());
        }
        Permissions { platform: "macos".into(), verified: false, control, screen, guidance }
    }

    fn apps(&self) -> Result<Vec<App>> {
        // Apps with a window on screen, which is what can be controlled.
        let mut seen = std::collections::BTreeMap::new();
        for (window, _) in sys::windows() {
            if window.layer == 0 && window.pid > 0 {
                seen.entry(window.pid).or_insert(window.app);
            }
        }
        Ok(seen.into_iter().map(|(pid, name)| identify(pid, name)).collect())
    }

    fn open_app(&self, pid: i32) -> Result<Option<App>> {
        Ok(sys::windows()
            .into_iter()
            .find(|(w, _)| w.layer == 0 && w.pid == pid)
            .map(|(w, _)| identify(pid, w.app)))
    }

    fn windows(&self) -> Result<Vec<Window>> {
        Ok(sys::windows().into_iter().map(|(w, _)| w).filter(|w| w.layer == 0).collect())
    }

    fn launch(&self, app: &str) -> Result<Option<i32>> {
        // Only ever an app: a bundle id, or the path of an .app folder. `-g` keeps it behind the
        // owner's work. Nothing after it, so no document or address can ride along.
        let mut cmd = Command::new("open");
        chausar_confine::env::apply(&mut cmd);
        match super::launchable(app)? {
            super::Launch::Bundle(id) => cmd.args(["-g", "-b", &id]),
            super::Launch::Path(p) => cmd.args(["-g", "-a", &p]),
        };
        let ok =
            cmd.status().map_err(|e| Error::unavailable("Could not start the app.").detail(e))?.success();
        if !ok {
            return Err(Error::not_found("app", app));
        }
        Ok(None)
    }

    fn focus(&self, pid: i32) -> Result<()> {
        need_control()?;
        let a = Element::application(pid).ok_or_else(|| Error::not_found("app", &pid.to_string()))?;
        if !a.set_bool("AXFrontmost", true) {
            return Err(Error::unavailable("The app did not come to the front."));
        }
        Ok(())
    }

    fn frontmost(&self) -> Result<Option<i32>> {
        need_control()?;
        let sw =
            Element::system_wide().ok_or_else(|| Error::unavailable("Accessibility is not available."))?;
        Ok(sw.element("AXFocusedApplication").and_then(|e| e.pid()))
    }

    fn tree(&self, pid: i32, max_nodes: usize) -> Result<Vec<Node>> {
        need_control()?;
        let out = read_tree(pid, max_nodes)?;
        // Electron and Chromium apps build their accessibility tree only when asked. Ask, while
        // Chausar uses the app, and put it back when control ends (`put_back`).
        if crate::listing::shows_nothing(&out) && web_engine(pid) && manual_accessibility(pid) {
            for _ in 0..6 {
                std::thread::sleep(std::time::Duration::from_millis(250));
                let again = read_tree(pid, max_nodes)?;
                if !crate::listing::shows_nothing(&again) {
                    return Ok(again);
                }
            }
        }
        Ok(out)
    }

    fn put_back(&self) {
        let pids: Vec<i32> = TURNED_ON.lock().map(|mut g| g.drain().collect()).unwrap_or_default();
        for pid in pids {
            if let Some(a) = Element::application(pid) {
                a.set_bool("AXManualAccessibility", false);
            }
        }
    }

    fn press(&self, pid: i32, r: &str) -> Result<()> {
        need_control()?;
        let e = resolve(pid, r)?;
        if !e.perform("AXPress") {
            return Err(Error::new(Code::NotAllowedNow, "That control cannot be pressed.")
                .recovery("Click it by position instead."));
        }
        Ok(())
    }

    fn set_value(&self, pid: i32, r: &str, text: &str) -> Result<()> {
        need_control()?;
        let e = resolve(pid, r)?;
        let _ = e.set_bool("AXFocused", true);
        if !e.set_string("AXValue", text) {
            return Err(Error::new(Code::NotAllowedNow, "That control does not take text.")
                .recovery("Focus it and use computer.type."));
        }
        Ok(())
    }

    fn click(&self, x: f64, y: f64, right: bool, count: u32) -> Result<()> {
        need_control()?;
        let p = CGPoint::new(x, y);
        let (down, up, button) = if right {
            (CGEventType::RightMouseDown, CGEventType::RightMouseUp, CGMouseButton::Right)
        } else {
            (CGEventType::LeftMouseDown, CGEventType::LeftMouseUp, CGMouseButton::Left)
        };
        let ev = |t| {
            CGEvent::new_mouse_event(source()?, t, p, button)
                .map(marked)
                .map_err(|_| Error::unavailable("Could not create a click."))
        };
        crate::watch::pointer_begin();
        let r = (|| {
            ev(CGEventType::MouseMoved)?.post(CGEventTapLocation::HID);
            for n in 1..=count.max(1) {
                if crate::watch::touched() {
                    return Err(owner_took_it());
                }
                for t in [down, up] {
                    // The button is always let go of, even when the owner touched in between.
                    let e = ev(t)?;
                    e.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, n as i64);
                    e.post(CGEventTapLocation::HID);
                }
            }
            Ok(())
        })();
        crate::watch::pointer_end();
        r
    }

    fn type_text(&self, pid: i32, text: &str) -> Result<()> {
        need_control()?;
        // Unicode text in small pieces, sent to the app itself rather than whatever is in front, with
        // no modifier on it: what the owner holds down never turns typing into shortcuts.
        let chars: Vec<char> = text.chars().collect();
        for chunk in chars.chunks(16) {
            if self.shortcut_held()? {
                return Err(Error::new(
                    Code::NotAllowedNow,
                    "Typing stopped: Command or Control is held down.",
                )
                .recovery("Let go of the keys, read the field again, and type the rest."));
            }
            let s: String = chunk.iter().collect();
            for down in [true, false] {
                let e = CGEvent::new_keyboard_event(source()?, 0, down)
                    .map(marked)
                    .map_err(|_| Error::unavailable("Could not create typing."))?;
                e.set_string(&s);
                e.set_flags(CGEventFlags::CGEventFlagNull);
                e.post_to_pid(pid);
            }
        }
        Ok(())
    }

    fn key(&self, pid: i32, combo: &str) -> Result<()> {
        need_control()?;
        let c = crate::keys::parse(combo)?;
        // Checked here too, right where the keys are made: whatever called this.
        if let Some(e) = crate::keys::never(&c) {
            return Err(e);
        }
        let mut flags = CGEventFlags::CGEventFlagNull;
        for m in &c.mods {
            flags |= match m {
                crate::keys::Mod::Cmd => CGEventFlags::CGEventFlagCommand,
                crate::keys::Mod::Ctrl => CGEventFlags::CGEventFlagControl,
                crate::keys::Mod::Alt => CGEventFlags::CGEventFlagAlternate,
                crate::keys::Mod::Shift => CGEventFlags::CGEventFlagShift,
            };
        }
        let code = keycode(&c.key).ok_or_else(|| Error::invalid(format!("Unknown key \"{}\".", c.key)))?;
        for down in [true, false] {
            let e = CGEvent::new_keyboard_event(source()?, code, down)
                .map(marked)
                .map_err(|_| Error::unavailable("Could not create a key press."))?;
            e.set_flags(flags);
            e.post_to_pid(pid);
        }
        Ok(())
    }

    fn scroll(&self, x: f64, y: f64, dx: f64, dy: f64) -> Result<()> {
        need_control()?;
        crate::watch::pointer_begin();
        let r = if crate::watch::touched() { Err(owner_took_it()) } else { scroll_now(x, y, dx, dy) };
        crate::watch::pointer_end();
        r
    }

    fn screenshot(&self, target: Capture<'_>) -> Result<Vec<u8>> {
        if !sys::screen_capture_allowed() {
            return Err(no_permission("Screen Recording", &screen_guide()));
        }
        // This checks individual pictures only. The accessibility tree can be
        // partial and these observations cannot attest uninterrupted identity,
        // foreground presence or a visible Stop control between pictures.
        match target {
            Capture::Window(app, window) => sys::window_png(app, window)
                .ok_or_else(|| Error::unavailable("The screen picture was not made.")),
        }
    }

    fn owner_at(&self, x: f64, y: f64) -> Result<Option<i32>> {
        need_control()?;
        let sw =
            Element::system_wide().ok_or_else(|| Error::unavailable("Accessibility is not available."))?;
        Ok(sw.at(x, y).and_then(|e| e.pid()))
    }

    fn control_at(&self, x: f64, y: f64) -> Result<Option<(i32, Node)>> {
        need_control()?;
        let sw =
            Element::system_wide().ok_or_else(|| Error::unavailable("Accessibility is not available."))?;
        let Some(hit) = sw.at(x, y) else { return Ok(None) };
        let Some(pid) = hit.pid() else { return Ok(None) };
        // What is drawn there is often a label or an icon inside the control.
        let mut e = hit.clone();
        for _ in 0..4 {
            let role = e.string("AXRole").unwrap_or_default();
            if CONTROLS.contains(&role.as_str()) {
                return Ok(Some((pid, node_of(&e, "point".into(), 0))));
            }
            match e.element("AXParent") {
                Some(p) => e = p,
                None => break,
            }
        }
        Ok(Some((pid, node_of(&hit, "point".into(), 0))))
    }

    fn focused(&self, pid: i32) -> Result<Option<Node>> {
        need_control()?;
        let app = Element::application(pid).ok_or_else(|| Error::not_found("app", &pid.to_string()))?;
        Ok(app.element("AXFocusedUIElement").map(|e| node_of(&e, "focused".into(), 0)))
    }

    fn node(&self, pid: i32, r: &str) -> Result<Option<Node>> {
        need_control()?;
        Ok(match resolve(pid, r) {
            Ok(e) => {
                // The depth is the number of steps in the path.
                let depth = r.matches('.').count();
                Some(node_of(&e, r.to_string(), depth))
            }
            Err(e) if e.code == Code::NotFound => None,
            Err(e) => return Err(e),
        })
    }

    fn menus(&self, pid: i32) -> Result<Vec<MenuCmd>> {
        need_control()?;
        let app = Element::application(pid).ok_or_else(|| Error::not_found("app", &pid.to_string()))?;
        let mut out = vec![];
        if let Some(bar) = app.element("AXMenuBar") {
            for top in bar.children() {
                let title = top.string("AXTitle").unwrap_or_default();
                walk_menu(&top, vec![title], 0, &mut out);
            }
        }
        Ok(out)
    }

    fn press_menu(&self, pid: i32, path: &[String]) -> Result<()> {
        need_control()?;
        let app = Element::application(pid).ok_or_else(|| Error::not_found("app", &pid.to_string()))?;
        let gone = || {
            Error::new(Code::NotFound, "That menu command is no longer there.")
                .recovery("Read the app's menus again with computer.menus.")
        };
        let mut e = app.element("AXMenuBar").ok_or_else(gone)?;
        for (depth, step) in path.iter().enumerate() {
            // A menu bar item and a submenu item each hold their items inside one AXMenu.
            let holder =
                if depth == 0 { e.clone() } else { e.children().into_iter().next().ok_or_else(gone)? };
            e = holder
                .children()
                .into_iter()
                .find(|k| tidy(&k.string("AXTitle").unwrap_or_default()) == tidy(step))
                .ok_or_else(gone)?;
        }
        if !e.perform("AXPress") {
            return Err(Error::new(Code::NotAllowedNow, "That menu command could not be chosen."));
        }
        Ok(())
    }

    fn show_menu(&self, pid: i32, r: &str) -> Result<()> {
        need_control()?;
        if !resolve(pid, r)?.perform("AXShowMenu") {
            return Err(Error::new(Code::NotAllowedNow, "That control has no menu of its own."));
        }
        Ok(())
    }

    fn clipboard_text(&self) -> Result<Option<String>> {
        let o = chausar_confine::env::apply(&mut Command::new("/usr/bin/pbpaste"))
            .args(["-Prefer", "txt"])
            .output()
            .map_err(|e| Error::unavailable("The clipboard cannot be read here.").detail(e))?;
        if !o.status.success() {
            return Err(Error::unavailable("The clipboard cannot be read here."));
        }
        let t = String::from_utf8_lossy(&o.stdout).to_string();
        Ok((!t.is_empty()).then_some(t))
    }

    fn shortcut_held(&self) -> Result<bool> {
        let f = sys::modifiers_held();
        Ok(f & (CGEventFlags::CGEventFlagCommand.bits() | CGEventFlags::CGEventFlagControl.bits()) != 0)
    }
}

fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

const MENU_MAX: usize = 3000;

/// The commands under one menu bar item or submenu, without opening it on screen.
fn walk_menu(item: &Element, path: Vec<String>, depth: usize, out: &mut Vec<MenuCmd>) {
    if depth > 3 || out.len() >= MENU_MAX {
        return;
    }
    for menu in item.children() {
        for k in menu.children() {
            let title = tidy(&k.string("AXTitle").unwrap_or_default());
            if title.is_empty() {
                continue;
            }
            let mut p = path.clone();
            p.push(title);
            let sub = k.children();
            if sub.is_empty() {
                out.push(MenuCmd {
                    path: p,
                    enabled: k.bool("AXEnabled").unwrap_or(false),
                    keys: menu_keys(&k),
                });
            } else {
                walk_menu(&k, p, depth + 1, out);
            }
            if out.len() >= MENU_MAX {
                return;
            }
        }
    }
}

/// A menu item's keys as `cmd+shift+d`, from what the item itself says.
fn menu_keys(k: &Element) -> Option<String> {
    let num = |a: &str| k.string(a).and_then(|s| s.parse::<i64>().ok());
    let ch =
        k.string("AXMenuItemCmdChar").filter(|c| !c.trim().is_empty() && !c.chars().any(char::is_control));
    let key = match (ch, num("AXMenuItemCmdGlyph"), num("AXMenuItemCmdVirtualKey")) {
        (Some(c), _, _) => c.to_lowercase(),
        (None, Some(g), _) if g > 0 => glyph(g)?.to_string(),
        (None, _, Some(v)) => keyname(v as u16)?,
        _ => return None,
    };
    let m = num("AXMenuItemCmdModifiers").unwrap_or(0);
    let mut parts = vec![];
    if m & 4 != 0 {
        parts.push("ctrl");
    }
    if m & 2 != 0 {
        parts.push("alt");
    }
    if m & 1 != 0 {
        parts.push("shift");
    }
    if m & 8 == 0 {
        parts.push("cmd");
    }
    parts.push(&key);
    Some(parts.join("+"))
}

/// Menu glyphs for keys without a character (Carbon's `kMenu…Glyph`).
fn glyph(g: i64) -> Option<&'static str> {
    Some(match g {
        23 => "delete",
        10 => "forwarddelete",
        11 | 4 => "return",
        27 => "escape",
        2 => "tab",
        9 => "space",
        100 => "left",
        101 => "right",
        104 => "up",
        106 => "down",
        98 => "pageup",
        107 => "pagedown",
        102 => "home",
        105 => "end",
        111 => "f1",
        112 => "f2",
        113 => "f3",
        114 => "f4",
        115 => "f5",
        116 => "f6",
        117 => "f7",
        118 => "f8",
        119 => "f9",
        120 => "f10",
        121 => "f11",
        122 => "f12",
        _ => return None,
    })
}

fn keyname(code: u16) -> Option<String> {
    const NAMES: &[&str] = &[
        "return",
        "tab",
        "space",
        "delete",
        "escape",
        "left",
        "right",
        "down",
        "up",
        "home",
        "end",
        "pageup",
        "pagedown",
        "forwarddelete",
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
    NAMES.iter().find(|n| keycode(n) == Some(code)).map(|n| n.to_string())
}

/// Roles that are controls a person presses or types into.
const CONTROLS: &[&str] = &[
    "AXButton",
    "AXLink",
    "AXTextField",
    "AXTextArea",
    "AXComboBox",
    "AXCheckBox",
    "AXRadioButton",
    "AXPopUpButton",
    "AXMenuButton",
    "AXMenuItem",
    "AXMenuBarItem",
    "AXDisclosureTriangle",
    "AXTab",
    "AXRow",
    "AXCell",
    "AXSlider",
    "AXIncrementor",
    "AXSearchField",
    "AXSegmentedControl",
];

fn node_of(e: &Element, r: String, depth: usize) -> Node {
    let mut node = Node {
        r#ref: r,
        role: e.string("AXRole").unwrap_or_default(),
        subrole: e.string("AXSubrole").filter(|s| !s.is_empty()),
        title: e.string("AXTitle").filter(|s| !s.is_empty()),
        value: None,
        description: e.string("AXDescription").filter(|s| !s.is_empty()),
        frame: e.frame().map(|(x, y, w, h)| [x, y, w, h]),
        enabled: e.bool("AXEnabled"),
        depth,
    };
    if !crate::keys::secret(&node) {
        node.value = e.string("AXValue").filter(|s| !s.is_empty()).map(|s| s.chars().take(500).collect());
    }
    node
}

/// The .app folder a process runs from.
fn app_path(pid: i32) -> Option<String> {
    let o = chausar_confine::env::apply(&mut Command::new("/bin/ps"))
        .args(["-o", "comm=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let exe = String::from_utf8_lossy(&o.stdout).trim().to_string();
    let i = exe.find(".app/")?;
    Some(exe[..i + 4].to_string())
}
fn bundle_of(app: &str) -> Option<String> {
    let o = chausar_confine::env::apply(&mut Command::new("/usr/bin/plutil"))
        .args(["-extract", "CFBundleIdentifier", "raw", "-o", "-", &format!("{app}/Contents/Info.plist")])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !s.is_empty()).then_some(s)
}

fn scroll_now(x: f64, y: f64, dx: f64, dy: f64) -> Result<()> {
    CGEvent::new_mouse_event(source()?, CGEventType::MouseMoved, CGPoint::new(x, y), CGMouseButton::Left)
        .map(marked)
        .map_err(|_| Error::unavailable("Could not move the pointer."))?
        .post(CGEventTapLocation::HID);
    let e = CGEvent::new_scroll_event(source()?, ScrollEventUnit::PIXEL, 2, -dy as i32, -dx as i32, 0)
        .map(marked)
        .map_err(|_| Error::unavailable("Could not scroll."))?;
    e.post(CGEventTapLocation::HID);
    Ok(())
}

/// The owner touched the keyboard or mouse while Chausar moved the pointer.
fn owner_took_it() -> Error {
    Error::new(Code::Conflict, "The owner touched the keyboard or mouse, so Chausar let go and stopped.")
        .recovery("The owner has the computer now. Wait until they hand it back, then read the app again.")
}

/// Listens, without changing anything, to every key and pointer event: Escape twice or
/// Control+Option+Command+Period stops Chausar, and a touch while Chausar moves the pointer hands it
/// back (see `watch.rs`). Needs the same Accessibility permission as control itself; returns false
/// when it could not start.
pub fn watch_owner(on: impl Fn(crate::watch::Says) + Send + 'static) -> bool {
    use crate::watch::{Input, Watch};
    use core_foundation::runloop::CFRunLoop;
    use core_graphics::event::{CGEventTap, CGEventTapOptions, CGEventTapPlacement, CallbackResult};
    if !sys::accessibility_trusted() {
        return false;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("chausar-owner-watch".into())
        .spawn(move || {
            let want = CGEventFlags::CGEventFlagCommand
                | CGEventFlags::CGEventFlagControl
                | CGEventFlags::CGEventFlagAlternate;
            let watch = std::sync::Mutex::new(Watch::default());
            let r = CGEventTap::with_enabled(
                CGEventTapLocation::Session,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::ListenOnly,
                vec![
                    CGEventType::KeyDown,
                    CGEventType::LeftMouseDown,
                    CGEventType::RightMouseDown,
                    CGEventType::MouseMoved,
                    CGEventType::LeftMouseDragged,
                    CGEventType::ScrollWheel,
                ],
                |_, t, e| {
                    let marked = e.get_integer_value_field(EventField::EVENT_SOURCE_USER_DATA) == MARK;
                    let input = if matches!(t, CGEventType::KeyDown) {
                        let code = e.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                        Input::Key {
                            code,
                            repeat: e.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0,
                            stop_chord: code == 47 && e.get_flags().contains(want),
                            marked,
                        }
                    } else {
                        Input::Pointer { marked }
                    };
                    let says = watch
                        .lock()
                        .map(|mut w| w.on(input, std::time::Instant::now(), crate::watch::pointer_busy()))
                        .unwrap_or(None);
                    if let Some(s) = says {
                        if s == crate::watch::Says::Touched {
                            // At once, before anything else is posted.
                            crate::watch::touch();
                        }
                        on(s);
                    }
                    CallbackResult::Keep
                },
                || {
                    let _ = tx.send(true);
                    CFRunLoop::run_current()
                },
            );
            if r.is_err() {
                let _ = tx.send(false);
            }
        })
        .is_ok()
        && rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap_or(false)
}

fn read_tree(pid: i32, max_nodes: usize) -> Result<Vec<Node>> {
    let root = Element::application(pid).ok_or_else(|| Error::not_found("app", &pid.to_string()))?;
    subtree(root, max_nodes, None)
}

fn subtree(root: Element, max_nodes: usize, window_pid: Option<i32>) -> Result<Vec<Node>> {
    let mut out = Vec::new();
    let mut stack = vec![(root, "a".to_string(), 0usize)];
    while let Some((e, r, depth)) = stack.pop() {
        if out.len() >= max_nodes {
            break;
        }
        if window_pid.is_some_and(|pid| depth > 128 || e.pid() != Some(pid) || !e.inspectable()) {
            return Err(crate::task::window::changed());
        }
        let node = node_of(&e, r.clone(), depth);
        if window_pid.is_some() && (node.role.is_empty() || (depth > 0 && node.role == "AXWindow")) {
            return Err(crate::task::window::changed());
        }
        let protected = crate::keys::secret(&node);
        out.push(node);
        if protected {
            continue;
        }
        let kids = if window_pid.is_some() {
            e.checked_elements("AXChildren").map_err(|_| crate::task::window::changed())?
        } else {
            e.children()
        };
        for (i, k) in kids.into_iter().enumerate().rev() {
            stack.push((k, format!("{r}.{i}"), depth + 1));
        }
    }
    Ok(out)
}

/// Apps where Chausar turned AXManualAccessibility on, to put back when control ends.
static TURNED_ON: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<i32>>> =
    std::sync::LazyLock::new(Default::default);

/// Whether the app is built on Electron or Chromium, from the frameworks inside it.
fn web_engine(pid: i32) -> bool {
    let Some(path) = app_path(pid) else { return false };
    let f = std::path::Path::new(&path).join("Contents/Frameworks");
    ["Electron Framework.framework", "Chromium Embedded Framework.framework"]
        .iter()
        .any(|n| f.join(n).exists())
        || std::fs::read_dir(&f)
            .map(|d| {
                d.flatten().any(|e| e.file_name().to_string_lossy().ends_with("Chrome Framework.framework"))
            })
            .unwrap_or(false)
}

/// Ask the app to build its accessibility tree; remembered so it is put back.
fn manual_accessibility(pid: i32) -> bool {
    let Some(a) = Element::application(pid) else { return false };
    if a.bool("AXManualAccessibility") == Some(true) {
        return false;
    }
    let ok = a.set_bool("AXManualAccessibility", true);
    if ok && let Ok(mut g) = TURNED_ON.lock() {
        g.insert(pid);
    }
    ok
}

// CG window numbers may be recycled. Also retain the matching AX object
// and reject duplicate matches, modal replacements and changed focus.
struct ReviewedWindow {
    interruptions: u64,
    window: Window,
    root: std::sync::Mutex<sys::WindowPin>,
}

fn reviewed_root(window: &Window) -> Option<Element> {
    if !sys::accessibility_trusted()
        || !sys::screen_capture_allowed()
        || sys::console() != super::windows::Session::Unlocked
    {
        return None;
    }
    let app = Element::application(window.pid)?;
    if !app.inspectable() {
        return None;
    }
    let mut roots = app.elements("AXWindows").into_iter().filter(|w| {
        w.pid() == Some(window.pid)
            && w.inspectable()
            && w.string("AXRole").as_deref() == Some("AXWindow")
            && w.string("AXTitle") == window.title
            && w.frame().map(|(x, y, w, h)| [x, y, w, h]) == Some(window.bounds)
    });
    let root = roots.next()?;
    if roots.next().is_some() || !sys::WindowPin::new(app.element("AXFocusedWindow")?).matches(&root) {
        return None;
    }
    Some(root)
}

impl super::WindowReader for ReviewedWindow {
    fn current(&self) -> bool {
        sys::interruptions() == self.interruptions
            && reviewed_root(&self.window)
                .is_some_and(|root| self.root.lock().is_ok_and(|pin| pin.matches(&root)))
    }

    fn nodes(&self) -> Result<Vec<Node>> {
        if sys::interruptions() != self.interruptions {
            return Err(crate::task::window::changed());
        }
        let root = reviewed_root(&self.window).ok_or_else(crate::task::window::changed)?;
        if !self.root.lock().is_ok_and(|pin| pin.matches(&root)) {
            return Err(crate::task::window::changed());
        }
        let mut nodes = subtree(root, 4000, Some(self.window.pid))?;
        // Some apps expose a focused editor separately from AXChildren.
        // Check window ownership before examining even its label. A secure
        // editor missing from the tree must still contribute a picture mask.
        let changed = crate::task::window::changed;
        let app = Element::application(self.window.pid).ok_or_else(changed)?;
        if let Some(focus) = app.checked_element("AXFocusedUIElement").map_err(|_| changed())? {
            if focus.pid() != Some(self.window.pid) || !focus.inspectable() {
                return Err(changed());
            }
            let pin = self.root.lock().map_err(|_| changed())?;
            if !pin.matches(&focus) && !focus.element("AXWindow").is_some_and(|w| pin.matches(&w)) {
                return Err(changed());
            }
            drop(pin);
            let editor = node_of(&focus, "focused".into(), 1);
            if editor.role.is_empty() {
                return Err(changed());
            }
            if crate::keys::secret(&editor) {
                nodes.push(editor);
            }
        }
        if !self.current() {
            return Err(crate::task::window::changed());
        }
        Ok(nodes)
    }
}
