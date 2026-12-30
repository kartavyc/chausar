// In-process AppKit driver for packaged_tray.py. No posted events or Accessibility.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Carbon/Carbon.h>
#import <WebKit/WebKit.h>
#import <objc/runtime.h>
#include <sys/stat.h>

static void require(BOOL ok, const char *message) {
    if (!ok) {
        fprintf(stderr, "packaged tray: %s\n", message);
        _exit(2);
    }
}

// Neither process may look at other apps, capture pixels or monitor input.
// The engine checks Accessibility trust before starting its keyboard tap.
static bool unavailable(void) { return false; }
static CFArrayRef noWindows(__unused CGWindowListOption options, __unused CGWindowID window) {
    return CFArrayCreate(NULL, NULL, 0, &kCFTypeArrayCallBacks);
}
static OSStatus noShortcut(__unused UInt32 key, __unused UInt32 flags, __unused EventHotKeyID hotkey,
                           __unused EventTargetRef target, __unused OptionBits options,
                           __unused EventHotKeyRef *out) {
    return eventHotKeyExistsErr;
}
// The Mac picker creates a private selection directory before starting
// screencapture. Detect even a transient attempt. The sandbox also denies exec.
static int checkDirectory(const char *path, mode_t mode) {
    require(!strstr(path, "/chausar-area-"), "native screen picker started");
    return mkdir(path, mode);
}
static SInt32 fallback(CFTimeInterval, CFOptionFlags, CFURLRef, CFURLRef, CFURLRef, CFStringRef,
                       CFStringRef, CFStringRef, CFStringRef, CFStringRef, CFOptionFlags *);
__attribute__((used, section("__DATA,__interpose")))
static const struct { const void *stub, *original; } guards[] = {
    {fallback, CFUserNotificationDisplayAlert}, {checkDirectory, mkdir},
    {noShortcut, RegisterEventHotKey}, {unavailable, AXIsProcessTrusted},
    {unavailable, CGPreflightScreenCaptureAccess}, {noWindows, CGWindowListCopyWindowInfo},
};

static NSString *directory, *primary, *target;
static NSStatusItem *status;
static NSWindow *desk;
static NSMenu *tray;
static NSMutableArray<WKWebView *> *pages;
static BOOL stale, quitting;
static NSString *file(NSString *name) { return [directory stringByAppendingPathComponent:name]; }
static BOOL exists(NSString *name) { return [NSFileManager.defaultManager fileExistsAtPath:file(name)]; }
static void mark(NSString *name) {
    require([@"" writeToFile:file(name) atomically:YES encoding:NSUTF8StringEncoding error:nil], "marker");
}
static IMP replace(Class type, SEL selector, id block) {
    Method method = class_getInstanceMethod(type, selector);
    require(method != NULL, "missing AppKit method");
    IMP original = method_getImplementation(method);
    class_replaceMethod(type, selector, imp_implementationWithBlock(block), method_getTypeEncoding(method));
    return original;
}

static BOOL (*policyForProof)(NSApplication *, SEL, NSApplicationActivationPolicy);
static void isolate(void) {
    replace(NSApplication.class, @selector(activateIgnoringOtherApps:), ^(__unused id app, __unused BOOL flag) {});
    policyForProof = (void *)replace(NSApplication.class, @selector(setActivationPolicy:), ^BOOL(__unused id app, __unused NSInteger policy) {
        return NO;
    });
    if (@available(macOS 14.0, *)) replace(NSApplication.class, @selector(activate), ^(__unused id app) {});
    static void (*order)(NSWindow *, SEL, NSWindowOrderingMode, NSInteger);
    order = (void *)replace(NSWindow.class, @selector(orderWindow:relativeTo:),
        ^(NSWindow *window, NSWindowOrderingMode mode, NSInteger relative) {
            window.alphaValue = 0;
            window.ignoresMouseEvents = YES;
            order(window, @selector(orderWindow:relativeTo:), mode, relative);
        });
}

// tray-icon attaches its real NSMenu only during the status button click.
// Let its own target handle a local mouseDown, stopping before the system
// menu tracking loop. Dispatch each row on that very menu via AppKit.
static void observeMenu(void) {
    static NSStatusItem *(*create)(NSStatusBar *, SEL, CGFloat);
    create = (void *)replace(NSStatusBar.class, @selector(statusItemWithLength:),
        ^NSStatusItem *(NSStatusBar *bar, CGFloat length) {
            require(!status, "duplicate status item");
            status = create(bar, @selector(statusItemWithLength:), length);
            status.visible = NO;
            return status;
        });
    replace(NSStatusBarButton.class, @selector(performClick:), ^(NSStatusBarButton *button, __unused id sender) {
        require(button == status.button && status.menu && !tray, "unexpected tray popup");
        tray = status.menu;
    });
    replace(object_getClass(NSEvent.class), @selector(mouseLocation), ^NSPoint(__unused id type) {
        return NSZeroPoint;
    });
}

