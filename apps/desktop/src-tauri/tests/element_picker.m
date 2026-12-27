#include <assert.h>
#import "../src/element_picker.m"

static id position(CGPoint point) {
    return CFBridgingRelease(AXValueCreate(kAXValueCGPointType, &point));
}

static id size(CGSize size) {
    return CFBridgingRelease(AXValueCreate(kAXValueCGSizeType, &size));
}

static NSMutableDictionary *fixture(void) {
    return [@{
        @"line": [@{@"AXRole": @"AXStaticText", @"AXValue": @"  Ready\nfor review ",
                   @"AXParent": @"group", @"AXPosition": position(CGPointMake(110, 110)),
                   @"AXSize": size(CGSizeMake(80, 20))} mutableCopy],
        @"group": [@{@"AXRole": @"AXGroup", @"AXTitle": @"Milestones",
                    @"AXParent": @"window", @"AXPosition": position(CGPointMake(105, 105)),
                    @"AXSize": size(CGSizeMake(100, 30))} mutableCopy],
        @"window": [@{@"AXRole": @"AXWindow", @"AXTitle": @"Sample document",
                     @"AXPosition": position(CGPointMake(100, 100)),
                     @"AXSize": size(CGSizeMake(400, 300))} mutableCopy],
    } mutableCopy];
}

static NSDictionary *select_fixture(NSDictionary *nodes, NSMutableArray *reads) {
    CopyAttribute copy = ^AXError(id node, CFStringRef key, id __strong *out) {
        [reads addObject:@[node, (__bridge NSString *)key]];
        *out = nodes[node][(__bridge NSString *)key];
        return *out ? kAXErrorSuccess : kAXErrorNoValue;
    };
    return read_element(@"line", copy, ^bool(id node) { return node && nodes[node] != nil; },
                        CGRectMake(100, 100, 400, 300), CGPointMake(120, 120), @"Fixture");
}

static void no_content_reads(NSArray *reads) {
    for (NSArray *read in reads)
        assert((![@[@"AXTitle", @"AXDescription", @"AXValue", @"AXChildren", @"AXSelectedText"] containsObject:read[1]]));
}

static NSDictionary *window(CGWindowID number, int sharing) {
    id bounds = CFBridgingRelease(CGRectCreateDictionaryRepresentation(CGRectMake(0, 0, 100, 100)));
    return @{(__bridge NSString *)kCGWindowNumber: @(number),
             (__bridge NSString *)kCGWindowAlpha: @1,
             (__bridge NSString *)kCGWindowLayer: @0,
             (__bridge NSString *)kCGWindowOwnerPID: @101,
             (__bridge NSString *)kCGWindowBounds: bounds,
             (__bridge NSString *)kCGWindowSharingState: @(sharing)};
}

int main(void) {
    @autoreleasepool {
        NSMutableDictionary *nodes = fixture();
        NSMutableArray *reads = [NSMutableArray array];
        NSDictionary *result = select_fixture(nodes, reads);
        assert(([result isEqual:@{@"status": @"picked", @"app": @"Fixture", @"role": @"text",
                                 @"text": @"Ready for review", @"context": @"Milestones"}]));
        assert((![reads containsObject:@[@"group", @"AXValue"]]));
        assert((![reads containsObject:@[@"line", @"AXChildren"]]));

        for (NSString *node in @[@"line", @"group", @"window"]) {
            for (NSString *role in @[@"AXSecureTextField", @"AXProtectedContent"]) {
                nodes = fixture();
                nodes[node][@"AXSubrole"] = role;
                [reads removeAllObjects];
                assert([select_fixture(nodes, reads)[@"status"] isEqual:@"private"]);
                no_content_reads(reads);
            }
        }
        nodes = fixture();
        nodes[@"group"][@"AXRole"] = @"AXWebArea";
        [reads removeAllObjects];
        assert([select_fixture(nodes, reads)[@"status"] isEqual:@"private"]);
        no_content_reads(reads);

        nodes = fixture();
        nodes[@"line"][@"AXRole"] = @"AXTextField";
        [reads removeAllObjects];
        assert([select_fixture(nodes, reads)[@"status"] isEqual:@"unavailable"]);
        no_content_reads(reads);

        nodes = fixture();
        nodes[@"window"][@"AXTitle"] = @"निजी दस्तावेज़";
        [reads removeAllObjects];
        assert([select_fixture(nodes, reads)[@"status"] isEqual:@"private"]);
        assert((![reads containsObject:@[@"line", @"AXValue"]]));

        nodes = fixture();
        nodes[@"window"][@"AXSize"] = size(CGSizeMake(480, 300));
        [reads removeAllObjects];
        assert([select_fixture(nodes, reads)[@"status"] isEqual:@"unavailable"]);
        no_content_reads(reads);

        nodes = fixture();
        nodes[@"group"][@"AXParent"] = @"missing node";
        [reads removeAllObjects];
        assert([select_fixture(nodes, reads)[@"status"] isEqual:@"unavailable"]);
        no_content_reads(reads);

        nodes = fixture();
        nodes[@"line"][@"AXValue"] = @"-----BEGIN TEST PRIVATE KEY-----";
        assert([select_fixture(nodes, reads) isEqual:status(@"private")]);
        nodes = fixture();
        nodes[@"group"][@"AXTitle"] = [@"X" stringByPaddingToLength:180 withString:@"X" startingAtIndex:0];
        result = select_fixture(nodes, reads);
        assert([result[@"context"] length] == 160 && [result[@"context"] hasSuffix:@"…"]);
        assert([bounded(@"A👍B", 3) isEqual:@"A…"]);
        assert([bounded(@"{} हिन्दी", 80) isEqual:@"{} हिन्दी"]);

        assert(supported_app(@"com.apple.TextEdit"));
        for (NSString *bundle in @[@"com.apple.Passwords", @"com.agilebits.onepassword7", @"com.apple.Safari",
                                    @"com.google.Chrome", @"org.mozilla.firefox", @"unknown", @""])
            assert(!supported_app(bundle));
        NSArray *windows = @[window(10, 1), window(11, 0), window(12, 1)];
        PickWindow top = first_window(windows, CGPointMake(10, 10), [NSSet setWithObject:@10]);
        assert(top.id == 11 && !top.shareable);
        assert(!first_window(windows, CGPointMake(110, 10), [NSSet set]).id);
    }
}
