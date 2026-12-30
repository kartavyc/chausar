// AppKit uses points in one bottom-left coordinate system across displays.
// Never scale a destination origin by the current window's backing scale.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <objc/runtime.h>

static NSRect dockFrame(NSRect area, NSSize outer, NSSize minimum, BOOL left) {
    CGFloat width = MIN(area.size.width, MAX(minimum.width, MIN(outer.width, area.size.width - 32)));
    CGFloat height = MIN(area.size.height, MAX(minimum.height, MIN(outer.height, area.size.height - 32)));
    CGFloat x = MIN(16, (area.size.width - width) / 2);
    CGFloat y = MIN(16, (area.size.height - height) / 2);
    return NSMakeRect(left ? NSMinX(area) + x : NSMaxX(area) - width - x,
                      NSMinY(area) + y, width, height);
}

static NSString *direction(NSRect primary, NSRect other) {
    CGFloat x = NSMidX(other) - NSMidX(primary);
    CGFloat y = NSMidY(other) - NSMidY(primary);
    if (fabs(x) >= fabs(y)) return x < 0 ? @"left" : @"right";
    return y < 0 ? @"below" : @"above";
}

@interface ChausarDockPlacement : NSObject
@property(nonatomic, weak) WKWebView *view;
@property(nonatomic, strong) NSUserDefaults *defaults;
@property(nonatomic, copy) NSString *preference;
@property(nonatomic, copy) NSArray<NSString *> *identities;
@property(nonatomic, copy) NSArray<NSString *> *directions;
@property(nonatomic) uint32_t revision;
@property(nonatomic) BOOL left;
@property(nonatomic) BOOL deferred;
@property(nonatomic) NSSize content;
@end

@implementation ChausarDockPlacement
- (NSArray<NSScreen *> *)screens { return NSScreen.screens; }

- (NSString *)identity:(NSScreen *)screen {
    NSNumber *number = screen.deviceDescription[@"NSScreenNumber"];
    if (!number) return nil;
    CFUUIDRef uuid = CGDisplayCreateUUIDFromDisplayID(number.unsignedIntValue);
    if (!uuid) return nil;
    NSString *value = CFBridgingRelease(CFUUIDCreateString(NULL, uuid));
    CFRelease(uuid);
    return value;
}

// -1 restores without writing, 0 follows the window, 1..N pin a display.
// An ordinal only means something for the exact list the owner saw.
- (NSDictionary *)place:(int32_t)choice revision:(uint32_t)seen {
    NSWindow *window = self.view.window;
    if (!window) return nil;
    NSMutableArray<NSScreen *> *screens = [NSMutableArray array];
    NSMutableArray<NSString *> *ids = [NSMutableArray array];
    NSMutableArray<NSString *> *labels = [NSMutableArray array];
    BOOL distinct = YES;
    for (NSScreen *screen in self.screens) {
        if (NSIsEmptyRect(screen.visibleFrame)) continue;
        NSString *key = [self identity:screen] ?: @"";
        if (!key.length || [ids containsObject:key]) distinct = NO;
        [ids addObject:key];
        [screens addObject:screen];
        [labels addObject:screens.count == 1 ? @"main" : direction(screens.firstObject.frame, screen.frame)];
    }
    if (!distinct || screens.count < 2) [labels removeAllObjects];
    if (![ids isEqualToArray:self.identities] || ![labels isEqualToArray:self.directions]) {
        self.identities = ids;
        self.directions = labels;
        self.revision++;
    }
    BOOL stale = choice >= 0 && (seen != self.revision || !labels.count || (NSUInteger)choice > labels.count);
    if (!stale && choice >= 0) {
        if (choice == 0) [self.defaults removeObjectForKey:self.preference];
        else [self.defaults setObject:ids[choice - 1] forKey:self.preference];
    }
    NSString *saved = [self.defaults stringForKey:self.preference];
    NSUInteger preferred = saved && distinct ? [ids indexOfObject:saved] : NSNotFound;
    NSScreen *current = window.screen;
    NSScreen *target = preferred != NSNotFound ? screens[preferred] :
        (current && [screens containsObject:current] ? current : screens.firstObject);
    self.deferred = window.inLiveResize || (window.styleMask & NSWindowStyleMaskFullScreen);
    if (target && !self.deferred) {
        NSRect area = target.visibleFrame;
        NSRect inner = { NSZeroPoint, self.content };
        NSSize outer = [window frameRectForContentRect:inner].size;
        NSSize minimum = [window frameRectForContentRect:NSMakeRect(0, 0, 350, 390)].size;
        minimum.width = MIN(minimum.width, area.size.width);
        minimum.height = MIN(minimum.height, area.size.height);
        NSRect frame = dockFrame(area, outer, minimum, self.left);
        if (!NSEqualSizes(window.minSize, minimum)) window.minSize = minimum;
        if (!NSEqualRects(window.frame, frame)) [window setFrame:frame display:YES];
    }
    NSNumber *selected = !saved ? @0 : (preferred == NSNotFound ? @(-1) : @(preferred + 1));
    return @{@"revision": @(self.revision), @"displays": labels, @"selected": selected, @"stale": @(stale)};
}

- (void)displaysChanged:(NSNotification *)note {
    if (note.object == self.view.window && !self.deferred) return;
    // Wait for the new work areas. Recover even while the page is suspended.
    dispatch_async(dispatch_get_main_queue(), ^{
        [self place:-1 revision:0];
        [self.view evaluateJavaScript:@"window.dispatchEvent(new Event('chausar-dock-displays'))"
                    completionHandler:nil];
    });
}

- (void)observe:(WKWebView *)view {
    self.view = view;
    self.defaults = NSUserDefaults.standardUserDefaults;
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(displaysChanged:)
        name:NSApplicationDidChangeScreenParametersNotification object:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(displaysChanged:)
        name:NSWindowDidEndLiveResizeNotification object:view.window];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(displaysChanged:)
        name:NSWindowDidExitFullScreenNotification object:view.window];
}

- (void)dealloc { [NSNotificationCenter.defaultCenter removeObserver:self]; }
@end

static char dockControllerKey;

char *chausar_place_dock(void *raw, const char *profile, uint8_t left, uint8_t size,
                         uint32_t revision, int32_t choice) {
    if (!raw || !profile || !NSThread.isMainThread) return NULL;
    WKWebView *view = (__bridge WKWebView *)raw;
    if (!view.window) return NULL;
    ChausarDockPlacement *dock = objc_getAssociatedObject(view, &dockControllerKey);
    if (!dock) {
        dock = [ChausarDockPlacement new];
        objc_setAssociatedObject(view, &dockControllerKey, dock, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        [dock observe:view];
    }
    dock.preference = [@"Chausar.Dock.Display." stringByAppendingString:@(profile)];
    dock.left = left;
    dock.content = size == 0 ? NSMakeSize(370, 490) :
                   size == 2 ? NSMakeSize(500, 740) : NSMakeSize(410, 610);
    NSDictionary *menu = [dock place:choice revision:revision];
    if (!menu) return NULL;
    NSData *data = [NSJSONSerialization dataWithJSONObject:menu options:0 error:nil];
    NSString *json = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
    return json ? strdup(json.UTF8String) : NULL;
}
