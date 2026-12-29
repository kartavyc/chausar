// Exercise the native selector and encoder with invented objects and pixels.
// Never call either OS capture entry point, enumerate windows or ask for access.
#import "../../src/platform/capture.m"
#include <assert.h>

@interface Fixture : NSObject
@property CGWindowID windowID;
@property CGRect frame;
@property NSInteger windowLayer;
@property BOOL isOnScreen, isActive;
@property (copy) NSString *title;
@property pid_t processID;
@property BOOL isTerminated;
@property (copy) NSString *bundleIdentifier;
@end

@implementation Fixture
- (pid_t)processIdentifier { return self.processID; }
- (instancetype)owningApplication { return self; }
@end

static void applicationIdentity(void) {
    Fixture *first = [Fixture new];
    Fixture *replacement = [Fixture new];
    first.processID = replacement.processID = 42;
    first.bundleIdentifier = replacement.bundleIdentifier = @"dev.example.fixture";
    assert(sameOwner((id)first, (id)first, 42, first.bundleIdentifier));
    assert(!sameOwner((id)first, (id)replacement, 42, first.bundleIdentifier));
    assert(!sameOwner((id)first, nil, 42, first.bundleIdentifier));
    assert(!sameOwner((id)first, (id)first, 42, @"dev.example.other"));
    assert(!sameOwner((id)first, (id)first, 41, first.bundleIdentifier));
    first.isTerminated = YES;
    assert(!sameOwner((id)first, (id)first, 42, first.bundleIdentifier));
}

API_AVAILABLE(macos(14.2))
static void selection(void) {
    CGRect bounds = CGRectMake(-300, 40, 200, 60);
    Fixture *window = [Fixture new];
    window.windowID = 7;
    window.frame = bounds;
    window.isOnScreen = window.isActive = YES;
    window.processID = 42;
    window.bundleIdentifier = @"dev.example.fixture";
    window.title = @"Draft";
    Fixture *other = [Fixture new];
    other.windowID = 8;
    SCWindow *(^selectOne)(NSArray *) = ^(NSArray *list) {
        return selectedWindow(list, 7, 42, bounds, @"dev.example.fixture", @"Draft");
    };
    assert(selectOne(@[other, window]) == (id)window);
    assert(!selectOne(@[other]));
    assert(!selectOne(@[window, window]));
    window.isOnScreen = NO;
    assert(!selectOne(@[window]));
    window.isOnScreen = YES;
    window.windowLayer = 1;
    assert(!selectOne(@[window]));
    window.windowLayer = 0;
    window.processID++;
    assert(!selectOne(@[window]));
    window.processID--;
    window.bundleIdentifier = @"dev.example.other";
    assert(!selectOne(@[window]));
    window.bundleIdentifier = @"dev.example.fixture";
    window.frame = CGRectOffset(bounds, 1, 0);
    assert(!selectOne(@[window]));
    window.frame = bounds;
    window.title = @"Other";
    assert(!selectOne(@[window]));
}

int main(void) {
    @autoreleasepool {
        NSMutableDictionary *session = [@{(__bridge NSString *)kCGSessionOnConsoleKey: @YES,
            (__bridge NSString *)kCGSessionLoginDoneKey: @YES, (__bridge NSString *)kCGSessionUserIDKey: @501} mutableCopy];
        assert(sessionState(session, 501) == 0);
        assert(sessionState(session, 502) == 2 && sessionState(nil, 501) == 2);
        session[@"CGSSessionScreenIsLocked"] = @YES;
        assert(sessionState(session, 501) == 1);
        session[@"CGSSessionScreenIsLocked"] = @"unknown";
        assert(sessionState(session, 501) == 2);
        session[@"CGSSessionScreenIsLocked"] = @NO;
        session[(__bridge NSString *)kCGSessionOnConsoleKey] = @NO;
        assert(sessionState(session, 501) == 2);
        applicationIdentity();
        if (@available(macOS 14.2, *)) selection();
        assert(!fits(0, 10) && !fits(INFINITY, 10) && !fits(16384, 16384));
        CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
        CGContextRef context = CGBitmapContextCreate(NULL, 40, 12, 8, 0, rgb, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
        CGContextSetRGBFillColor(context, 1, 0, 0, 1);
        CGContextFillRect(context, CGRectMake(0, 0, 40, 12));
        CGImageRef image = CGBitmapContextCreateImage(context);
        void (^deliver)(Completion) = ^(Completion done) { done(image, nil); };
        NSData *data = picture(40, 12, deliver);
        assert(data.length > 8 && memcmp(data.bytes, "\x89PNG\r\n\x1a\n", 8) == 0);
        assert(!picture(39, 12, deliver));
        assert(!picture(40, 12, ^(Completion done) { done(NULL, nil); }));
        assert(!picture(40, 12, ^(Completion done) {
            done(image, [NSError errorWithDomain:@"fixture" code:1 userInfo:nil]);
        }));
        CGImageRelease(image);
        CGContextRelease(context);
        CGColorSpaceRelease(rgb);
    }
}
