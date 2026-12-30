//! Exercise the actual Mac monitor block, including the observers installed alongside it.
//! Link Foundation alone. No NSApplication, system events, accessibility or windows.
#![cfg(target_os = "macos")]

use std::{env, fs, process::Command};

#[test]
fn local_quit_monitor() {
    let dir = env::temp_dir().join(format!("chausar-quit-monitor-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let source = dir.join("monitor.m");
    let exe = dir.join("monitor");
    fs::write(&source, MONITOR).unwrap();
    let compile = Command::new("/usr/bin/clang")
        .args(["-fobjc-arc", "-fno-modules", "-framework", "Foundation", "-I"])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))
        .arg(&source)
        .arg("-o")
        .arg(&exe)
        .status()
        .unwrap();
    let passed = compile.success() && Command::new(&exe).current_dir(&dir).status().unwrap().success();
    fs::remove_dir_all(dir).unwrap();
    assert!(passed);
}

const MONITOR: &str = r#"
#import <AppKit/AppKit.h>
#include <assert.h>

// Supply only the event data the monitor can read. Delivery happens synchronously in this process.
@class Input;
static Input *(^dispatch)(Input *);
static NSEventMask subscribed;
@interface Input : NSObject
@property NSEventType type;
@property NSEventModifierFlags modifierFlags;
@property(copy) NSString *characters;
@property BOOL isARepeat;
@end
@implementation Input
+ (id)addLocalMonitorForEventsMatchingMask:(NSEventMask)mask handler:(Input *(^)(Input *))handler {
    assert(!dispatch);
    subscribed = mask;
    dispatch = handler;
    return dispatch;
}
+ (void)removeMonitor:(id)token {
    assert(token == dispatch);
    dispatch = nil;
}
@end

@interface Session : NSObject
@property BOOL active;
@property(strong) Session *keyWindow;
@property(strong) id modalWindow, attachedSheet, delegate;
@property double systemUptime;
@property(strong) NSAppleEventDescriptor *currentAppleEvent;
+ (Session *)sharedAppleEventManager;
@end
static Session *session;
@implementation Session
+ (Session *)processInfo { return session; }
+ (Session *)sharedAppleEventManager { return session; }
- (NSScreen *)screen { return nil; }
@end

// Keep the real timer, but provide no rendering surface or announcement channel.
@interface Surface : NSObject
@property BOOL visible, hasShadow, ignoresMouseEvents;
@property NSInteger level, collectionBehavior;
@property(strong) id backgroundColor, contentView, font, accessibilityLabel;
@property NSRect frame;
@end
@implementation Surface
+ (id)windowBackgroundColor { return nil; }
+ (id)systemFontOfSize:(CGFloat)size weight:(CGFloat)weight { return nil; }
+ (id)labelWithString:(NSString *)text { return nil; }
+ (id)mainScreen { return [Surface new]; }
- (NSSize)fittingSize { return NSZeroSize; }
- (instancetype)initWithContentRect:(NSRect)frame styleMask:(NSUInteger)style
                            backing:(NSUInteger)backing defer:(BOOL)defer { return [super init]; }
- (instancetype)initWithFrame:(NSRect)frame { return [super init]; }
- (void)addSubview:(id)view {}
- (void)setFrame:(NSRect)frame display:(BOOL)display {}
- (NSRect)visibleFrame { return NSZeroRect; }
- (void)orderFrontRegardless { self.visible = YES; }
- (void)orderOut:(id)sender { self.visible = NO; }
@end

@interface QuitDelegate : NSObject
@end
@implementation QuitDelegate
@end

#define NSAppleEventManager Session
#define NSApp session
#define NSEvent Input
#define NSProcessInfo Session
#define NSPanel Surface
#define NSView Surface
#define NSFont Surface
#define NSColor Surface
#define NSTextField Surface
#define NSScreen Surface
#define NSFontWeightMedium 0
#define NSFloatingWindowLevel 0
#define NSAccessibilityPostNotificationWithUserInfo(...) ((void)0)
#define NSApplicationDidResignActiveNotification @"fixture-deactivated"
#define NSWindowDidResignKeyNotification @"fixture-resigned-key"
#import "quit_guard.m"

static bool openPrompt;
static int choices;
static bool prompt(void) { return openPrompt; }
static bool english(void) { return false; }
static void confirm(void) {
    assert(!openPrompt);
    choices++;
    openPrompt = true;
    chausar_quit_guard_clear(); // Same synchronous cleanup as quit() in lib.rs.
}

static bool consumed(NSEventType type, NSEventModifierFlags flags, NSString *key, bool repeat) {
    assert(subscribed & (1ULL << type));
    Input *event = [Input new];
    event.type = type;
    event.modifierFlags = flags;
    event.characters = key;
    event.isARepeat = repeat;
    Input *result = dispatch(event);
    assert(!result || result == event);
    return !result;
}

static void press(bool repeat) {
    assert(consumed(NSEventTypeKeyDown, NSEventModifierFlagCommand, @"q", repeat));
}

