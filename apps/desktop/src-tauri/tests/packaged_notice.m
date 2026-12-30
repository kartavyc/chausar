// Injected only into the private ad-hoc copy. No input events, Accessibility,
// system notification center or windows belonging to another process.
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <UserNotifications/UserNotifications.h>
#import <WebKit/WebKit.h>
#import <objc/runtime.h>

static void require(BOOL ok, const char *why) {
    if (!ok) {
        fprintf(stderr, "packaged notice: %s\n", why);
        _exit(2);
    }
}

static OSStatus noShortcut(__unused UInt32 key, __unused UInt32 flags, __unused EventHotKeyID hotkey,
                           __unused EventTargetRef target, __unused OptionBits options,
                           __unused EventHotKeyRef *out) {
    return eventHotKeyExistsErr;
}
__attribute__((used, section("__DATA,__interpose")))
static const struct { const void *stub, *original; } shortcut = {noShortcut, RegisterEventHotKey};

static IMP replace(Class type, SEL selector, id block) {
    Method method = class_getInstanceMethod(type, selector);
    require(method != NULL, "missing method");
    return method_setImplementation(method, imp_implementationWithBlock(block));
}

static NSString *directory;
static BOOL answered;
static WKWebView *mainView;

// The real packaged delegate sees only the default action and opaque key.
// Supply it synchronously at installation, before Tauri sets up the engine.
@interface TestResponse : NSObject
@property(nonatomic, strong) UNNotificationRequest *request;
@end
@implementation TestResponse
- (id)notification { return self; }
- (NSString *)actionIdentifier { return UNNotificationDefaultActionIdentifier; }
@end

@interface TestCenter : NSObject
@end
@implementation TestCenter
- (void)setDelegate:(id<UNUserNotificationCenterDelegate>)delegate {
    require(!answered && !mainView && [NSStringFromClass(delegate.class) isEqual:@"ChausarNotices"],
            "unexpected delegate or late callback");
    TestResponse *response = [TestResponse new];
    NSString *key = NSProcessInfo.processInfo.environment[@"NOTICE_KEY"];
    response.request = [UNNotificationRequest requestWithIdentifier:[@"chausar.notice." stringByAppendingString:key]
        content:[UNMutableNotificationContent new] trigger:nil];
    [delegate userNotificationCenter:(id)self didReceiveNotificationResponse:(id)response
        withCompletionHandler:^{ answered = YES; }];
    require(answered, "delegate did not complete");
}
// Leave delivery permission pending throughout startup. No permission request
// or notification submission is supported by this in-memory center.
- (void)getNotificationSettingsWithCompletionHandler:(__unused id)reply {}
- (void)removeDeliveredNotificationsWithIdentifiers:(__unused NSArray *)ids {}
- (void)removePendingNotificationRequestsWithIdentifiers:(__unused NSArray *)ids {}
@end

static void poll(void) {
    static BOOL pending, offered;
    require(!NSApp.active, "unexpected activation");
    if (!mainView || pending) return;
    pending = YES;
    BOOL accept = offered && [NSFileManager.defaultManager fileExistsAtPath:
        [directory stringByAppendingPathComponent:@"accept"]];
    NSString *script = accept ? @"window.noticeProof?.(true)" : @"window.noticeProof?.(false)";
    [mainView evaluateJavaScript:script completionHandler:^(id status, NSError *error) {
        pending = NO;
        require(!error, "could not inspect the packaged page");
        if (!status) return;
        if ([status isEqual:@"offer"] && !offered) {
            offered = YES;
            require([@"" writeToFile:[directory stringByAppendingPathComponent:@"offered"]
                atomically:YES encoding:NSUTF8StringEncoding error:nil], "offer marker");
        } else if ([status isEqual:@"pass"]) {
            require(answered && !NSApp.active, "missing click or unexpected activation");
            require([@"" writeToFile:[directory stringByAppendingPathComponent:@"passed"]
                atomically:YES encoding:NSUTF8StringEncoding error:nil], "result marker");
            _exit(0);
        } else if ([status hasPrefix:@"fail"]) {
            require(NO, [status UTF8String]);
        }
    }];
}

__attribute__((constructor)) static void install(void) {
    unsetenv("DYLD_INSERT_LIBRARIES");
    @autoreleasepool {
        directory = NSBundle.mainBundle.bundlePath.stringByDeletingLastPathComponent;
        NSString *bundle = NSBundle.mainBundle.bundleIdentifier;
        NSDictionary *env = NSProcessInfo.processInfo.environment;
        require([bundle hasPrefix:@"test.n"] && [bundle isEqual:env[@"NOTICE_ID"]] &&
                [directory isEqual:env[@"HOME"]], "wrong bundle or home");
        TestCenter *center = [TestCenter new];
        replace(object_getClass(UNUserNotificationCenter.class), @selector(currentNotificationCenter),
                ^id(__unused id type) { return center; });

        replace(NSApplication.class, @selector(activateIgnoringOtherApps:), ^(__unused id app, __unused BOOL flag) {});
        replace(NSApplication.class, @selector(setActivationPolicy:), ^BOOL(__unused id app, __unused NSInteger policy) {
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

        // Keep the seeded pairing in memory, even on a machine where WebKit
        // storage lives outside of the process's HOME.
        WKWebsiteDataStore *store = WKWebsiteDataStore.nonPersistentDataStore;
        replace(object_getClass(WKWebsiteDataStore.class), @selector(defaultDataStore),
            ^id(__unused id type) { return store; });
        static WKNavigation *(*load)(WKWebView *, SEL, NSURLRequest *);
        load = (void *)replace(WKWebView.class, @selector(loadRequest:), ^WKNavigation *(WKWebView *view, NSURLRequest *req) {
            if (!mainView && [req.URL.scheme isEqual:@"tauri"] && [req.URL.host isEqual:@"localhost"]) {
                require(answered, "webview loaded before the cold click");
                require(!view.configuration.websiteDataStore.persistent, "persistent WebKit store");
                mainView = view;
                NSString *path = [directory stringByAppendingPathComponent:@"observe.js"];
                NSString *source = [NSString stringWithContentsOfFile:path encoding:NSUTF8StringEncoding error:nil];
                require(source && unlink(path.fileSystemRepresentation) == 0, "missing observer");
                [view.configuration.userContentController addUserScript:[[WKUserScript alloc]
                    initWithSource:source injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:YES]];
            }
            return load(view, @selector(loadRequest:), req);
        });
        dispatch_async(dispatch_get_main_queue(), ^{
            [NSTimer scheduledTimerWithTimeInterval:0.05 repeats:YES block:^(__unused NSTimer *timer) { poll(); }];
        });
    }
}
