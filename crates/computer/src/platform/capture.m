// Synchronous boundary for the Rust blocking worker. Never wait on the main
// thread. Late completions own their storage and cannot start another capture.
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <ImageIO/ImageIO.h>
#include <unistd.h>
#import <AppKit/NSRunningApplication.h>

static BOOL fits(double width, double height) {
    return width >= 1 && height >= 1 && width <= 16384 && height <= 16384
        && width * height <= 32 * 1024 * 1024;
}

static NSData *png(CGImageRef image) {
    if (!image || !fits(CGImageGetWidth(image), CGImageGetHeight(image))) return nil;
    NSMutableData *data = [NSMutableData data];
    CGImageDestinationRef destination = CGImageDestinationCreateWithData(
        (__bridge CFMutableDataRef)data, CFSTR("public.png"), 1, NULL);
    if (!destination) return nil;
    CGImageDestinationAddImage(destination, image, NULL);
    BOOL ok = CGImageDestinationFinalize(destination);
    CFRelease(destination);
    return ok ? data : nil;
}

typedef void (^Completion)(CGImageRef, NSError *);

static NSData *picture(size_t width, size_t height, void (^start)(Completion)) {
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block NSData *result = nil;
    start(^(CGImageRef image, NSError *error) {
        @autoreleasepool {
            if (!error && image && (!width || (CGImageGetWidth(image) == width
                    && CGImageGetHeight(image) == height))) {
                result = png(image);
            }
            dispatch_semaphore_signal(done);
        }
    });
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC))) return nil;
    return result;
}

API_AVAILABLE(macos(14.2))
static SCWindow *selectedWindow(NSArray<SCWindow *> *windows, CGWindowID number, pid_t pid,
                                CGRect bounds, NSString *bundle, NSString *title) {
    SCWindow *found = nil;
    for (SCWindow *window in windows) {
        if (window.windowID != number) continue;
        SCRunningApplication *owner = window.owningApplication;
        if (found || !owner || owner.processID != pid || window.windowLayer != 0
            || !window.isOnScreen || !window.isActive || !CGRectEqualToRect(window.frame, bounds)
            || (bundle.length && ![bundle isEqualToString:owner.bundleIdentifier])
            || ![title isEqualToString:window.title ?: @""]) return nil;
        found = window;
    }
    return found;
}

API_AVAILABLE(macos(14.0))
static SCShareableContent *onScreen(void) {
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block SCShareableContent *content = nil;
    [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:YES
        completionHandler:^(SCShareableContent *list, NSError *error) {
            if (!error) content = list;
            dispatch_semaphore_signal(done);
        }];
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC))) return nil;
    return content;
}

// NSRunningApplication specifies isEqual: for process identity. The PID,
// bundle, window number and title can all be identical after a relaunch.
// This pins the application across one picture only. Neither this comparison
// nor a picker filter attests continuous window identity or AX completeness.
static BOOL sameOwner(NSRunningApplication *pinned, NSRunningApplication *current,
                      pid_t pid, NSString *bundle) {
    return pinned && current && !pinned.isTerminated && !current.isTerminated
        && pinned.processIdentifier == pid && current.processIdentifier == pid
        && [pinned isEqual:current]
        && (!bundle.length || [bundle isEqualToString:current.bundleIdentifier]);
}

API_AVAILABLE(macos(14.2))
static NSData *windowPicture(CGWindowID number, pid_t pid, CGRect bounds, NSString *bundle,
                             NSString *title, NSRunningApplication *owner) {
    SCWindow *window = selectedWindow(onScreen().windows, number, pid, bounds, bundle, title);
    if (!window) return nil;
    SCContentFilter *filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:window];
    if (!filter || filter.style != SCShareableContentStyleWindow
        || !CGSizeEqualToSize(filter.contentRect.size, bounds.size)) return nil;
    double width = round(bounds.size.width * filter.pointPixelScale);
    double height = round(bounds.size.height * filter.pointPixelScale);
    if (!fits(width, height)) return nil;

    // Keep the entire window aligned to the screen-point masks, without
    // shadows, clipping, attached windows or a cursor over another app.
    SCStreamConfiguration *config = [SCStreamConfiguration new];
    config.width = width;
    config.height = height;
    config.ignoreShadowsSingleWindow = YES;
    config.ignoreGlobalClipSingleWindow = YES;
    config.includeChildWindows = NO;
    config.showsCursor = NO;
    config.shouldBeOpaque = YES;
    config.colorSpaceName = kCGColorSpaceSRGB;
    config.scalesToFit = YES;
    if (!config || !CGPreflightScreenCaptureAccess()
        || !sameOwner(owner, [NSRunningApplication runningApplicationWithProcessIdentifier:pid],
                      pid, bundle)) return nil;
    return picture(config.width, config.height, ^(Completion finish) {
        [SCScreenshotManager captureImageWithFilter:filter configuration:config completionHandler:finish];
    });
}

