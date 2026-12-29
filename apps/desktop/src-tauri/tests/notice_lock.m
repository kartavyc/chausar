// Runs with an in-memory notification center. No permissions or system delivery.
#import "../src/notify/mac.m"
#include <assert.h>

@interface TestCenter : NSObject
@property(nonatomic, strong) NSMutableArray *pending;
@property(nonatomic, strong) NSMutableArray *delivered;
@property(nonatomic, copy) void (^complete)(NSError *);
@end
@implementation TestCenter
- (void)getPendingNotificationRequestsWithCompletionHandler:(void (^)(NSArray *))reply {
    reply(self.pending.copy);
}
- (void)getDeliveredNotificationsWithCompletionHandler:(void (^)(NSArray *))reply {
    reply(self.delivered.copy);
}
- (void)removePendingNotificationRequestsWithIdentifiers:(NSArray *)ids {
    for (UNNotificationRequest *item in self.pending.copy)
        if ([ids containsObject:item.identifier]) [self.pending removeObject:item];
}
- (void)removeDeliveredNotificationsWithIdentifiers:(NSArray *)ids {
    for (UNNotification *item in self.delivered.copy)
        if ([ids containsObject:[[item request] identifier]]) [self.delivered removeObject:item];
}
- (void)addNotificationRequest:(UNNotificationRequest *)request withCompletionHandler:(void (^)(NSError *))reply {
    self.complete = reply;
}
@end

@interface Delivered : NSObject
@property(nonatomic, strong) UNNotificationRequest *request;
@end
@implementation Delivered
@end

static UNNotificationRequest *notice(NSString *key, bool preview) {
    UNMutableNotificationContent *content = [UNMutableNotificationContent new];
    content.title = @"Fixture";
    if (preview) content.userInfo = @{@"preview": @YES, @"epoch": @(chausar_preview_epoch())};
    return [UNNotificationRequest requestWithIdentifier:[prefix stringByAppendingString:key]
                                               content:content trigger:nil];
}

int main(void) {
    @autoreleasepool {
        TestCenter *center = [TestCenter new];
        UNNotificationRequest *generic = notice(@"generic", false);
        UNNotificationRequest *old = notice(@"old", true);
        UNNotificationRequest *late = notice(@"late", true);
        Delivered *shown = [Delivered new];
        shown.request = old;
        center.pending = [@[generic, notice(@"private", true)] mutableCopy];
        center.delivered = [@[shown] mutableCopy];
        submit((id)center, late);
        assert(center.complete);
        clear_previews((id)center);
        assert([center.pending isEqual:@[generic]]);
        assert(center.delivered.count == 0);
        // The OS accepted the earlier request after both lists were examined.
        [center.pending addObject:late];
        shown.request = late;
        [center.delivered addObject:shown];
        center.complete(nil);
        assert([center.pending isEqual:@[generic]]);
        assert(center.delivered.count == 0);
        center.complete = nil;
        submit((id)center, old);
        assert(!center.complete);
        submit((id)center, notice(@"after-unlock", true));
        assert(center.complete);
    }
}
