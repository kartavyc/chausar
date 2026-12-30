// No NSApplication, monitor enumeration, preferences domain or real window.
#import "../src/dock/placement.m"
#include <assert.h>

@interface FixtureScreen : NSObject
@property(nonatomic, copy) NSString *name;
@property(nonatomic) NSRect frame;
@property(nonatomic) NSRect visibleFrame;
@property(nonatomic) CGFloat backingScaleFactor;
@end
@implementation FixtureScreen
@end

static FixtureScreen *screen(NSString *name, CGFloat x, CGFloat y, CGFloat scale) {
    FixtureScreen *s = [FixtureScreen new];
    s.name = name;
    s.frame = NSMakeRect(x, y, 1440, 900);
    s.visibleFrame = NSMakeRect(x + 50, y + 34, 1390, 840);
    s.backingScaleFactor = scale;
    return s;
}

@interface FixtureWindow : NSObject
@property(nonatomic) NSRect frame;
@property(nonatomic) NSSize minSize;
@property(nonatomic) BOOL inLiveResize;
@property(nonatomic) NSWindowStyleMask styleMask;
@property(nonatomic, strong) FixtureScreen *screen;
@property(nonatomic) NSUInteger changes;
@end
@implementation FixtureWindow
- (id)window { return self; }
- (NSRect)frameRectForContentRect:(NSRect)rect {
    rect.size.height += 28;
    return rect;
}
- (void)setFrame:(NSRect)frame display:(BOOL)display {
    assert(display);
    self.frame = frame;
}
- (void)evaluateJavaScript:(NSString *)code completionHandler:(id)callback {
    assert([code isEqualToString:@"window.dispatchEvent(new Event('chausar-dock-displays'))"]);
    assert(!callback);
    self.changes++;
}
@end

@interface FixtureDock : ChausarDockPlacement
@property(nonatomic, copy) NSArray *connected;
@end
@implementation FixtureDock
- (NSArray *)screens { return self.connected; }
- (NSString *)identity:(NSScreen *)screen { return ((FixtureScreen *)(id)screen).name; }
@end

static FixtureDock *restart(FixtureWindow *window, id saved, NSArray *screens) {
    FixtureDock *dock = [FixtureDock new];
    dock.view = (id)window;
    dock.connected = screens;
    dock.defaults = saved;
    dock.preference = @"fixture-one";
    dock.content = NSMakeSize(410, 610);
    return dock;
}

static void changed(FixtureDock *dock, NSArray *screens) {
    dock.connected = screens;
    FixtureWindow *window = (id)dock.view;
    NSUInteger count = window.changes;
    [dock displaysChanged:[NSNotification notificationWithName:NSApplicationDidChangeScreenParametersNotification
                                                      object:nil]];
    CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.02, false);
    assert(window.changes == count + 1);
}

// A small in-memory double for only the three selectors used by the controller.
@interface FixturePreferences : NSObject
@property(nonatomic, strong) NSMutableDictionary *values;
@end
@implementation FixturePreferences
- (void)setObject:(id)object forKey:(NSString *)key { self.values[key] = object; }
- (void)removeObjectForKey:(NSString *)key { [self.values removeObjectForKey:key]; }
- (NSString *)stringForKey:(NSString *)key { return self.values[key]; }
@end