static void openMenu(void) {
    NSStatusBarButton *button = status.button;
    require([button.toolTip isEqual:@"Chausar"] && button.image, "missing Chausar status icon");
    for (NSView *child in button.subviews) {
        if (![child isKindOfClass:NSClassFromString(@"TaoTrayTarget")]) continue;
        require(child.window && child.window.windowNumber > 0, "no tray target window");
        NSEvent *down = [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:NSZeroPoint
            modifierFlags:0 timestamp:0 windowNumber:child.window.windowNumber context:nil
            eventNumber:0 clickCount:1 pressure:1];
        require(down.window == child.window, "wrong event window");
        [child mouseDown:down];
    }
    require(tray && tray != NSApp.mainMenu && [tray itemWithTitle:@"Quit Chausar"].enabled, "wrong menu");
}

static void click(NSMenu *menu, NSString *title) {
    NSMenuItem *row = [menu itemWithTitle:title];
    require(row.enabled && !row.hidden && row.action && !row.submenu, "missing or disabled menu action");
    [menu performActionForItemAtIndex:[menu indexOfItem:row]];
}

static void observePages(void) {
    pages = [NSMutableArray array];
    NSString *script = [NSString stringWithContentsOfFile:file(@"observe.js") encoding:NSUTF8StringEncoding error:nil];
    require(script.length > 0, "missing observer");
    static WKNavigation *(*load)(WKWebView *, SEL, NSURLRequest *);
    load = (void *)replace(WKWebView.class, @selector(loadRequest:), ^WKNavigation *(WKWebView *view, NSURLRequest *request) {
        require([request.URL.scheme isEqual:@"tauri"] && [request.URL.host isEqual:@"localhost"], "non-local page");
        require(![pages containsObject:view] && pages.count < 3, "duplicate webview or navigation");
        [pages addObject:view];
        WKUserScript *observer = [[WKUserScript alloc] initWithSource:script
            injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:YES];
        [view.configuration.userContentController addUserScript:observer];
        return load(view, @selector(loadRequest:), request);
    });
}

// A parentless Tauri dialog goes to the system notification service, not
// an NSAlert. Check the actual request at that boundary and suppress its UI.
static SInt32 fallback(__unused CFTimeInterval timeout, __unused CFOptionFlags flags,
                       __unused CFURLRef icon, __unused CFURLRef sound, __unused CFURLRef locale,
                       CFStringRef title, CFStringRef message, CFStringRef button, CFStringRef other,
                       CFStringRef third, CFOptionFlags *answer) {
    @autoreleasepool {
        BOOL stop = [(__bridge NSString *)title isEqual:@"Check computer control"];
        NSString *expected = stop
            ? @"Could not confirm the stop. Check Computer control in Settings on this computer."
            : @"This session changed or could not be opened. Check the tray again.";
        require((stop || [(__bridge NSString *)title isEqual:@"Computer use"]) &&
                [(__bridge NSString *)message isEqual:expected] && [(__bridge NSString *)button isEqual:@"OK"] &&
                !other && !third && answer, "wrong fallback dialog");
        dispatch_async(dispatch_get_main_queue(), ^{
            require(stale, "unexpected session alert");
            stale = NO;
            mark(stop ? @"old-stop-refused" : @"dismissed");
        });
        *answer = kCFUserNotificationDefaultResponse;
        return 0;
    }
}

static void observeQuit(void) {
    static NSModalResponse (*modal)(NSAlert *, SEL);
    modal = (void *)replace(NSAlert.class, @selector(runModal), ^NSModalResponse(NSAlert *alert) {
        require(quitting && !exists(@"confirmed") && [alert.messageText isEqual:@"Quit Chausar"] &&
                [[alert.buttons valueForKey:@"title"] isEqual:@[@"Cancel", @"Keep work running", @"Stop server"]],
                "wrong quit choices");
        // AppKit may enter the modal run loop before it attaches the window.
        NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 3;
        NSTimer *timer = [NSTimer timerWithTimeInterval:0.05 repeats:YES block:^(NSTimer *tick) {
            require(!NSApp.active, "unexpected activation in quit dialog");
            if (!NSApp.modalWindow && NSProcessInfo.processInfo.systemUptime < deadline) return;
            require(NSApp.modalWindow && NSApp.modalWindow == alert.window, "wrong modal");
            [tick invalidate];
            [alert.buttons.lastObject performClick:nil];
        }];
        [NSRunLoop.mainRunLoop addTimer:timer forMode:NSModalPanelRunLoopMode];
        NSModalResponse result = modal(alert, @selector(runModal));
        [timer invalidate];
        mark(@"confirmed");
        return result;
    });
}

