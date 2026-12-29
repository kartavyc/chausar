// No NSApplication, screen lookup, WKWebView or actual window. Exercise the
// controller against a small object graph with the same property selectors.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#include <assert.h>

@interface TestEffect : NSObject
@property(nonatomic) NSUInteger autoresizingMask;
@property(nonatomic) NSVisualEffectBlendingMode blendingMode;
@property(nonatomic) NSVisualEffectMaterial material;
@property(nonatomic) NSVisualEffectState state;
@property(nonatomic, weak) id superview;
@end
@implementation TestEffect
- (void)removeFromSuperview { self.superview = nil; }
@end
#import "../src/appearance.m"

@interface TestBackdrop : ChausarBackdrop
@end
@implementation TestBackdrop
- (NSVisualEffectView *)makeEffect { return (id)[TestEffect new]; }
@end

@interface TestView : NSObject
@property(nonatomic, getter=isOpaque) BOOL opaque;
@property(nonatomic) BOOL drawsBackground;
@property(nonatomic) BOOL unavailable;
@property(nonatomic) BOOL accessibilityDisplayShouldReduceTransparency;
@property(nonatomic) BOOL accessibilityDisplayShouldIncreaseContrast;
@property(nonatomic, strong) NSColor *backgroundColor;
@property(nonatomic, strong) NSColor *underPageBackgroundColor;
@property(nonatomic) NSUInteger inserts;
@end
@implementation TestView
- (id)window { return self; }
- (id)superview { return self; }
- (NSRect)bounds { return NSMakeRect(0, 0, 560, 760); }
- (void)addSubview:(TestEffect *)effect positioned:(NSWindowOrderingMode)order relativeTo:(id)view {
    assert(order == NSWindowBelow && view == self);
    assert(effect.state == NSVisualEffectStateFollowsWindowActiveState);
    assert(effect.blendingMode == NSVisualEffectBlendingModeBehindWindow);
    assert(effect.autoresizingMask == (NSViewWidthSizable | NSViewHeightSizable));
    effect.superview = self;
    self.inserts++;
}
- (void)setValue:(id)value forKey:(NSString *)key {
    if (self.unavailable) [self setValue:value forUndefinedKey:key];
    else [super setValue:value forKey:key];
}
@end

static void displays(void) {
    NSRect primary = NSMakeRect(0, 32, 1200, 780);
    NSRect left = NSMakeRect(-1550, -100, 1550, 980);
    NSArray *both = @[[NSValue valueWithRect:primary], [NSValue valueWithRect:left]];
    for (NSValue *value in @[[NSValue valueWithRect:NSMakeRect(-1400, -50, 560, 760)],
                             [NSValue valueWithRect:NSMakeRect(-450, 40, 900, 670)]]) {
        assert(NSEqualRects(reachableFrame(value.rectValue, both), value.rectValue));
    }
    NSRect lost = NSMakeRect(-1510, 350, 1400, 850);
    assert(NSEqualRects(reachableFrame(lost, @[]), lost));
    assert(NSEqualRects(reachableFrame(lost, @[both.firstObject]), primary));
    NSRect tiny = NSMakeRect(0, 0, 310, 420);
    NSRect minimum = reachableFrame(lost, @[[NSValue valueWithRect:tiny]]);
    assert(NSWidth(minimum) == 380 && NSHeight(minimum) == 480 && NSMaxY(minimum) == NSMaxY(tiny));
    NSRect above = NSMakeRect(-700, 200, 560, 760);
    NSRect moved = reachableFrame(above, both);
    assert(NSContainsRect(left, moved) && NSWidth(moved) == 560 && NSHeight(moved) == 760);
}

int main(void) {
    @autoreleasepool {
        displays();
        TestView *view = [TestView new];
        view.opaque = YES;
        view.drawsBackground = YES;
        view.backgroundColor = NSColor.whiteColor;
        view.underPageBackgroundColor = NSColor.blackColor;
        ChausarBackdrop *backdrop = [TestBackdrop new];
        backdrop.view = (id)view;
        assert([backdrop apply:Solid restricted:NO] == Solid && view.opaque && view.inserts == 0);
        assert([backdrop apply:Blurred restricted:NO] == Blurred);
        assert([backdrop apply:Blurred restricted:NO] == Blurred && view.inserts == 1);
        assert(!view.opaque && !view.drawsBackground && view.backgroundColor == NSColor.clearColor);
        TestEffect *first = (id)backdrop.effect;
        assert(first.superview == view);
        assert([backdrop apply:Translucent restricted:NO] == Translucent);
        assert(!first.superview && !backdrop.effect && !view.opaque);
        view.accessibilityDisplayShouldReduceTransparency = YES;
        assert([backdrop apply:Blurred restricted:needsSolid((id)view)] == Accessibility);
        assert(view.opaque && view.drawsBackground && view.backgroundColor == NSColor.whiteColor);
        assert(view.underPageBackgroundColor == NSColor.blackColor);
        view.accessibilityDisplayShouldReduceTransparency = NO;
        view.accessibilityDisplayShouldIncreaseContrast = YES;
        assert([backdrop apply:Translucent restricted:needsSolid((id)view)] == Accessibility);
        view.accessibilityDisplayShouldIncreaseContrast = NO;
        assert([backdrop apply:Blurred restricted:needsSolid((id)view)] == Blurred);
        assert([backdrop apply:Solid restricted:NO] == Solid && view.opaque && !backdrop.effect);
        view.unavailable = YES;
        assert([backdrop apply:Blurred restricted:NO] == Unavailable && view.opaque && !backdrop.effect);
    }
}