int main(void) {
    @autoreleasepool {
        FixturePreferences *saved = [FixturePreferences new];
        saved.values = [NSMutableDictionary dictionary];
        FixtureWindow *window = [FixtureWindow new];
        FixtureScreen *main = screen(@"private-A", 0, 0, 2);
        FixtureScreen *left = screen(@"private-B", -1440, -180, 1);
        FixtureScreen *above = screen(@"private-C", 0, 900, 2);
        FixtureScreen *below = screen(@"private-D", 0, -900, 1);
        NSArray *all = @[main, left, above, below];
        window.screen = main;
        FixtureDock *dock = restart(window, saved, all);
        NSDictionary *menu = [dock place:-1 revision:0];
        assert(([menu[@"displays"] isEqual:@[@"main", @"left", @"above", @"below"]]));
        assert(![menu.description containsString:@"private"]);
        assert([menu[@"selected"] intValue] == 0 && !saved.values.count);
        assert(NSEqualRects(window.frame, NSMakeRect(1014, 50, 410, 638)));
        uint32_t revision = [menu[@"revision"] unsignedIntValue];
        menu = [dock place:2 revision:revision];
        assert([menu[@"selected"] intValue] == 2);
        assert(NSEqualRects(window.frame, NSMakeRect(-426, -130, 410, 638)));

        // New controller, fresh screen objects, different enumeration and scale.
        left = screen(@"private-B", -1440, -180, 2);
        dock = restart(window, saved, @[main, above, left]);
        dock.left = YES;
        dock.content = NSMakeSize(500, 740);
        menu = [dock place:-1 revision:0];
        assert([menu[@"selected"] intValue] == 3);
        assert(NSEqualRects(window.frame, NSMakeRect(-1374, -130, 500, 768)));
        revision = [menu[@"revision"] unsignedIntValue];

        // A stale menu cannot accidentally pin the replacement display.
        window.screen = left;
        changed(dock, @[main, below]);
        assert(NSContainsRect(main.visibleFrame, window.frame));
        menu = [dock place:2 revision:revision];
        assert([menu[@"stale"] boolValue] && [menu[@"selected"] intValue] == -1);
        assert([saved.values[@"fixture-one"] isEqual:left.name]);
        changed(dock, @[]);
        changed(dock, @[main]);
        assert(![[dock place:-1 revision:0][@"displays"] count]);
        assert(NSContainsRect(main.visibleFrame, window.frame));
        changed(dock, @[main, left]);
        assert(NSContainsRect(left.visibleFrame, window.frame));

        // Even a work area smaller than the normal minimum keeps the title reachable.
        left.visibleFrame = NSMakeRect(-540, -780, 300, 350);
        changed(dock, @[main, left]);
        assert(NSEqualRects(left.visibleFrame, window.frame));
        assert(NSEqualSizes(window.minSize, window.frame.size));
        dock.preference = @"fixture-two";
        window.screen = main;
        menu = [dock place:-1 revision:0];
        assert([menu[@"selected"] intValue] == 0 && NSContainsRect(main.visibleFrame, window.frame));
        assert(NSEqualSizes(window.minSize, NSMakeSize(350, 418)));
        dock.preference = @"fixture-one";
        revision = [menu[@"revision"] unsignedIntValue];
        assert([[dock place:99 revision:revision][@"stale"] boolValue]);
        assert([[dock place:0 revision:revision][@"selected"] intValue] == 0);
        assert(!saved.values.count);

        // Exercise the exported bridge with the same fixture controller.
        objc_setAssociatedObject(window, &dockControllerKey, dock, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        char *response = chausar_place_dock((__bridge void *)window, "fixture", 0, 0, revision, 1);
        assert(response && !strstr(response, "private") && !strstr(response, "fixture"));
        NSData *json = [NSData dataWithBytes:response length:strlen(response)];
        free(response);
        NSDictionary *reply = [NSJSONSerialization JSONObjectWithData:json options:0 error:nil];
        assert([reply[@"selected"] intValue] == 1 && ![reply[@"stale"] boolValue]);
        assert(NSEqualRects(window.frame, NSMakeRect(1054, 50, 370, 518)));

        // Keep a manual resize. Only retry after resizing if a move was deferred.
        NSNotification *ended = [NSNotification notificationWithName:NSWindowDidEndLiveResizeNotification
                                                               object:window];
        window.frame = NSMakeRect(300, 200, 500, 560);
        [dock displaysChanged:ended];
        window.inLiveResize = YES;
        changed(dock, @[left]);
        assert(NSEqualRects(window.frame, NSMakeRect(300, 200, 500, 560)));
        window.inLiveResize = NO;
        [dock displaysChanged:ended];
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.02, false);
        assert(NSContainsRect(left.visibleFrame, window.frame));
        dock.connected = @[main, screen(main.name, 1440, 0, 1)];
        assert(![[dock place:-1 revision:0][@"displays"] count]);
    }
}
