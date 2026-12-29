// One controller per installed WKWebView. Never replace the content view or first
// responder, and never change the opacity of the text or controls themselves.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <objc/runtime.h>

enum { Solid, Translucent, Blurred, Accessibility, Unavailable };

// AppKit screen frames are in points, including displays above or left of the
// primary display. Leave spanning windows where they are if the title is reachable.
static NSRect reachableFrame(NSRect frame, NSArray<NSValue *> *areas) {
    NSRect title = NSMakeRect(NSMinX(frame), NSMaxY(frame) - 24, NSWidth(frame), 24);
    NSRect best = NSZeroRect;
    CGFloat most = -1;
    for (NSValue *value in areas) {
        NSRect area = value.rectValue;
        if (NSIsEmptyRect(area)) continue;
        NSRect visible = NSIntersectionRect(area, title);
        if (NSWidth(visible) >= 96 && NSHeight(visible) >= 12) return frame;
        NSRect overlap = NSIntersectionRect(area, frame);
        CGFloat amount = NSWidth(overlap) * NSHeight(overlap);
        if (amount > most) {
            best = area;
            most = amount;
        }
    }
    if (NSIsEmptyRect(best)) return frame;
    frame.size.width = MAX(380, MIN(NSWidth(frame), NSWidth(best)));
    frame.size.height = MAX(480, MIN(NSHeight(frame), NSHeight(best)));
    frame.origin.x = MAX(NSMinX(best), MIN(NSMinX(frame), NSMaxX(best) - NSWidth(frame)));
    // On a display smaller than the minimum keep the title above the fold.
    frame.origin.y = MIN(NSMaxY(best) - NSHeight(frame), MAX(NSMinY(frame), NSMinY(best)));
    return frame;
}

static BOOL needsSolid(NSWorkspace *workspace) {
    return workspace.accessibilityDisplayShouldReduceTransparency ||
           workspace.accessibilityDisplayShouldIncreaseContrast;
}

@interface ChausarBackdrop : NSObject
@property(nonatomic, weak) WKWebView *view;
@property(nonatomic, strong) NSNotificationCenter *accessibilityCenter;
@property(nonatomic, strong) NSVisualEffectView *effect;
@property(nonatomic, strong) NSColor *background;
@property(nonatomic, strong) NSColor *underPage;
@property(nonatomic) BOOL opaque;
@property(nonatomic) BOOL draws;
@property(nonatomic) BOOL active;
@end

@implementation ChausarBackdrop
- (void)checkScreens {
    NSWindow *window = self.view.window;
    if (!window || window.miniaturized || window.inLiveResize ||
        (window.styleMask & NSWindowStyleMaskFullScreen)) return;
    NSMutableArray *areas = [NSMutableArray array];
    for (NSScreen *screen in NSScreen.screens) {
        [areas addObject:[NSValue valueWithRect:screen.visibleFrame]];
    }
    NSRect frame = reachableFrame(window.frame, areas);
    if (!NSEqualRects(frame, window.frame)) [window setFrame:frame display:YES];
}

- (void)displaysChanged:(NSNotification *)note {
    // Wait for AppKit to finish updating the screen list and positioning windows.
    dispatch_async(dispatch_get_main_queue(), ^{ [self checkScreens]; });
}

- (void)restore {
    if (!self.active) return;
    WKWebView *view = self.view;
    [self.effect removeFromSuperview];
    self.effect = nil;
    view.window.backgroundColor = self.background;
    view.window.opaque = self.opaque;
    if (@available(macOS 12.0, *)) view.underPageBackgroundColor = self.underPage;
    self.active = NO;
    @try {
        [view setValue:@(self.draws) forKey:@"drawsBackground"];
    } @catch (NSException *exception) {
        // The window and HTML are opaque even if WebKit no longer accepts the key.
    }
}

- (void)accessibilityChanged:(NSNotification *)note {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (needsSolid(NSWorkspace.sharedWorkspace)) [self restore];
        // Only a request to recheck. Never send settings or interpolate page data.
        [self.view evaluateJavaScript:@"window.dispatchEvent(new Event('chausar-display-options'))"
                    completionHandler:nil];
    });
}

- (void)observe:(WKWebView *)view {
    self.view = view;
    self.accessibilityCenter = NSWorkspace.sharedWorkspace.notificationCenter;
    [self.accessibilityCenter addObserver:self
        selector:@selector(accessibilityChanged:) name:NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification
        object:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(displaysChanged:)
        name:NSApplicationDidChangeScreenParametersNotification object:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(displaysChanged:)
        name:NSWindowDidDeminiaturizeNotification object:view.window];
    [self checkScreens];
}

- (void)dealloc {
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [self.accessibilityCenter removeObserver:self];
}

- (NSVisualEffectView *)makeEffect {
    return [[NSVisualEffectView alloc] initWithFrame:self.view.superview.bounds];
}

- (uint8_t)apply:(uint8_t)mode restricted:(BOOL)restricted {
    WKWebView *view = self.view;
    NSWindow *window = view.window;
    if (!window || !view.superview || mode > Blurred) return Unavailable;
    if (@available(macOS 12.0, *)) {
        @try {
            // As in Wry's runtime background setter, WebKit's public under-page
            // colour alone only covers overscroll. Fail closed if this private
            // key is missing, read-only or ignored on a future WebKit version.
            NSNumber *draws = [view valueForKey:@"drawsBackground"];
            if (![draws isKindOfClass:NSNumber.class]) {
                [self restore];
                return Unavailable;
            }
            if (restricted || mode == Solid) {
                [self restore];
                return restricted ? Accessibility : Solid;
            }
            if (!self.active) {
                self.background = window.backgroundColor;
                self.opaque = window.opaque;
                self.underPage = view.underPageBackgroundColor;
                self.draws = draws.boolValue;
                self.active = YES;
                [view setValue:@NO forKey:@"drawsBackground"];
                view.underPageBackgroundColor = NSColor.clearColor;
                window.opaque = NO;
                window.backgroundColor = NSColor.clearColor;
            }
            if (window.opaque || [[view valueForKey:@"drawsBackground"] boolValue]) {
                [self restore];
                return Unavailable;
            }
            if (mode == Blurred && !self.effect) {
                NSVisualEffectView *effect = [self makeEffect];
                effect.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
                effect.blendingMode = NSVisualEffectBlendingModeBehindWindow;
                effect.material = NSVisualEffectMaterialSidebar;
                effect.state = NSVisualEffectStateFollowsWindowActiveState;
                self.effect = effect;
                [view.superview addSubview:effect positioned:NSWindowBelow relativeTo:view];
                if (!effect.superview) {
                    [self restore];
                    return Unavailable;
                }
            } else if (mode == Translucent) {
                [self.effect removeFromSuperview];
                self.effect = nil;
            }
            return mode;
        } @catch (NSException *exception) {
            [self restore];
        }
    }
    return Unavailable;
}
@end

uint8_t chausar_window_backdrop(void *raw, uint8_t mode) {
    static char key;
    if (!raw || !NSThread.isMainThread) return Unavailable;
    WKWebView *view = (__bridge WKWebView *)raw;
    if (!view.window || view.superview != view.window.contentView) return Unavailable;
    ChausarBackdrop *backdrop = objc_getAssociatedObject(view, &key);
    if (!backdrop) {
        backdrop = [ChausarBackdrop new];
        objc_setAssociatedObject(view, &key, backdrop, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        [backdrop observe:view];
    }
    return [backdrop apply:mode restricted:needsSolid(NSWorkspace.sharedWorkspace)];
}
