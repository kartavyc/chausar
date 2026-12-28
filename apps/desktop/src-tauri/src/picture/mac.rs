use super::{Change, Control};
use objc2::{
    AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::Retained, sel,
};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions as Mask, NSBackingStoreType, NSButton, NSFloatingWindowLevel,
    NSImage, NSImageScaling, NSImageView, NSNormalWindowLevel, NSPanel, NSScreen, NSWindowSharingType,
    NSWindowStyleMask as Style, NSWorkspace, NSWorkspaceScreensDidSleepNotification,
    NSWorkspaceSessionDidResignActiveNotification,
};
use objc2_foundation::{
    NSData, NSDataBase64DecodingOptions, NSNotification, NSObject, NSPoint, NSRect, NSSize, NSString,
};
use std::cell::{Cell, RefCell};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

const MIN_W: f64 = 404.;
const MIN_H: f64 = 244.;
const FOOT: f64 = 44.;
const MAX_AGE: Duration = Duration::from_secs(6);
const MAX_ENCODED: usize = 1024 * 1024;
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Only a baseline browser JPEG within the engine's viewport. Check the
/// frame header before handing any compressed image to the system decoder.
fn bounded(bytes: &[u8]) -> bool {
    if bytes.len() > MAX_ENCODED * 3 / 4 || !bytes.ends_with(&[255, 217]) {
        return false;
    }
    let Some(mut src) = bytes.strip_prefix(&[255, 216]) else { return false };
    let mut found = false;
    for _ in 0..64 {
        let [255, marker, a, b, ..] = src else { return false };
        let n = u16::from_be_bytes([*a, *b]) as usize;
        if n < 2 || n + 2 > src.len() {
            return false;
        }
        match marker {
            0xc0 if !found && n >= 8 && src[4] == 8 => {
                let h = u16::from_be_bytes([src[5], src[6]]);
                let w = u16::from_be_bytes([src[7], src[8]]);
                if !(1..=1280).contains(&w) || !(1..=800).contains(&h) {
                    return false;
                }
                found = true;
            }
            0xda => return found,
            0xe0..=0xef | 0xdb | 0xc4 | 0xdd | 0xfe => (),
            _ => return false,
        }
        src = &src[n + 2..];
    }
    false
}

fn image(jpeg: &str) -> Option<Retained<NSImage>> {
    if jpeg.len() > MAX_ENCODED {
        return None;
    }
    let bytes = NSData::initWithBase64EncodedString_options(
        NSData::alloc(),
        &NSString::from_str(jpeg),
        NSDataBase64DecodingOptions::empty(),
    )?;
    if !bounded(&bytes.to_vec()) {
        return None;
    }
    NSImage::initWithData(NSImage::alloc(), &bytes)
}

struct Lease {
    source: String,
    session: String,
    process: u32,
    at: Instant,
}
impl Lease {
    fn matches(&self, label: &str, id: &str) -> bool {
        self.source == label && self.session == id
    }
    fn live(&self, process: u32, at: Instant) -> bool {
        self.process == process && at.saturating_duration_since(self.at) < MAX_AGE
    }
}

struct Actions {
    pinned: Cell<bool>,
    hindi: bool,
}

define_class!(
    // SAFETY: main-thread AppKit targets with the sender types registered below.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "ChausarBrowserPictureActions"]
    #[ivars = Actions]
    struct Target;
    impl Target {
        #[unsafe(method(pinPicture:))]
        fn pin(&self, sender: &NSButton) {
            let actions = self.ivars();
            if let Some(window) = sender.window() {
                let pin = !actions.pinned.get();
                actions.pinned.set(pin);
                window.setLevel(if pin { NSFloatingWindowLevel } else { NSNormalWindowLevel });
                sender.setTitle(&NSString::from_str(pin_label(pin, actions.hindi)));
            }
        }
        #[unsafe(method(dockPicture:))]
        fn dock(&self, _sender: &NSButton) {
            let _guard = self.retain();
            finish(None, true);
        }
        #[unsafe(method(closePicture:))]
        fn close(&self, _sender: &NSButton) {
            let _guard = self.retain();
            end();
        }
        #[unsafe(method(endPicture:))]
        fn leave(&self, _note: &NSNotification) {
            let _guard = self.retain();
            end();
        }
    }
);
fn pin_label(pinned: bool, hi: bool) -> &'static str {
    match (pinned, hi) {
        (false, false) => "Keep on top",
        (true, false) => "Unpin window",
        (false, true) => "ऊपर रखें",
        (true, true) => "ऊपर से हटाएँ",
    }
}
fn title(state: Control, hi: bool) -> &'static str {
    match (state, hi) {
        (Control::Agent, false) => "Chausar · Watching",
        (Control::Asked, false) => "Chausar · Needs you",
        (Control::Person, false) => "Chausar · You have control",
        (Control::Agent, true) => "Chausar · देख रहे हैं",
        (Control::Asked, true) => "Chausar · आपकी ज़रूरत है",
        (Control::Person, true) => "Chausar · नियंत्रण आपके पास है",
    }
}

