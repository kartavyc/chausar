//! One non-activating utility panel. AppKit owns the controls, accessibility
//! and drag behaviour. Only main-thread code touches Objective-C objects.
use super::{Counts, labels, set_from_mac, sharing::Sharing};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSButton, NSColor, NSFloatingWindowLevel, NSFont, NSPanel, NSScreen,
    NSTextField, NSWindowCollectionBehavior as Behavior, NSWindowSharingType, NSWindowStyleMask as Style,
    NSWindowTitleVisibility, NSWorkspace, NSWorkspaceScreensDidSleepNotification,
    NSWorkspaceScreensDidWakeNotification, NSWorkspaceSessionDidBecomeActiveNotification,
    NSWorkspaceSessionDidResignActiveNotification, NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{NSNotification, NSObject, NSPoint, NSRect, NSSize, NSString};
use std::cell::{Cell, RefCell};
use tauri::{AppHandle, Emitter};

struct Actions {
    app: AppHandle,
    inactive: Cell<bool>,
    asleep: Cell<bool>,
    sharing: RefCell<Option<Sharing>>,
    hindi: Cell<bool>,
}

impl Actions {
    fn stop_sharing(&self, report: bool) {
        if let Some(share) = self.sharing.borrow().as_ref() {
            share.stop(&self.app, self.hindi.get(), report);
        }
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements. MainThreadOnly
    // matches both NSButton targets and workspace session notifications.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "ChausarActivityPanelActions"]
    #[ivars = Actions]
    struct Target;
    impl Target {
        #[unsafe(method(openActivity:))]
        fn open(&self, _sender: &NSButton) {
            let app = &self.ivars().app;
            crate::show_main(app);
            // No URL, workspace or counts travel through the event. The main
            // window checks its own account before offering to navigate.
            let _ = app.emit_to("main", "app-menu", "mac-review");
        }
        #[unsafe(method(hideActivity:))]
        fn dismiss(&self, _sender: &NSButton) {
            set_from_mac(&self.ivars().app, false);
        }
        #[unsafe(method(stopSharing:))]
        fn stop(&self, _sender: &NSButton) {
            self.ivars().stop_sharing(true);
        }
        #[unsafe(method(willSleep:))]
        fn will_sleep(&self, _note: &NSNotification) {
            self.ivars().stop_sharing(false);
        }
        #[unsafe(method(sleepDisplay:))]
        fn sleep(&self, _note: &NSNotification) {
            self.ivars().asleep.set(true);
            self.ivars().stop_sharing(false);
            hide();
        }
        #[unsafe(method(wakeDisplay:))]
        fn wake(&self, _note: &NSNotification) {
            self.ivars().asleep.set(false);
        }
        #[unsafe(method(pauseSession:))]
        fn pause(&self, _note: &NSNotification) {
            self.ivars().inactive.set(true);
            self.ivars().stop_sharing(false);
            hide();
        }
        #[unsafe(method(resumeSession:))]
        fn resume(&self, _note: &NSNotification) {
            self.ivars().inactive.set(false);
        }
    }
);

const WIDTH: f64 = 418.;
const HEIGHT: f64 = 60.;
const PADDING: f64 = 12.;

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn fits(screen: NSRect, at: NSPoint) -> bool {
    at.x >= screen.origin.x
        && at.y >= screen.origin.y
        && at.x + WIDTH <= screen.origin.x + screen.size.width
        && at.y + HEIGHT <= screen.origin.y + screen.size.height
}

fn place(screen: NSRect) -> NSPoint {
    NSPoint::new(
        screen.origin.x + ((screen.size.width - WIDTH) / 2.).max(0.),
        screen.origin.y + (screen.size.height - HEIGHT - PADDING).max(0.),
    )
}

struct Panel {
    window: Retained<NSPanel>,
    title: Retained<NSTextField>,
    status: Retained<NSTextField>,
    review: Retained<NSButton>,
    dismiss: Retained<NSButton>,
    stop: Retained<NSButton>,
    target: Retained<Target>,
    last: Option<(Option<Counts>, bool)>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        // SAFETY: the observer is retained until after unregistration.
        unsafe {
            NSWorkspace::sharedWorkspace().notificationCenter().removeObserver(&self.target);
        }
        self.window.orderOut(None);
    }
}

