#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import "selection_access.h"

// No enumeration of AX children, window contents, or application text. Only
// the confirmed element and, optionally, the title of its immediate container.
typedef AXError (^CopyAttribute)(id node, CFStringRef key, id __strong *out);
typedef bool (^IsElement)(id node);

static bool matches(NSString *text, NSString *pattern) {
    return text && [text rangeOfString:pattern
                               options:NSRegularExpressionSearch | NSCaseInsensitiveSearch].location != NSNotFound;
}

static bool supported_app(NSString *bundle) {
    // AX does not have a portable private-window flag. Start with native apps
    // with ordinary document windows. This excludes browsers, credential
    // managers, system prompts, and apps whose privacy model is unknown.
    return [@[@"com.apple.TextEdit", @"com.apple.finder", @"com.apple.Preview",
              @"com.apple.iWork.Pages", @"com.apple.iWork.Numbers", @"com.apple.iWork.Keynote",
              @"com.apple.calculator"] containsObject:bundle ?: @""];
}

static bool private_title(NSString *title) {
    return matches(title, @"\\b(private|incognito|inprivate|passwords?|keychain|locked|credentials?)\\b|"
                   @"निजी|गुप्त|पासवर्ड");
}

static bool protected_role(NSString *role) {
    return chausar_ax_secure(role) || matches(role, @"secure|protected|password|private|credential")
        || [@[@"AXWebArea", @"AXSheet", @"AXPopover", @"AXDialog", @"AXSystemDialog", @"AXUnknown"]
            containsObject:role];
}

static bool optional(AXError error) {
    return error == kAXErrorNoValue || error == kAXErrorAttributeUnsupported;
}

static NSDictionary *status(NSString *code) { return @{@"status": code}; }

static NSString *pick_role(NSString *role) {
    static NSDictionary *roles;
    if (!roles) roles = @{
        @"AXStaticText": @"text", @"AXHeading": @"heading", @"AXLink": @"link", @"AXImage": @"image",
        @"AXCell": @"cell", @"AXRow": @"row", @"AXButton": @"button", @"AXCheckBox": @"checkbox",
        @"AXRadioButton": @"radio", @"AXPopUpButton": @"menu", @"AXSlider": @"slider",
    };
    return roles[role];
}