static NSData *singleWindow(CGWindowID number, pid_t pid, CGRect bounds, NSString *bundle,
                            NSString *title, NSRunningApplication *owner) {
    if (@available(macOS 14.2, *)) {
        return windowPicture(number, pid, bounds, bundle, title, owner);
    }
#if __MAC_OS_X_VERSION_MIN_REQUIRED < 140200
    // IncludingWindow alone means exactly this ID. On 14.0 and 14.1
    // this is deprecated but still supported. ScreenCaptureKit gained
    // explicit child-window exclusion in 14.2.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    CGImageRef image = CGWindowListCreateImage(CGRectNull, kCGWindowListOptionIncludingWindow,
        number, kCGWindowImageBoundsIgnoreFraming | kCGWindowImageNominalResolution);
#pragma clang diagnostic pop
    if (!image) return nil;
    NSData *data = CGImageGetWidth(image) == bounds.size.width && CGImageGetHeight(image) == bounds.size.height
        ? png(image) : nil;
    CGImageRelease(image);
    return data;
#else
    return nil;
#endif
}

CFDataRef ChausarCopyWindowPNG(CGWindowID number, pid_t pid, CGRect bounds,
                              CFStringRef bundle, CFStringRef title) {
    @autoreleasepool {
        if (!number || pid <= 0 || !fits(bounds.size.width, bounds.size.height)
            || NSThread.isMainThread || !CGPreflightScreenCaptureAccess()) return NULL;
        NSString *identifier = (__bridge NSString *)bundle;
        NSRunningApplication *owner = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        if (!sameOwner(owner, owner, pid, identifier)) return NULL;
        NSData *data = singleWindow(number, pid, bounds, identifier, (__bridge NSString *)title, owner);
        if (!data || !sameOwner(owner, [NSRunningApplication runningApplicationWithProcessIdentifier:pid],
                                pid, identifier)) return NULL;
        return CFBridgingRetain(data);
    }
}

// A background service or a different console user must not inherit the
// active user's permission. A missing lock flag is normal after unlock.
static int sessionState(NSDictionary *session, uid_t uid) {
    id locked = session[@"CGSSessionScreenIsLocked"];
    if (locked == (__bridge id)kCFBooleanTrue) return 1;
    id current = session[(__bridge NSString *)kCGSessionUserIDKey];
    if (session[(__bridge NSString *)kCGSessionOnConsoleKey] != (__bridge id)kCFBooleanTrue
        || session[(__bridge NSString *)kCGSessionLoginDoneKey] != (__bridge id)kCFBooleanTrue
        || ![current isKindOfClass:NSNumber.class] || [current unsignedIntValue] != uid
        || (locked && locked != (__bridge id)kCFBooleanFalse)) return 2;
    return 0;
}

int ChausarConsoleState(void) {
    @autoreleasepool {
        return sessionState(CFBridgingRelease(CGSessionCopyCurrentDictionary()), getuid());
    }
}

// Record interruptions even when the same window is back by the next
// observation. Never retain notification payloads or the newly active app.
// The normal console, foreground and retained AX checks are still required.
#import <AppKit/NSWorkspace.h>
#include <stdatomic.h>
#include <notify.h>
static _Atomic(uint64_t) interruptions;

uint64_t ChausarWindowInterruptions(void) {
    @autoreleasepool {
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            NSNotificationCenter *center = NSWorkspace.sharedWorkspace.notificationCenter;
            for (NSString *name in @[NSWorkspaceDidActivateApplicationNotification,
                                     NSWorkspaceSessionDidResignActiveNotification,
                                     NSWorkspaceActiveSpaceDidChangeNotification,
                                     NSWorkspaceWillSleepNotification,
                                     NSWorkspaceScreensDidSleepNotification]) {
                [center addObserverForName:name object:nil queue:nil usingBlock:^(__unused NSNotification *note) {
                    atomic_fetch_add(&interruptions, 1);
                }];
            }
            int token;
            notify_register_dispatch("com.apple.screenIsLocked", &token,
                dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^(__unused int event) {
                    atomic_fetch_add(&interruptions, 1);
                });
        });
        return atomic_load(&interruptions);
    }
}