impl Panel {
    fn new(app: &AppHandle, mtm: MainThreadMarker) -> Option<Self> {
        let screen = NSScreen::mainScreen(mtm)?;
        let at = place(screen.visibleFrame());
        let frame = NSRect::new(at, NSSize::new(WIDTH, HEIGHT));
        let window = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            frame,
            Style::Titled | Style::UtilityWindow | Style::NonactivatingPanel | Style::FullSizeContentView,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: the Retained owner outlives all of the panel's children.
        unsafe {
            window.setReleasedWhenClosed(false);
        }
        window.setTitle(&NSString::from_str("Chausar"));
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setTitlebarAppearsTransparent(true);
        window.setExcludedFromWindowsMenu(true);
        window.setMovableByWindowBackground(true);
        window.setCanBecomeVisibleWithoutLogin(false);
        window.setSharingType(NSWindowSharingType::None);
        window.setFloatingPanel(true);
        window.setBecomesKeyOnlyIfNeeded(true);
        window.setHidesOnDeactivate(false);
        window.setLevel(NSFloatingWindowLevel);
        window.setCollectionBehavior(
            Behavior::CanJoinAllSpaces | Behavior::IgnoresCycle | Behavior::FullScreenNone,
        );
        let key = NSString::from_str("ChausarActivityV1");
        // Non-resizable frames need an explicit restore. Use only the saved
        // origin, because the strip may have changed size between releases.
        window.setFrameUsingName_force(&key, true);
        window.setContentSize(NSSize::new(WIDTH, HEIGHT));
        window.setFrameAutosaveName(&key);

        let content = window.contentView()?;
        let actions = Target::alloc(mtm).set_ivars(Actions {
            app: app.clone(),
            inactive: Cell::new(false),
            asleep: Cell::new(false),
            sharing: RefCell::default(),
            hindi: Cell::new(false),
        });
        // SAFETY: initialize the NSObject superclass after setting our Rust ivars.
        let target: Retained<Target> = unsafe { msg_send![super(actions), init] };
        let title = NSTextField::labelWithString(&NSString::from_str("Chausar"), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(13.)));
        title.setFrame(rect(14., 31., 254., 19.));
        content.addSubview(&title);
        let status = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        status.setTextColor(Some(&NSColor::secondaryLabelColor()));
        status.setFont(Some(&NSFont::systemFontOfSize(12.)));
        status.setFrame(rect(14., 9., 254., 19.));
        content.addSubview(&status);
        // SAFETY: selectors match the exact signatures above. The panel owns
        // the target until all buttons and notification registrations are gone.
        let (review, dismiss, stop) = unsafe {
            let center = NSWorkspace::sharedWorkspace().notificationCenter();
            for (notice, selector) in [
                (NSWorkspaceWillSleepNotification, sel!(willSleep:)),
                (NSWorkspaceScreensDidSleepNotification, sel!(sleepDisplay:)),
                (NSWorkspaceScreensDidWakeNotification, sel!(wakeDisplay:)),
                (NSWorkspaceSessionDidResignActiveNotification, sel!(pauseSession:)),
                (NSWorkspaceSessionDidBecomeActiveNotification, sel!(resumeSession:)),
            ] {
                center.addObserver_selector_name_object(&target, selector, Some(notice), None);
            }
            let button = |name: &str, action| {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(name),
                    Some(&target),
                    Some(action),
                    mtm,
                )
            };
            (
                button("Open", sel!(openActivity:)),
                button("Hide", sel!(hideActivity:)),
                button("Stop sharing", sel!(stopSharing:)),
            )
        };
        review.setFrame(rect(266., 13., 73., 33.));
        dismiss.setFrame(rect(338., 13., 72., 33.));
        content.addSubview(&review);
        content.addSubview(&dismiss);
        stop.setFrame(rect(266., 13., 144., 33.));
        content.addSubview(&stop);
        Some(Self { window, title, status, review, dismiss, stop, target, last: None })
    }

    fn show(&mut self, mtm: MainThreadMarker, counts: Option<Counts>, hindi: bool, share: Option<Sharing>) {
        let actions = self.target.ivars();
        let previous = actions.sharing.replace(share.clone());
        actions.hindi.set(hindi);
        if self.target.ivars().asleep.get()
            || self.target.ivars().inactive.get()
            || NSApplication::sharedApplication(mtm).isHidden()
        {
            if previous != share || self.last.is_some() {
                actions.stop_sharing(false);
            }
            self.window.orderOut(None);
            self.last = None;
            return;
        }
        // A remembered position may still be valid on a secondary display.
        // Recover into the current work area only when no display contains it.
        let here = self.window.frame().origin;
        if !NSScreen::screens(mtm).iter().any(|screen| fits(screen.visibleFrame(), here)) {
            let Some(screen) = NSScreen::mainScreen(mtm) else { return };
            self.window.setFrameOrigin(place(screen.visibleFrame()));
        }
        if previous != share || self.last != Some((counts, hindi)) {
            let (heading, detail) = share.as_ref().map_or_else(|| labels(counts, hindi), |s| s.labels(hindi));
            self.review.setHidden(share.is_some());
            self.dismiss.setHidden(share.is_some());
            self.stop.setHidden(share.is_none());
            self.stop.setTitle(&NSString::from_str(if hindi {
                "साझा करना रोकें"
            } else {
                "Stop sharing"
            }));
            self.title.setStringValue(&NSString::from_str(&heading));
            self.status.setStringValue(&NSString::from_str(&detail));
            self.review.setTitle(&NSString::from_str(if hindi { "खोलें" } else { "Open" }));
            self.dismiss.setTitle(&NSString::from_str(if hindi { "छिपाएँ" } else { "Hide" }));
            if share.is_some() {
                self.status.setToolTip(None);
            } else {
                self.status.setToolTip(Some(&NSString::from_str(if hindi {
                    "इस Mac के सभी कार्यस्थलों के कुल आँकड़े"
                } else {
                    "Totals across all workspaces on this Mac"
                })));
            }
            self.dismiss.setToolTip(Some(&NSString::from_str(if hindi {
                "गतिविधि पट्टी बंद करें"
            } else {
                "Turn off the activity strip"
            })));
            self.last = Some((counts, hindi));
        }
        if !self.window.isVisible() {
            self.window.orderFrontRegardless();
        }
    }
}