struct Panel {
    app: AppHandle,
    lease: Lease,
    panel: Retained<NSPanel>,
    picture: Retained<NSImageView>,
    target: Retained<Target>,
    state: Option<Control>,
}
impl Drop for Panel {
    fn drop(&mut self) {
        // SAFETY: unregister while the target is still retained.
        unsafe {
            NSWorkspace::sharedWorkspace().notificationCenter().removeObserver(&self.target);
        }
        self.panel.orderOut(None);
        self.picture.setImage(None);
        ACTIVE.store(false, Ordering::Relaxed);
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}
fn controls(w: f64, hindi: bool) -> [(&'static str, f64, f64); 3] {
    [
        (pin_label(true, hindi), 10., 134.),
        (if hindi { "Chausar में खोलें" } else { "Dock in Chausar" }, w - 246., 146.),
        (if hindi { "बंद करें" } else { "Close" }, w - 98., 88.),
    ]
}

impl Panel {
    fn new(app: AppHandle, lease: Lease, hindi: bool, mtm: MainThreadMarker) -> Option<Self> {
        let area = NSScreen::mainScreen(mtm)?.visibleFrame();
        let (w, h) = (520_f64.min(area.size.width - 32.), 369_f64.min(area.size.height - 80.));
        if w < MIN_W || h < MIN_H {
            return None;
        }
        let frame = rect(area.origin.x + area.size.width - w - 16., area.origin.y + 16., w, h);
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            frame,
            Style::Titled | Style::Resizable | Style::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: the panel's lifetime is managed by the Retained owner.
        unsafe {
            panel.setReleasedWhenClosed(false);
        }
        panel.setContentMinSize(NSSize::new(MIN_W, MIN_H));
        panel.setRestorable(false);
        panel.setExcludedFromWindowsMenu(true);
        panel.setCanBecomeVisibleWithoutLogin(false);
        panel.setSharingType(NSWindowSharingType::None);
        panel.setHidesOnDeactivate(false);
        panel.setLevel(NSFloatingWindowLevel);
        let content = panel.contentView()?;
        let picture = NSImageView::initWithFrame(NSImageView::alloc(mtm), rect(0., FOOT, w, h - FOOT));
        picture.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        picture.setAutoresizingMask(Mask::ViewWidthSizable | Mask::ViewHeightSizable);
        picture.setEditable(false);
        picture.setAllowsCutCopyPaste(false);
        content.addSubview(&picture);
        let actions = Target::alloc(mtm).set_ivars(Actions { pinned: Cell::new(true), hindi });
        // SAFETY: initialize the superclass after Rust ivars, target outlives
        // all observers and controls. Every selector has a matching sender.
        let target: Retained<Target> = unsafe { msg_send![super(actions), init] };
        unsafe {
            let center = NSWorkspace::sharedWorkspace().notificationCenter();
            for note in
                [NSWorkspaceScreensDidSleepNotification, NSWorkspaceSessionDidResignActiveNotification]
            {
                center.addObserver_selector_name_object(&target, sel!(endPicture:), Some(note), None);
            }
            for ((label, x, width), (selector, mask)) in controls(w, hindi).into_iter().zip([
                (sel!(pinPicture:), Mask::ViewMaxXMargin),
                (sel!(dockPicture:), Mask::ViewMinXMargin),
                (sel!(closePicture:), Mask::ViewMinXMargin),
            ]) {
                let button = NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(label),
                    Some(&target),
                    Some(selector),
                    mtm,
                );
                button.setFrame(rect(x, 5., width, 34.));
                button.setAutoresizingMask(mask);
                content.addSubview(&button);
            }
        }
        ACTIVE.store(true, Ordering::Relaxed);
        Some(Self { app, lease, panel, picture, target, state: None })
    }
    fn update(&mut self, state: Control, jpeg: Option<String>) -> Result<(), &'static str> {
        if self.state != Some(state) {
            self.panel.setTitle(&NSString::from_str(title(state, self.target.ivars().hindi)));
            self.state = Some(state);
        }
        if let Some(data) = jpeg {
            let frame = image(&data).ok_or("frame")?;
            self.picture.setImage(Some(&frame));
            if !self.panel.isVisible() && !NSApplication::sharedApplication(self.panel.mtm()).isHidden() {
                self.panel.orderFrontRegardless();
            }
        }
        self.lease.at = Instant::now();
        Ok(())
    }
}