static void fresh_pair(void) {
    int before = choices;
    press(true);
    assert(!timer);
    press(false);
    assert(timer.valid && hint.visible && choices == before);
    session.systemUptime += 0.125;
    assert(consumed(NSEventTypeKeyDown, NSEventModifierFlagCommand, @"Q", false));
    assert(!timer && !hint.visible && choices == before + 1 && openPrompt);
    press(false);
    press(true);
    assert(!timer && choices == before + 1);
    openPrompt = false;
}

static void deadlines(void) {
    session.systemUptime = 100;
    press(false);
    NSTimer *first = timer;
    for (int i = 1; i <= 64; i++) {
        session.systemUptime = 100 + i / 32.0;
        press(true);
        assert(timer == first && first.valid && !choices);
    }
    // A busy main loop may not yet have delivered expiry. The deadline itself must still win.
    press(false);
    assert(!first.valid && timer.valid && !choices);
    session.systemUptime = 103.999;
    press(false);
    assert(choices == 1 && openPrompt && !timer);
    openPrompt = false;
    press(false);
    [timer fire];
    assert(!timer && !hint.visible);
    fresh_pair();
}

static void interruptions(void) {
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    for (NSString *name in @[NSApplicationDidResignActiveNotification, NSWindowDidResignKeyNotification]) {
        press(false);
        NSTimer *old = timer;
        id source = [name isEqual:NSWindowDidResignKeyNotification] ? session.keyWindow : session;
        [center postNotificationName:name object:source];
        assert(!old.valid);
        fresh_pair();
    }
    for (NSNumber *type in @[@(NSEventTypeLeftMouseDown), @(NSEventTypeRightMouseDown),
                             @(NSEventTypeOtherMouseDown)]) {
        press(false);
        assert(!consumed(type.unsignedIntegerValue, 0, nil, false));
        fresh_pair();
    }
    for (NSNumber *extra in @[@(NSEventModifierFlagShift), @(NSEventModifierFlagControl),
                              @(NSEventModifierFlagOption)]) {
        press(false);
        assert(!consumed(NSEventTypeKeyDown, NSEventModifierFlagCommand | extra.unsignedIntegerValue,
                         @"q", false));
        fresh_pair();
    }
    press(false);
    assert(!consumed(NSEventTypeKeyDown, NSEventModifierFlagCommand, @"w", false));
    fresh_pair();
    press(false);
    assert(!consumed(NSEventTypeKeyDown, 0, @"q", false));
    fresh_pair();
    press(false);
    session.active = false;
    assert(!consumed(NSEventTypeKeyDown, NSEventModifierFlagCommand, @"q", false));
    session.active = true;
    fresh_pair();
}

static void dialogs(void) {
    for (int kind = 0; kind < 3; kind++) {
        int before = choices;
        press(false);
        // A menu choice or a different native dialog can intervene between presses.
        if (kind == 0) openPrompt = true;
        if (kind == 1) session.modalWindow = [NSObject new];
        if (kind == 2) session.keyWindow.attachedSheet = [NSObject new];
        press(false);
        press(true);
        assert(!timer && choices == before);
        openPrompt = false;
        session.modalWindow = nil;
        session.keyWindow.attachedSheet = nil;
        fresh_pair();
    }
}

static void system_quit(void) {
    id<NSApplicationDelegate> delegate = session.delegate;
    int before = choices;
    for (NSNumber *reason in @[@(kAEShutDown), @(kAERestart), @(kAELogOut), @(kAEReallyLogOut)]) {
        session.currentAppleEvent = [NSAppleEventDescriptor appleEventWithEventClass:kCoreEventClass
            eventID:kAEQuitApplication targetDescriptor:nil returnID:kAutoGenerateReturnID
            transactionID:kAnyTransactionID];
        [session.currentAppleEvent setParamDescriptor:[NSAppleEventDescriptor descriptorWithTypeCode:reason.unsignedIntValue]
                                          forKeyword:kAEQuitReason];
        assert([delegate applicationShouldTerminate:(id)session] == NSTerminateNow);
        assert(choices == before);
    }
    session.currentAppleEvent = nil;
    assert([delegate applicationShouldTerminate:(id)session] == NSTerminateCancel);
    assert(choices == before + 1 && openPrompt);
    openPrompt = false;
}

int main(void) {
    @autoreleasepool {
        session = [Session new];
        session.active = YES;
        session.delegate = [QuitDelegate new];
        session.keyWindow = [Session new];
        chausar_quit_guard_install(prompt, english, confirm);
        deadlines();
        interruptions();
        dialogs();
        system_quit();
        press(false);
        NSTimer *old = timer;
        chausar_quit_guard_close();
        assert(!dispatch && !old.valid && !timer);
        assert([session.delegate applicationShouldTerminate:(id)session] == NSTerminateNow);
        chausar_quit_guard_install(prompt, english, confirm);
        fresh_pair();
        chausar_quit_guard_close();
    }
}
"#;