thread_local! {
    static PANEL:RefCell<Option<Panel>> = const {RefCell::new(None)};
}

pub fn hide() {
    PANEL.with(|cell| {
        if let Ok(current) = cell.try_borrow()
            && let Some(panel) = current.as_ref()
        {
            panel.window.orderOut(None);
        }
    });
}

pub fn render(app: &AppHandle, visible: bool, counts: Option<Counts>, hindi: bool, share: Option<Sharing>) {
    if !visible {
        if share.is_none() {
            PANEL.with(|cell| {
                if let Ok(mut current) = cell.try_borrow_mut()
                    && let Some(panel) = current.as_mut()
                {
                    panel.target.ivars().sharing.take();
                    panel.last = None;
                }
            });
        }
        return hide();
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    PANEL.with(|cell| {
        let Ok(mut panel) = cell.try_borrow_mut() else { return };
        if panel.is_none() {
            *panel = Panel::new(app, mtm);
        }
        if let Some(panel) = panel.as_mut() {
            panel.show(mtm, counts, hindi, share);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_strip_fits_each_visible_display_and_detects_a_disconnected_one() {
        let primary = rect(0., 0., 1440., 860.);
        let secondary = rect(-1280., -550., 1280., 760.);
        let other = place(secondary);
        assert!(fits(secondary, other));
        assert!(!fits(primary, other));
        assert!(fits(primary, place(primary)));
        assert!(!fits(primary, NSPoint::new(1350., 790.)));
        assert!(!fits(primary, NSPoint::new(f64::NAN, 300.)));
    }
}