static NSString *bounded(NSString *text, NSUInteger limit) {
    // Check the original attribute before dropping any part of it.
    if (text.length > 4096 || private_title(text) || matches(text,
        @"[\\p{Cf}\\p{Cs}]|-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----|"
        @"(?:sk-|gh[pousr]_|github_pat_|xox[abposr]-|whsec_|glpat-|AIza)[a-z0-9_-]{16,}|"
        @"\\b(?:bearer|api[ _-]?key|token|secret)\\s*[:=]?\\s*[a-z0-9._+/-]{8,}")) return nil;
    NSString *line = [text stringByReplacingOccurrencesOfString:@"[\\s\\p{Cc}]+"
                                                     withString:@" " options:NSRegularExpressionSearch
                                                          range:NSMakeRange(0, text.length)];
    line = [line stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
    if (line.length <= limit) return line;
    NSRange end = [line rangeOfComposedCharacterSequenceAtIndex:limit - 2];
    return [[line substringToIndex:NSMaxRange(end) < limit ? NSMaxRange(end) : end.location]
            stringByAppendingString:@"…"];
}

static NSString *attribute(CopyAttribute copy, id node, CFStringRef key) {
    id value = nil;
    AXError result = copy(node, key, &value);
    if (optional(result)) return @"";
    return result == kAXErrorSuccess && [value isKindOfClass:NSString.class] ? value : nil;
}

typedef NS_ENUM(int, Safety) { Allowed, Refused, Uncertain };

static Safety safe_role(CopyAttribute copy, id node, NSString *__strong *role) {
    *role = attribute(copy, node, kAXRoleAttribute);
    if (!(*role).length) return Uncertain;
    if (protected_role(*role)) return Refused;
    NSString *subrole = attribute(copy, node, kAXSubroleAttribute);
    if (!subrole) return Uncertain;
    return protected_role(subrole) ? Refused : Allowed;
}

static CGRect frame_of(CopyAttribute copy, id node) {
    CGPoint origin;
    CGSize size;
    id position = nil, dimensions = nil;
    if (copy(node, kAXPositionAttribute, &position) != kAXErrorSuccess ||
        copy(node, kAXSizeAttribute, &dimensions) != kAXErrorSuccess ||
        !position || !dimensions ||
        CFGetTypeID((__bridge CFTypeRef)position) != AXValueGetTypeID() ||
        CFGetTypeID((__bridge CFTypeRef)dimensions) != AXValueGetTypeID() ||
        !AXValueGetValue((__bridge AXValueRef)position, kAXValueCGPointType, &origin) ||
        !AXValueGetValue((__bridge AXValueRef)dimensions, kAXValueCGSizeType, &size) ||
        !isfinite(origin.x) || !isfinite(origin.y) || !isfinite(size.width) || !isfinite(size.height) ||
        size.width <= 0 || size.height <= 0) return CGRectNull;
    return (CGRect){origin, size};
}

static bool same_frame(CGRect a, CGRect b) {
    return !CGRectIsNull(a) && !CGRectIsNull(b)
        && fabs(a.origin.x - b.origin.x) <= 2 && fabs(a.origin.y - b.origin.y) <= 2
        && fabs(a.size.width - b.size.width) <= 2 && fabs(a.size.height - b.size.height) <= 2;
}

static bool local_frame(CGRect bounds, CGRect window, CGPoint point) {
    return CGRectContainsPoint(bounds, point) && CGRectContainsRect(CGRectInset(window, -2, -2), bounds)
        && bounds.size.width * bounds.size.height < window.size.width * window.size.height * 0.6;
}

static NSDictionary *read_element(id leaf, CopyAttribute copy, IsElement owned,
                                  CGRect window, CGPoint point, NSString *app) {
    id node = leaf, parent = nil, host = nil;
    NSString *leafRole = nil, *parentRole = nil;
    for (unsigned depth = 0; depth < 16 && owned(node); ++depth) {
        NSString *role = nil;
        Safety check = safe_role(copy, node, &role);
        if (check != Allowed) return status(check == Refused ? @"private" : @"unavailable");
        if (depth == 0) leafRole = role;
        if (depth == 1) {
            parent = node;
            parentRole = role;
        }
        if ([role isEqual:@"AXWindow"]) {
            host = node;
            break;
        }
        if (copy(node, kAXParentAttribute, &node) != kAXErrorSuccess) break;
    }
    if (!host || !same_frame(window, frame_of(copy, host))) return status(@"unavailable");
    NSString *role = pick_role(leafRole);
    if (!role || !local_frame(frame_of(copy, leaf), window, point)) return status(@"unavailable");

    // This metadata distinguishes ordinary windows. It is never attached.
    NSString *title = attribute(copy, host, kAXTitleAttribute);
    if (!title.length || private_title(title)) return status(@"private");
    NSString *verified = nil;
    if (safe_role(copy, leaf, &verified) != Allowed || ![verified isEqual:leafRole])
        return status(@"private");

    // Never read AXValue from an editable or ambiguous role, or from a container.
    NSString *text = attribute(copy, leaf, kAXTitleAttribute);
    if (text && !text.length && [leafRole isEqual:@"AXStaticText"])
        text = attribute(copy, leaf, kAXValueAttribute);
    if (text && !text.length) text = attribute(copy, leaf, kAXDescriptionAttribute);
    text = bounded(text, 240);
    if (!text) return status(@"private");
    if (!text.length) return status(@"unavailable");

    NSString *context = @"";
    if (parent && [@[@"AXGroup", @"AXRow", @"AXCell", @"AXLink"] containsObject:parentRole] &&
        local_frame(frame_of(copy, parent), window, point)) {
        if (safe_role(copy, parent, &verified) != Allowed || ![verified isEqual:parentRole])
            return status(@"private");
        context = bounded(attribute(copy, parent, kAXTitleAttribute), 160);
        if (!context) return status(@"private");
    }
    app = bounded(app, 80);
    if (!app.length) return status(@"unavailable");
    return @{@"status": @"picked", @"app": app, @"role": role, @"text": text,
             @"context": [context isEqual:text] ? @"" : context};
}

typedef struct {
    CGWindowID id;
    pid_t pid;
    CGRect frame;
    bool shareable;
} PickWindow;

// Match the frontmost window at the clicked point, even when it is a surface
// we refuse. Never look through it to an eligible app below it.
static PickWindow first_window(NSArray *windows, CGPoint point, NSSet<NSNumber *> *overlays) {
    for (NSDictionary *window in windows) {
        NSNumber *number = window[(__bridge NSString *)kCGWindowNumber];
        NSNumber *alpha = window[(__bridge NSString *)kCGWindowAlpha];
        if ((number && [overlays containsObject:number]) || (alpha && alpha.doubleValue == 0)) continue;
        CGRect bounds;
        NSDictionary *frame = window[(__bridge NSString *)kCGWindowBounds];
        if (!frame || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)frame, &bounds))
            return (PickWindow){0};
        if (!CGRectContainsPoint(bounds, point)) continue;
        NSNumber *sharing = window[(__bridge NSString *)kCGWindowSharingState];
        NSNumber *layer = window[(__bridge NSString *)kCGWindowLayer];
        return (PickWindow){number.unsignedIntValue,
            [window[(__bridge NSString *)kCGWindowOwnerPID] intValue], bounds,
            layer && layer.intValue == 0 && alpha.doubleValue > 0 && sharing.unsignedIntValue > kCGWindowSharingNone};
    }
    return (PickWindow){0};
}

