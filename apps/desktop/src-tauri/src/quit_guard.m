// Guard the app-local shortcut and route ordinary AppKit quit requests to the same decision.
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#include "quit_guard.h"

static void (*request_quit)(void);

// AppKit's terminate: (including Dock Quit) otherwise skips Tauri's exit
// request and goes straight to applicationWillTerminate:. Cancel that native
// exit and let the same asynchronous choice as the menu call app.exit(0).
static NSApplicationTerminateReply should_terminate(__unused id self, __unused SEL command,
                                                    __unused NSApplication *app) {
    NSAppleEventDescriptor *event = NSAppleEventManager.sharedAppleEventManager.currentAppleEvent;
    // Let session shutdown, restart and logout proceed without a second dialog.
    if (!request_quit) return NSTerminateNow;
    if (event.eventID == kAEQuitApplication) {
        switch ([event paramDescriptorForKeyword:kAEQuitReason].typeCodeValue) {
            case kAEShutDown:
            case kAERestart:
            case kAELogOut:
            case kAEReallyLogOut:
                return NSTerminateNow;
        }
    }
    request_quit();
    return NSTerminateCancel;
}

static void install_system_quit(id delegate, void (*confirm)(void)) {
    request_quit = confirm;
    SEL selector = @selector(applicationShouldTerminate:);
    // Tao owns the delegate. Supply only the missing optional method, never
    // override an existing implementation (including one on a superclass).
    if (!delegate || [delegate respondsToSelector:selector]) return;
    struct objc_method_description method =
        protocol_getMethodDescription(@protocol(NSApplicationDelegate), selector, NO, YES);
    if (method.types) class_addMethod([delegate class], selector, (IMP)should_terminate, method.types);
}

static QuitGuard guard;
static id monitor;
static id deactivated;
static id lost_key_window;
static NSPanel *hint;
static NSTimer *timer;

void chausar_quit_guard_clear(void) {
    quit_guard_reset(&guard);
    [timer invalidate];
    timer = nil;
    if (hint.visible) [hint orderOut:nil];
}

static void show_hint(bool hindi) {
    NSString *text = hindi ? @"Chausar बंद करने के लिए ⌘Q फिर दबाएँ।"
                           : @"Press ⌘Q again to quit Chausar.";
    NSString *announcement = hindi ? @"Chausar बंद करने के लिए कमांड क्यू फिर दबाएँ।"
                                   : @"Press Command Q again to quit Chausar.";
    if (!hint) {
        hint = [[NSPanel alloc] initWithContentRect:NSZeroRect
                                          styleMask:NSWindowStyleMaskNonactivatingPanel
                                            backing:NSBackingStoreBuffered
                                              defer:NO];
        hint.level = NSFloatingWindowLevel;
        hint.ignoresMouseEvents = YES;
        hint.backgroundColor = NSColor.windowBackgroundColor;
        hint.hasShadow = YES;
        hint.collectionBehavior = NSWindowCollectionBehaviorMoveToActiveSpace |
                                  NSWindowCollectionBehaviorFullScreenAuxiliary;
    }
    NSTextField *label = [NSTextField labelWithString:text];
    label.font = [NSFont systemFontOfSize:15 weight:NSFontWeightMedium];
    label.accessibilityLabel = announcement;
    NSSize size = label.fittingSize;
    label.frame = NSMakeRect(16, 12, size.width, size.height);
    NSRect frame = NSMakeRect(0, 0, size.width + 32, size.height + 24);
    NSView *content = [[NSView alloc] initWithFrame:frame];
    [content addSubview:label];
    NSScreen *screen = NSApp.keyWindow.screen ?: NSScreen.mainScreen;
    if (screen) {
        NSRect area = screen.visibleFrame;
        frame.origin = NSMakePoint(NSMidX(area) - frame.size.width / 2, NSMaxY(area) - frame.size.height - 24);
        [hint setFrame:frame display:NO];
        hint.contentView = content;
        [hint orderFrontRegardless];
    }
    NSAccessibilityPostNotificationWithUserInfo(NSApp, NSAccessibilityAnnouncementRequestedNotification, @{
        NSAccessibilityAnnouncementKey: announcement,
        NSAccessibilityPriorityKey: @(NSAccessibilityPriorityHigh),
    });
    [timer invalidate];
    timer = [NSTimer timerWithTimeInterval:QUIT_GUARD_SECONDS repeats:NO block:^(__unused NSTimer *expired) {
        chausar_quit_guard_clear();
    }];
    [NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes];
}

void chausar_quit_guard_install(bool (*prompt_open)(void), bool (*hindi)(void), void (*confirm)(void)) {
    install_system_quit(NSApp.delegate, confirm);
    NSEventMask events = NSEventMaskKeyDown | NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown |
                         NSEventMaskOtherMouseDown;
    monitor = [NSEvent addLocalMonitorForEventsMatchingMask:events handler:^NSEvent *(NSEvent *event) {
        NSEventModifierFlags modifiers = event.modifierFlags & (NSEventModifierFlagCommand |
            NSEventModifierFlagControl | NSEventModifierFlagOption | NSEventModifierFlagShift);
        if (!NSApp.active || event.type != NSEventTypeKeyDown || modifiers != NSEventModifierFlagCommand ||
            ![event.characters.lowercaseString isEqualToString:@"q"]) {
            chausar_quit_guard_clear();
            return event;
        }
        // Consume the shortcut while the existing quit prompt or another native dialog owns input.
        if (prompt_open() || NSApp.modalWindow || NSApp.keyWindow.attachedSheet) {
            chausar_quit_guard_clear();
            return nil;
        }
        switch (quit_guard_press(&guard, NSProcessInfo.processInfo.systemUptime, event.isARepeat)) {
            case QuitGuardIgnore: break;
            case QuitGuardHint: show_hint(hindi()); break;
            case QuitGuardConfirm: confirm(); break;
        }
        return nil;
    }];
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    deactivated = [center addObserverForName:NSApplicationDidResignActiveNotification object:NSApp queue:nil
                                 usingBlock:^(__unused NSNotification *note) { chausar_quit_guard_clear(); }];
    lost_key_window = [center addObserverForName:NSWindowDidResignKeyNotification object:nil queue:nil
                                     usingBlock:^(__unused NSNotification *note) { chausar_quit_guard_clear(); }];
}

void chausar_quit_guard_close(void) {
    request_quit = NULL;
    if (monitor) [NSEvent removeMonitor:monitor];
    monitor = nil;
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    if (deactivated) [center removeObserver:deactivated];
    if (lost_key_window) [center removeObserver:lost_key_window];
    deactivated = nil;
    lost_key_window = nil;
    chausar_quit_guard_clear();
    hint = nil;
}
