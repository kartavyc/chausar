// Synchronous boundary for the Rust blocking worker. Never wait on the main
// thread. Late completions own their storage and cannot start another capture.
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <ImageIO/ImageIO.h>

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

API_AVAILABLE(macos(14.2))
static NSData *windowPicture(CGWindowID number, pid_t pid, CGRect bounds, NSString *bundle, NSString *title) {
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
    if (!config || !CGPreflightScreenCaptureAccess()) return nil;
    return picture(config.width, config.height, ^(Completion finish) {
        [SCScreenshotManager captureImageWithFilter:filter configuration:config completionHandler:finish];
    });
}

CFDataRef ChausarCopyWindowPNG(CGWindowID number, pid_t pid, CGRect bounds,
                              CFStringRef bundle, CFStringRef title) {
    @autoreleasepool {
        if (!number || pid <= 0 || !fits(bounds.size.width, bounds.size.height)
            || NSThread.isMainThread || !CGPreflightScreenCaptureAccess()) return NULL;
        if (@available(macOS 14.2, *)) {
            return CFBridgingRetain(windowPicture(number, pid, bounds,
                (__bridge NSString *)bundle, (__bridge NSString *)title));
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
        if (!image) return NULL;
        NSData *data = CGImageGetWidth(image) == bounds.size.width && CGImageGetHeight(image) == bounds.size.height
            ? png(image) : nil;
        CGImageRelease(image);
        return CFBridgingRetain(data);
#endif
        return NULL;
    }
}

// Only the local owner's explicit computer.ask_region uses this entry point.
CFDataRef ChausarCopyRegionPNG(CGRect bounds) {
    @autoreleasepool {
        if (!fits(bounds.size.width, bounds.size.height) || NSThread.isMainThread
            || !CGPreflightScreenCaptureAccess()) return NULL;
        if (@available(macOS 15.2, *)) {
            return CFBridgingRetain(picture(0, 0, ^(Completion finish) {
                [SCScreenshotManager captureImageInRect:bounds completionHandler:finish];
            }));
        }
        if (@available(macOS 14.0, *)) {
            // Before captureImageInRect, use an explicit source rectangle on
            // one display. Refuse selections that would need stitching.
            for (SCDisplay *display in onScreen().displays) {
                CGRect frame = display.frame;
                if (!CGRectContainsRect(frame, bounds)) continue;
                SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:display excludingWindows:@[]];
                SCStreamConfiguration *config = [SCStreamConfiguration new];
                if (!filter || !config || !CGPreflightScreenCaptureAccess()) return NULL;
                config.sourceRect = CGRectOffset(bounds, -frame.origin.x, -frame.origin.y);
                config.showsCursor = NO;
                config.width = round(bounds.size.width);
                config.height = round(bounds.size.height);
                return CFBridgingRetain(picture(config.width, config.height, ^(Completion finish) {
                    [SCScreenshotManager captureImageWithFilter:filter configuration:config completionHandler:finish];
                }));
            }
            return NULL;
        }
#if __MAC_OS_X_VERSION_MIN_REQUIRED < 140000
        CGImageRef image = CGWindowListCreateImage(bounds, kCGWindowListOptionOnScreenOnly,
            kCGNullWindowID, kCGWindowImageDefault);
        if (!image) return NULL;
        NSData *data = png(image);
        CGImageRelease(image);
        return CFBridgingRetain(data);
#endif
        return NULL;
    }
}