static PickWindow window_at(CGPoint point, NSSet<NSNumber *> *overlays) {
    NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
    return first_window(windows, point, overlays);
}

static id hit_at(AXUIElementRef app, CGPoint point) {
    AXUIElementRef value = NULL;
    AXError error = AXUIElementCopyElementAtPosition(app, (float)point.x, (float)point.y, &value);
    id node = CFBridgingRelease(value);
    return error == kAXErrorSuccess && chausar_ax_element(node) ? node : nil;
}

static bool same_window(PickWindow a, PickWindow b) {
    return b.shareable && b.id == a.id && b.pid == a.pid && same_frame(a.frame, b.frame);
}

static NSDictionary *pick_at(CGPoint point, NSSet<NSNumber *> *overlays, NSArray<NSPanel *> *panels) {
    if (!chausar_ax_available() || IsSecureEventInputEnabled()) return status(@"private");
    PickWindow top = window_at(point, overlays);
    if (!top.id || top.pid <= 0 || top.pid == NSProcessInfo.processInfo.processIdentifier)
        return status(@"unavailable");
    NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:top.pid];
    if (!top.shareable || !supported_app(app.bundleIdentifier)) return status(@"private");
    // The mouse-up was already consumed. Uncover the target for AX hit testing,
    // and check that the same window is still there before reading attributes.
    for (NSPanel *panel in panels) [panel orderOut:nil];
    if (!same_window(top, window_at(point, overlays))) return status(@"unavailable");

    id application = CFBridgingRelease(AXUIElementCreateApplication(top.pid));
    AXUIElementRef root = (__bridge AXUIElementRef)application;
    if (!root || AXUIElementSetMessagingTimeout(root, 0.10f) != kAXErrorSuccess) return status(@"unavailable");
    NSTimeInterval expires = NSProcessInfo.processInfo.systemUptime + 0.65;
    bool (^current)(void) = ^bool {
        return NSApp.isActive && !IsSecureEventInputEnabled() && !app.isTerminated
            && [app isEqual:[NSRunningApplication runningApplicationWithProcessIdentifier:top.pid]]
            && NSProcessInfo.processInfo.systemUptime < expires;
    };
    if (!current()) return status(@"unavailable");
    id leaf = hit_at(root, point);
    IsElement owned = ^bool(id node) {
        pid_t pid;
        return chausar_ax_element(node)
            && AXUIElementGetPid((__bridge AXUIElementRef)node, &pid) == kAXErrorSuccess && pid == top.pid;
    };
    CopyAttribute copy = ^AXError(id node, CFStringRef key, id __strong *out) {
        *out = nil;
        if (!current() || !owned(node)) return kAXErrorCannotComplete;
        CFTypeRef value = NULL;
        AXError error = chausar_ax_copy((__bridge AXUIElementRef)node, key, &value);
        *out = CFBridgingRelease(value);
        return error;
    };
    NSDictionary *result = read_element(leaf, copy, owned, top.frame, point, app.localizedName);
    if (![result[@"status"] isEqual:@"picked"]) return result;
    // A second guarded read rejects changes to the window, element, or its text.
    if (!current() || !same_window(top, window_at(point, overlays)) || ![leaf isEqual:hit_at(root, point)])
        return status(@"unavailable");
    NSDictionary *confirmed = read_element(leaf, copy, owned, top.frame, point, app.localizedName);
    if (!current() || !chausar_ax_available() || ![result isEqual:confirmed] || !same_window(top, window_at(point, overlays)))
        return status(@"unavailable");
    return result;
}

// An ordinary AppKit panel consumes the click. There is no input monitor,
// simulated click, background read, or choice of coordinates through IPC.
typedef void (*PickDone)(void *, const char *);
@interface ChausarPickView : NSView
@end

@implementation ChausarPickView
- (void)resetCursorRects {
    [self addCursorRect:self.bounds cursor:NSCursor.crosshairCursor];
}
@end

@interface ChausarPickPanel : NSPanel
@property(nonatomic, copy) void (^choose)(CGPoint);
@property(nonatomic, copy) void (^cancel)(void);
@property(nonatomic) CGPoint down;
@property(nonatomic) bool pressed;
@end