static BOOL inspecting;
static void inspect(NSUInteger index, void (^ready)(void)) {
    if (pages.count <= index || !pages[index].window.visible || pages[index].loading) return;
    inspecting = YES;
    [pages[index] evaluateJavaScript:@"window.trayObservation?.()" completionHandler:^(NSDictionary *r, NSError *error) {
        inspecting = NO;
        require(!error && r, "missing document observer");
        require(![r[@"reload"] boolValue], "unexpected reload");
        require([r[@"captures"] isEqual:@0], "screen selection requested");
        require([r[@"visits"] intValue] <= (index ? 1 : 0), "duplicate or unexpected navigation");
        if (![r[@"engine"] boolValue] || ![r[@"consumed"] boolValue]) return;
        require([r[@"tray"] boolValue] == (index != 0), "wrong window kind");
        if (index == 0 && (![r[@"desk"] boolValue] || ![r[@"workspace"] isEqual:primary])) return;
        if (index == 1 && !exists(@"released") && ![r[@"paused"] boolValue]) return;
        if (index == 1 && (![r[@"session"] boolValue] || ![r[@"workspace"] isEqual:target])) return;
        if (index == 2 && ![r[@"question"] boolValue]) return;
        NSArray *paths = @[@"/", @"/settings/computer", @"/chat/new"];
        require([r[@"path"] isEqual:paths[index]] && [r[@"visits"] intValue] == (index ? 1 : 0),
                "wrong destination or navigation count");
        fprintf(stderr, "tray %s visits=%d picker requests=%d\n", [paths[index] UTF8String],
                [r[@"visits"] intValue], [r[@"captures"] intValue]);
        ready();
    }];
}

