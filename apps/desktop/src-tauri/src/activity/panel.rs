//! One non-activating utility panel. AppKit owns the controls, accessibility
//! and drag behaviour. Only main-thread code touches Objective-C objects.
use super::{Display, Size, labels, set_from_mac, sharing::Sharing};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSButton, NSColor, NSControl, NSFloatingWindowLevel, NSFont, NSPanel,
    NSScreen, NSTextField, NSWindowCollectionBehavior as Behavior, NSWindowSharingType,
    NSWindowStyleMask as Style, NSWindowTitleVisibility, NSWorkspace, NSWorkspaceScreensDidSleepNotification,
    NSWorkspaceScreensDidWakeNotification, NSWorkspaceSessionDidBecomeActiveNotification,
    NSWorkspaceSessionDidResignActiveNotification, NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{NSNotification, NSObject, NSPoint, NSRect, NSSize, NSString};
use std::cell::{Cell, RefCell};
use tauri::{AppHandle, Emitter, Manager};

struct Actions {
    app: AppHandle,
    inactive: Cell<bool>,
    asleep: Cell<bool>,
    sharing: RefCell<Option<Sharing>>,
    hindi: Cell<bool>,
}

impl Actions {
    // Only deliberate strip interactions request a tap. A changing counter,
    // an alert or a background refresh must never trigger feedback.
    fn tap(&self) {
        use objc2_app_kit::{
            NSHapticFeedbackManager, NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime,
            NSHapticFeedbackPerformer,
        };
        if self.app.state::<super::Control>().preference().haptics {
            NSHapticFeedbackManager::defaultPerformer().performFeedbackPattern_performanceTime(
                NSHapticFeedbackPattern::Generic,
                NSHapticFeedbackPerformanceTime::Default,
            );
        }
    }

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
            self.ivars().tap();
            let app = &self.ivars().app;
            crate::show_main(app);
            // No URL, workspace or counts travel through the event. The main
            // window checks its own account before offering to navigate.
            let _ = app.emit_to("main", "app-menu", "mac-review");
        }
        #[unsafe(method(hideActivity:))]
        fn dismiss(&self, _sender: &NSButton) {
            self.ivars().tap();
            set_from_mac(&self.ivars().app, false);
        }
        #[unsafe(method(stopSharing:))]
        fn stop(&self, _sender: &NSButton) {
            self.ivars().tap();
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

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn fits(screen: NSRect, frame: NSRect) -> bool {
    frame.origin.x >= screen.origin.x
        && frame.origin.y >= screen.origin.y
        && frame.origin.x + frame.size.width <= screen.origin.x + screen.size.width
        && frame.origin.y + frame.size.height <= screen.origin.y + screen.size.height
}

fn place(screen: NSRect, size: NSSize) -> NSRect {
    rect(
        screen.origin.x + ((screen.size.width - size.width) / 2.).max(0.),
        screen.origin.y + (screen.size.height - size.height - 12.).max(0.),
        size.width,
        size.height,
    )
}

fn resized_frame(current: NSRect, size: NSSize, screens: &[NSRect], primary: NSRect) -> Option<NSRect> {
    let can_fit = |screen: &NSRect| screen.size.width >= size.width && screen.size.height >= size.height;
    let center_x = current.origin.x + current.size.width / 2.;
    let center = rect(center_x, current.origin.y + current.size.height / 2., 0., 0.);
    if let Some(screen) = screens.iter().find(|s| fits(**s, center) && can_fit(s)) {
        let x = (center_x - size.width / 2.)
            .clamp(screen.origin.x, screen.origin.x + screen.size.width - size.width);
        let y = (current.origin.y + current.size.height - size.height)
            .clamp(screen.origin.y, screen.origin.y + screen.size.height - size.height);
        return Some(rect(x, y, size.width, size.height));
    }
    let screen = if can_fit(&primary) { primary } else { *screens.iter().find(|s| can_fit(s))? };
    Some(place(screen, size))
}

impl Size {
    fn minimum_content(self) -> NSSize {
        match self {
            Self::Compact => NSSize::new(366., 54.),
            Self::Standard => NSSize::new(418., 60.),
            Self::Large => NSSize::new(500., 76.),
        }
    }
}

#[derive(Clone, Copy)]
struct Layout {
    content: NSSize,
    title: NSRect,
    status: NSRect,
    primary: NSRect,
    secondary: Option<NSRect>,
}

impl Layout {
    fn new(size: Size, heading: NSSize, detail: NSSize, action: NSSize, other: Option<NSSize>) -> Self {
        let base = size.minimum_content();
        let (padding, button_width, button_height): (f64, f64, f64) = match size {
            Size::Compact => (10., 60., 32.),
            Size::Standard => (12., 72., 34.),
            Size::Large => (16., 86., 44.),
        };
        let gap = 4.;
        let primary = button_width.max(action.width.ceil() + gap);
        let secondary = other.map_or(0., |b| button_width.max(b.width.ceil() + gap) + gap);
        let buttons_height =
            button_height.max(action.height.ceil()).max(other.map_or(0., |b| b.height.ceil()));
        // Measure the native labels, including the font AppKit chooses for Hindi.
        let title_height = heading.height.ceil() + 2.;
        let status_height = detail.height.ceil() + 2.;
        let text_height = title_height + status_height + gap;
        let width =
            base.width.max(heading.width.max(detail.width).ceil() + primary + secondary + 3. * padding);
        let height = base.height.max(text_height.max(buttons_height) + 2. * gap);
        let button_x = width - padding - primary - secondary;
        let button_y = ((height - buttons_height) / 2.).floor();
        let text_y = ((height - text_height) / 2.).floor();
        let text_width = button_x - 2. * padding;
        Self {
            content: NSSize::new(width, height),
            title: rect(padding, text_y + status_height + gap, text_width, title_height),
            status: rect(padding, text_y, text_width, status_height),
            primary: rect(button_x, button_y, primary, buttons_height),
            secondary: other
                .map(|_| rect(button_x + primary + gap, button_y, secondary - gap, buttons_height)),
        }
    }
}

fn intrinsic(control: &NSControl) -> NSSize {
    control.cell().map(|cell| cell.cellSize()).unwrap_or_default()
}

struct Panel {
    window: Retained<NSPanel>,
    title: Retained<NSTextField>,
    status: Retained<NSTextField>,
    review: Retained<NSButton>,
    dismiss: Retained<NSButton>,
    stop: Retained<NSButton>,
    target: Retained<Target>,
    last: Option<(Display, bool, Size)>,
    layout: Option<Layout>,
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
        let window = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            place(screen.visibleFrame(), Size::Standard.minimum_content()),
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
        // Restore the position before applying the size chosen on this Mac.
        window.setFrameUsingName_force(&key, true);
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
        content.addSubview(&title);
        let status = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        status.setTextColor(Some(&NSColor::secondaryLabelColor()));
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
        content.addSubview(&review);
        content.addSubview(&dismiss);
        content.addSubview(&stop);
        Some(Self { window, title, status, review, dismiss, stop, target, last: None, layout: None })
    }

    fn show(
        &mut self,
        mtm: MainThreadMarker,
        counts: Display,
        hindi: bool,
        size: Size,
        share: Option<Sharing>,
    ) {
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
        // The independent sharing indicator uses its own standard size.
        let size = if share.is_some() { Size::Standard } else { size };
        let changed = previous != share || self.last != Some((counts, hindi, size));
        if changed {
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
                    "चुने हुए कंप्यूटरों के सभी कार्यस्थलों के कुल आँकड़े"
                } else {
                    "Totals across workspaces on the computers shown"
                })));
            }
            self.dismiss.setToolTip(Some(&NSString::from_str(if hindi {
                "गतिविधि पट्टी बंद करें"
            } else {
                "Turn off the activity strip"
            })));
            let (title_font, status_font, button_font) = match size {
                Size::Compact | Size::Standard => (13., 12., 13.),
                Size::Large => (16., 15., 15.),
            };
            self.title.setFont(Some(&NSFont::boldSystemFontOfSize(title_font)));
            self.status.setFont(Some(&NSFont::systemFontOfSize(status_font)));
            for button in [&self.review, &self.dismiss, &self.stop] {
                button.setFont(Some(&NSFont::systemFontOfSize(button_font)));
            }
            let layout = Layout::new(
                size,
                intrinsic(&self.title),
                intrinsic(&self.status),
                if share.is_some() { intrinsic(&self.stop) } else { intrinsic(&self.review) },
                share.is_none().then(|| intrinsic(&self.dismiss)),
            );
            self.title.setFrame(layout.title);
            self.status.setFrame(layout.status);
            if let Some(secondary) = layout.secondary {
                self.review.setFrame(layout.primary);
                self.dismiss.setFrame(secondary);
            } else {
                self.stop.setFrame(layout.primary);
            }
            self.layout = Some(layout);
            self.last = Some((counts, hindi, size));
        }
        let Some(layout) = self.layout else { return };
        let Some(main) = NSScreen::mainScreen(mtm) else { return };
        let current = self.window.frame();
        let size =
            self.window.frameRectForContentRect(NSRect::new(NSPoint::new(0., 0.), layout.content)).size;
        let screens: Vec<_> = NSScreen::screens(mtm).iter().map(|screen| screen.visibleFrame()).collect();
        let Some(frame) = resized_frame(current, size, &screens, main.visibleFrame()) else {
            self.window.orderOut(None);
            return;
        };
        if frame != current {
            self.window.setFrame_display(frame, true);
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

pub fn render(
    app: &AppHandle,
    visible: bool,
    counts: Display,
    hindi: bool,
    size: Size,
    share: Option<Sharing>,
) {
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
            panel.show(mtm, counts, hindi, size, share);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resizing_keeps_the_top_center_and_fits_the_current_display() {
        let primary = rect(0., 0., 1440., 860.);
        let secondary = rect(-1280., -550., 1280., 760.);
        let compact = Size::Compact.minimum_content();
        let large = Size::Large.minimum_content();
        let old = place(secondary, compact);
        let resized = resized_frame(old, large, &[primary, secondary], primary).unwrap();
        assert_eq!(resized.size, large);
        assert_eq!(resized.origin.x + large.width / 2., old.origin.x + compact.width / 2.);
        assert_eq!(resized.origin.y + large.height, old.origin.y + compact.height);
        assert!(fits(secondary, resized));
        assert!(!fits(primary, resized));
        let at_edge = NSRect::new(secondary.origin, compact);
        assert!(fits(secondary, resized_frame(at_edge, large, &[primary, secondary], primary).unwrap()));
        assert_eq!(resized_frame(old, large, &[primary], primary), Some(place(primary, large)));
        assert!(!fits(primary, rect(f64::NAN, 300., compact.width, compact.height)));
    }

    #[test]
    fn all_presets_leave_room_for_the_full_native_labels_and_controls() {
        let title = NSSize::new(100., 17.);
        let status = NSSize::new(205., 20.);
        let button = NSSize::new(53., 29.);
        let choices = [Size::Compact, Size::Standard, Size::Large];
        let layouts = choices.map(|size| Layout::new(size, title, status, button, Some(button)));
        for pair in layouts.windows(2) {
            assert!(pair[0].content.width < pair[1].content.width);
            assert!(pair[0].content.height < pair[1].content.height);
        }
        let wide_status = NSSize::new(315., 32.);
        let wide_button = NSSize::new(122., 40.);
        for size in choices {
            let layout = Layout::new(size, title, wide_status, button, Some(wide_button));
            let bounds = NSRect::new(NSPoint::new(0., 0.), layout.content);
            let secondary = layout.secondary.unwrap();
            for view in [layout.title, layout.status, layout.primary, secondary] {
                assert!(fits(bounds, view));
            }
            assert!(layout.status.size.width >= wide_status.width);
            assert!(layout.status.size.height >= wide_status.height);
            assert!(layout.status.origin.x + layout.status.size.width < layout.primary.origin.x);
            assert!(layout.primary.origin.x + layout.primary.size.width < secondary.origin.x);
            assert!(secondary.size.width >= wide_button.width);
            assert!(secondary.size.height >= wide_button.height);
        }
    }
}
