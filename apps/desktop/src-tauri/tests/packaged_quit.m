// Loaded only into the disposable, ad-hoc test copy by packaged_quit.py.
// Exercise AppKit objects on their owning thread. No event posting or Accessibility.
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <objc/runtime.h>

static void require(BOOL condition, const char *message) {
    if (!condition) {
        fprintf(stderr, "packaged quit: %s\n", message);
        _exit(2);
    }
}

// Do not take a system shortcut, even when the real desktop is not running.
static OSStatus noShortcut(__unused UInt32 key, __unused UInt32 flags, __unused EventHotKeyID hotkey,
                           __unused EventTargetRef target, __unused OptionBits options,
                           __unused EventHotKeyRef *out) {
    return eventHotKeyExistsErr;
}
__attribute__((used, section("__DATA,__interpose")))
static const struct { const void *stub, *original; } shortcut = {noShortcut, RegisterEventHotKey};

static IMP replace(Class type, SEL selector, id block) {
    Method method = class_getInstanceMethod(type, selector);
    require(method != NULL, "missing AppKit method");
    return method_setImplementation(method, imp_implementationWithBlock(block));
}

static NSString *directory;
static NSString *answer;
static NSWindow *desk;
static BOOL (*policyForProof)(NSApplication *, SEL, NSApplicationActivationPolicy);

static void mark(NSString *name) {
    NSString *path = [directory stringByAppendingPathComponent:name];
    require([@"" writeToFile:path atomically:YES encoding:NSUTF8StringEncoding error:nil], "marker");
}

static BOOL requested(NSString *name) {
    return unlink([directory stringByAppendingPathComponent:name].fileSystemRepresentation) == 0;
}

static void menu_quit(void) {
    NSMenu *menu = NSApp.mainMenu.itemArray.firstObject.submenu;
    NSInteger index = [menu indexOfItemWithTitle:@"Quit Chausar"];
    require(index >= 0, "missing Quit menu item");
    [menu performActionForItemAtIndex:index];
}

#ifdef TEST_NATIVE_SOURCE
#import "../src/quit_guard.m"
#endif

static BOOL has_webview(NSView *view) {
    if ([view isKindOfClass:NSClassFromString(@"WKWebView")]) return YES;
    for (NSView *child in view.subviews) if (has_webview(child)) return YES;
    return NO;
}

static void step(void) {
    require(!NSApp.active, "unexpected activation");
    if (!desk) {
        for (NSWindow *window in NSApp.windows) {
            if (window.visible && (window.styleMask & NSWindowStyleMaskClosable) &&
                has_webview(window.contentView)) {
#ifdef TEST_NATIVE_SOURCE
                install_system_quit(NSApp.delegate, menu_quit);
#endif
                desk = window;
                mark(@"opened");
                break;
            }
        }
        return;
    }

    static BOOL closing, reopening;
    if (requested(@"close")) {
        require(desk.visible, "main not visible before close");
        closing = YES;
        [desk performClose:nil];
    }
    if (closing && !desk.visible) {
        require([NSApp.windows containsObject:desk], "close destroyed the main window");
        closing = NO;
        mark(@"hidden");
    }
    if (requested(@"reopen")) {
        require(!desk.visible, "main did not stay hidden");
        reopening = YES;
        [NSApp.delegate applicationShouldHandleReopen:NSApp hasVisibleWindows:NO];
    }
    if (reopening && desk.visible) {
        reopening = NO;
        mark(@"reopened");
    }
    for (NSString *button in @[@"Cancel", @"Keep work running", @"Stop server"]) {
        if (!requested(button)) continue;
        require(!answer && (desk.visible == [button isEqual:@"Stop server"]), "unexpected quit or visibility");
        // As in the tray proof, keep the test panel from activating its process.
        require(NSApp.activationPolicy == NSApplicationActivationPolicyProhibited ||
                policyForProof(NSApp, @selector(setActivationPolicy:), NSApplicationActivationPolicyProhibited),
                "could not keep the quit panel in the background");
        answer = button;
        if ([answer isEqual:@"Keep work running"]) menu_quit();
        else [NSApp terminate:nil];
    }
}

__attribute__((constructor)) static void install(void) {
    unsetenv("DYLD_INSERT_LIBRARIES");
    @autoreleasepool {
        directory = NSBundle.mainBundle.bundlePath.stringByDeletingLastPathComponent;
        NSString *bundle = NSBundle.mainBundle.bundleIdentifier;
        require([bundle hasPrefix:@"test.q"] &&
                [bundle isEqual:NSProcessInfo.processInfo.environment[@"QUIT_ID"]] &&
                [directory isEqual:NSProcessInfo.processInfo.environment[@"HOME"]],
                "only the isolated test bundle may run this driver");

        // Keep the test non-interactive. Preserve actual visibility and ordering transitions.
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

        static NSModalResponse (*modal)(NSAlert *, SEL);
        modal = (void *)replace(NSAlert.class, @selector(runModal), ^NSModalResponse(NSAlert *alert) {
            NSArray *titles = [alert.buttons valueForKey:@"title"];
            require(answer && [alert.messageText isEqual:@"Quit Chausar"] &&
                    [titles isEqual:@[@"Cancel", @"Keep work running", @"Stop server"]],
                    "unrequested dialog or wrong quit choices");
            NSButton *button = alert.buttons[[titles indexOfObject:answer]];
            // The modal loop may start before AppKit attaches the alert.
            NSTimeInterval deadline = NSProcessInfo.processInfo.systemUptime + 3;
            NSTimer *click = [NSTimer timerWithTimeInterval:0.05 repeats:YES block:^(NSTimer *timer) {
                require(!NSApp.active, "unexpected activation in quit dialog");
                if (!NSApp.modalWindow && NSProcessInfo.processInfo.systemUptime < deadline) return;
                require(NSApp.modalWindow && NSApp.modalWindow == alert.window, "wrong modal window");
                [timer invalidate];
                [button performClick:nil];
            }];
            [NSRunLoop.mainRunLoop addTimer:click forMode:NSModalPanelRunLoopMode];
            NSModalResponse result = modal(alert, @selector(runModal));
            [click invalidate];
            mark([answer stringByAppendingString:@".chosen"]);
            answer = nil;
            return result;
        });
        dispatch_async(dispatch_get_main_queue(), ^{
            [NSTimer scheduledTimerWithTimeInterval:0.05 repeats:YES block:^(__unused NSTimer *timer) { step(); }];
        });
    }
}