static void step(void) {
    static enum { Starting, Close, Hidden, Reopen, Opened, Session, Hold, Stale, Ask, Question, Verify,
                  HoldStop, StopOne, Stopped, Quit } phase;
    static NSMenuItem *oldStop;
    static NSTimeInterval settled;
    static NSUInteger next;
    require(!NSApp.active, "unexpected activation");
    if (inspecting || quitting) return;
    NSWindow *main = pages.firstObject.window;
    require(!desk || (main == desk && [NSApp.windows containsObject:desk]), "main window replaced");
    NSMenuItem *sessions = [tray itemWithTitle:@"Computer use sessions"];
    NSMenuItem *empty = [tray itemWithTitle:@"No active computer use sessions"];
    NSString *row = @"Session 1 · Handed to you";
    switch (phase) {
        case Starting:
            if (!main.visible || !status) return;
            if (!tray) { desk = main; openMenu(); }
            if (empty.enabled && [empty.submenu itemWithTitle:@"Refresh sessions"].enabled)
                inspect(0, ^{ mark(@"opened"); phase = Close; });
            break;
        case Close:
            if (!exists(@"close")) return;
            target = [NSString stringWithContentsOfFile:file(@"workspace") encoding:NSUTF8StringEncoding error:nil];
            require(target.length && ![target isEqual:primary], "missing target");
            phase = Hidden;
            [main performClose:nil];
            break;
        case Hidden:
            if (main.visible) return;
            mark(@"hidden");
            phase = Reopen;
            break;
        case Reopen:
            require(main && !main.visible, "desk did not stay hidden");
            if (!exists(@"open")) return;
            phase = Opened;
            click(tray, @"Open Chausar");
            break;
        case Opened:
            require(pages.count == 1, "Open created another window");
            inspect(0, ^{ mark(@"reopened"); phase = Session; });
            break;
        case Session:
            if (!sessions.enabled || ![sessions.submenu itemWithTitle:row]) return;
            require(sessions.submenu.numberOfItems == 3, "unexpected sessions");
            require([sessions.submenu itemWithTitle:@"Stop session 1"].enabled, "missing stop action");
            phase = Hold;
            click(sessions.submenu, row);
            break;
        case Hold: {
            inspect(1, ^{
                mark(@"session-routed");
                // Like a tracked menu, keep this row on the main thread
                // until the engine has ended the handover. No poll can
                // replace the item between release and the second click.
                NSMenuItem *held = [sessions.submenu itemWithTitle:row];
                require(held.enabled, "no row to hold");
                mark(@"row-held");
                for (int n = 0; n < 500 && !exists(@"released"); n++) usleep(10000);
                require(exists(@"released") && held.menu == sessions.submenu, "release timeout");
                stale = YES;
                phase = Stale;
                click(held.menu, row);
            });
            break;
        }
        case Stale:
            require(pages.count == 2, "stale row opened a window");
            if (!exists(@"dismissed") || !empty.enabled) return;
            require(empty.submenu.numberOfItems == 1 && [empty.submenu itemWithTitle:@"Refresh sessions"].enabled,
                    "stale row still present");
            mark(@"stale-rejected");
            phase = Ask;
            break;
        case Ask:
            phase = Question;
            click(tray, @"Ask about screen…");
            break;
        case Question:
            inspect(2, ^{
                mark(@"question-ready");
                settled = NSProcessInfo.processInfo.systemUptime + 2;
                phase = Verify;
            });
            break;
        case Verify:
            if (NSProcessInfo.processInfo.systemUptime < settled) return;
            // The released session no longer offers Hand back. Check the
            // same settings address and workspace in the final pass.
            inspect(next, ^{
                if (++next == 3) { mark(@"routes-verified"); phase = HoldStop; }
            });
            break;
        case HoldStop:
            if (!sessions.enabled || ![sessions.submenu itemWithTitle:row]) return;
            oldStop = [sessions.submenu itemWithTitle:@"Stop session 1"];
            require(oldStop.enabled, "missing stop for handover");
            mark(@"stop-held");
            // The menu looks identical after a replacement in the same workspace.
            for (int n = 0; n < 500 && !exists(@"replaced"); n++) usleep(10000);
            require(exists(@"replaced") && oldStop.menu == sessions.submenu, "replacement timeout");
            stale = YES;
            phase = StopOne;
            click(oldStop.menu, @"Stop session 1");
            break;
        case StopOne:
            if (!exists(@"stop-current") || !sessions.enabled || ![sessions.submenu itemWithTitle:row]) return;
            if ([sessions.submenu itemWithTitle:@"Stop session 1"] == oldStop) return;
            phase = Stopped;
            click(sessions.submenu, @"Stop session 1");
            break;
        case Stopped:
            if (!empty.enabled) return;
            require(pages.count == 3 && empty.submenu.numberOfItems == 1, "stop opened a page or kept a row");
            mark(@"session-stopped");
            phase = Quit;
            break;
        case Quit:
            if (!exists(@"quit")) return;
            quitting = YES;
            // AppKit can implicitly activate a UI agent when starting a modal.
            // Prevent the isolated test process from stealing desktop focus.
            require(policyForProof(NSApp, @selector(setActivationPolicy:), NSApplicationActivationPolicyProhibited),
                    "could not keep the quit panel in the background");
            click(tray, @"Quit Chausar");
            break;
    }
}

__attribute__((constructor)) static void install(void) {
    unsetenv("DYLD_INSERT_LIBRARIES");
    @autoreleasepool {
        NSDictionary *env = NSProcessInfo.processInfo.environment;
        directory = env[@"HOME"];
        char path[PATH_MAX];
        require(realpath(NSProcessInfo.processInfo.arguments.firstObject.fileSystemRepresentation, path) != NULL, "clone path");
        NSString *exe = @(path);
        NSString *base = file(@"Proof.app/Contents/MacOS");
        require([directory hasPrefix:@"/private/tmp/tray-proof-"] && [env[@"TRAY_ID"] hasPrefix:@"test.t"] &&
                [exe.stringByDeletingLastPathComponent isEqual:base], "not the isolated clone");
        if ([exe isEqual:env[@"TEST_CLI"]]) {
            mark(@"guarded");
            return;
        }
        require([exe.lastPathComponent isEqual:@"chausar-desktop"] &&
                [NSBundle.mainBundle.bundleIdentifier isEqual:env[@"TRAY_ID"]], "wrong desktop identifier");
        primary = env[@"PRIMARY_WS"];
        isolate();
        observeMenu();
        observePages();
        observeQuit();
        dispatch_async(dispatch_get_main_queue(), ^{
            [NSTimer scheduledTimerWithTimeInterval:0.05 repeats:YES block:^(__unused NSTimer *timer) { step(); }];
        });
    }
}