thread_local! {
    static PANEL:RefCell<Option<Panel>> = const {RefCell::new(None)};
}

pub fn apply(
    window: WebviewWindow,
    server: String,
    session: String,
    change: Change,
) -> Result<(), &'static str> {
    let mtm = MainThreadMarker::new().ok_or("closed")?;
    let app = window.app_handle();
    let source = window.label();
    if crate::dock::is_dock(source) || session.len() != 32 || !session.bytes().all(|x| x.is_ascii_hexdigit())
    {
        return Err("local");
    }
    PANEL.with(|cell| {
        let mut slot = cell.try_borrow_mut().map_err(|_| "busy")?;
        let conn = app
            .state::<Arc<crate::Engine>>()
            .conn()
            .filter(|c| c.url == server && !crate::activity::mac::capturing(app));
        if let Change::Start { hindi } = change {
            if slot.is_some() {
                return Err("busy");
            }
            let process = conn.ok_or("local")?.pid;
            if !window.is_focused().unwrap_or(false) {
                return Err("local");
            }
            let lease = Lease { source: source.to_string(), session, process, at: Instant::now() };
            *slot = Some(Panel::new(app.clone(), lease, hindi, mtm).ok_or("unavailable")?);
            return Ok(());
        }
        let p = slot.as_mut().filter(|p| p.lease.matches(source, &session)).ok_or("closed")?;
        if let Change::Update { state, jpeg } = change {
            if !conn.is_some_and(|c| p.lease.live(c.pid, Instant::now())) {
                *slot = None;
                return Err("closed");
            }
            let result = p.update(state, jpeg);
            if result.is_err() {
                *slot = None
            }
            return result;
        }
        *slot = None;
        Ok(())
    })
}

fn finish(label: Option<&str>, dock: bool) {
    PANEL.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else { return };
        if label.is_some_and(|l| slot.as_ref().is_none_or(|p| p.lease.source != l)) {
            return;
        }
        if let Some(p) = slot.take() {
            let _ = p.app.emit_to(
                &p.lease.source,
                "picture-ended",
                serde_json::json!({"session":p.lease.session,"dock":dock}),
            );
            if dock && let Some(w) = p.app.get_webview_window(&p.lease.source) {
                let _ = w.show();
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }
    });
}
pub fn end_source(source: &str) {
    finish(Some(source), false)
}
pub fn end() {
    finish(None, false)
}
pub fn expire(app: &AppHandle) {
    if !ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let conn = handle.state::<Arc<crate::Engine>>().conn();
        let stale = PANEL.with(|cell| {
            cell.try_borrow().ok().is_some_and(|slot| {
                slot.as_ref().is_some_and(|p| conn.is_none_or(|c| !p.lease.live(c.pid, Instant::now())))
            })
        });
        if stale {
            end()
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_session_engine_and_heartbeat_all_must_match() {
        let at = Instant::now();
        let l = Lease { at, session: "first".into(), source: "main-2".into(), process: 9 };
        assert!(l.live(9, at));
        assert!(!l.live(10, at));
        assert!(!l.live(9, at + MAX_AGE));
        assert!(l.matches("main-2", "first"));
        assert!(!l.matches("main", "first"));
        assert!(!l.matches("main-2", "second"));
    }
    #[test]
    fn both_languages_have_room_at_minimum_and_normal_sizes() {
        for hi in [true, false] {
            for w in [MIN_W, 520., 880.] {
                let buttons = controls(w, hi);
                assert_eq!(buttons[1].0, if hi { "Chausar में खोलें" } else { "Dock in Chausar" });
                assert_eq!(buttons[2].0, if hi { "बंद करें" } else { "Close" });
                assert_ne!(buttons[0].0, pin_label(false, hi));
                assert_ne!(title(Control::Agent, hi), title(Control::Asked, hi));
                let mut end = 0.;
                for (label, x, width) in buttons {
                    assert!(!label.is_empty() && x > end && x + width <= w && width >= 80.);
                    end = x + width;
                }
            }
        }
    }

    #[test]
    fn bound_jpeg_before_decoding() {
        let mut b =
            vec![255, 216, 255, 224, 0, 2, 255, 192, 0, 8, 8, 3, 32, 5, 0, 0, 255, 218, 0, 2, 255, 217];
        assert!(bounded(&b));
        for n in 0..b.len() {
            assert!(!bounded(&b[..n]))
        }
        for (offset, value) in [(12, 33), (14, 1), (7, 194), (4, 255), (1, 0)] {
            let mut x = b.clone();
            x[offset] = value;
            assert!(!bounded(&x));
        }
        b.resize(MAX_ENCODED, 0);
        b.extend([255, 217]);
        assert!(!bounded(&b));
    }
}