@implementation ChausarPickPanel
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return NO; }
- (void)sendEvent:(NSEvent *)event {
    if ((event.type == NSEventTypeKeyDown && event.keyCode == kVK_Escape)
        || event.type == NSEventTypeRightMouseDown) {
        self.cancel();
    } else if (event.type == NSEventTypeLeftMouseDown && event.CGEvent) {
        self.down = CGEventGetLocation(event.CGEvent);
        self.pressed = true;
    } else if (event.type == NSEventTypeLeftMouseUp && event.CGEvent) {
        CGPoint point = CGEventGetLocation(event.CGEvent);
        if (self.pressed && hypot(point.x - self.down.x, point.y - self.down.y) <= 4)
            self.choose(point);
        else self.cancel();
    }
}
@end

@interface ChausarElementPicker : NSObject
@property(nonatomic, weak) NSWindow *source;
@property(nonatomic) NSMutableArray<ChausarPickPanel *> *panels;
@property(nonatomic) NSMutableArray *observers;
@property(nonatomic) NSTimer *timer;
@property(nonatomic) PickDone done;
@property(nonatomic) void *context;
- (void)finish:(NSDictionary *)result;
@end

static ChausarElementPicker *currentPicker;

@implementation ChausarElementPicker
- (void)finish:(NSDictionary *)result {
    if (currentPicker != self) return;
    for (ChausarPickPanel *panel in self.panels) {
        [panel orderOut:nil];
        [panel close];
    }
    [self.timer invalidate];
    for (id token in self.observers) [NSNotificationCenter.defaultCenter removeObserver:token];
    if (NSApp.isActive) [self.source makeKeyAndOrderFront:nil];
    else [self.source orderFront:nil];
    NSData *data = [NSJSONSerialization dataWithJSONObject:result options:0 error:nil];
    NSString *json = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
    self.done(self.context, json.UTF8String);
    currentPicker = nil;
}
@end

void chausar_pick_element(void *source, void *context, PickDone done) {
    NSWindow *window = (__bridge NSWindow *)source;
    if (currentPicker || !window.isKeyWindow || !window.isVisible || !NSApp.isActive) {
        done(context, "{\"status\":\"unavailable\"}");
        return;
    }
    // Preflight only. Never prompt or request Accessibility or Screen Recording.
    if (!AXIsProcessTrusted()) {
        done(context, "{\"status\":\"permission\"}");
        return;
    }
    if (IsSecureEventInputEnabled() || !NSScreen.screens.count) {
        done(context, "{\"status\":\"private\"}");
        return;
    }
    ChausarElementPicker *session = [ChausarElementPicker new];
    currentPicker = session;
    session.source = window;
    session.context = context;
    session.done = done;
    session.panels = [NSMutableArray array];
    session.observers = [NSMutableArray array];
    __weak ChausarElementPicker *weak = session;
    void (^cancel)(void) = ^{ [weak finish:status(@"cancelled")]; };
    void (^choose)(CGPoint) = ^(CGPoint point) {
        ChausarElementPicker *active = weak;
        if (!active || currentPicker != active) return;
        NSMutableSet<NSNumber *> *overlays = [NSMutableSet set];
        for (NSPanel *panel in active.panels) [overlays addObject:@(panel.windowNumber)];
        [active finish:pick_at(point, overlays, active.panels)];
    };
    [window orderOut:nil];
    for (NSScreen *screen in NSScreen.screens) {
        ChausarPickPanel *panel = [[ChausarPickPanel alloc] initWithContentRect:screen.visibleFrame
            styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
        panel.releasedWhenClosed = NO;
        panel.opaque = NO;
        panel.backgroundColor = [NSColor.blackColor colorWithAlphaComponent:0.08];
        panel.level = NSFloatingWindowLevel;
        panel.collectionBehavior = NSWindowCollectionBehaviorFullScreenAuxiliary;
        panel.choose = choose;
        panel.cancel = cancel;
        panel.contentView = [[ChausarPickView alloc] initWithFrame:panel.contentView.bounds];
        [session.panels addObject:panel];
        [panel orderFront:nil];
    }
    ChausarPickPanel *key = session.panels.firstObject;
    for (ChausarPickPanel *panel in session.panels)
        if (NSPointInRect(NSEvent.mouseLocation, panel.frame)) key = panel;
    [key makeKeyAndOrderFront:nil];
    session.timer = [NSTimer scheduledTimerWithTimeInterval:15 repeats:NO block:^(__unused NSTimer *timer) {
        cancel();
    }];
    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
    for (NSNotificationName name in @[NSApplicationDidResignActiveNotification,
                                      NSApplicationDidChangeScreenParametersNotification]) {
        [session.observers addObject:[center addObserverForName:name object:NSApp queue:nil
                                                    usingBlock:^(__unused NSNotification *note) { cancel(); }]];
    }
    [session.observers addObject:[center addObserverForName:NSWindowWillCloseNotification object:window
        queue:nil usingBlock:^(__unused NSNotification *note) { weak.source = nil; cancel(); }]];
}
