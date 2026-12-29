// Install before AppKit finishes launching. The system may deliver the same
// response before the engine or its first webview exists. No URL or work
// identifier goes in userInfo, and dismissal never opens anything.
#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#include <stdatomic.h>

static NSString *const prefix = @"chausar.notice.";
static void (*activate)(const char *);

// A lock can occur after Rust has checked the reader but before the system
// has finished accepting a request. Invalidate those requests as a group.
static atomic_uint_fast64_t preview_epoch;
uint64_t chausar_preview_epoch(void) {
    return atomic_load(&preview_epoch);
}

static bool private_preview(UNNotificationRequest *request) {
    return [request.identifier hasPrefix:prefix] && [request.content.userInfo[@"preview"] boolValue];
}

static bool stale_preview(UNNotificationRequest *request) {
    return private_preview(request) &&
        [request.content.userInfo[@"epoch"] unsignedLongLongValue] != chausar_preview_epoch();
}

@interface ChausarNotices : NSObject <UNUserNotificationCenterDelegate>
@end
@implementation ChausarNotices
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))complete {
    if (stale_preview(notification.request)) {
        complete(UNNotificationPresentationOptionNone);
        return;
    }
    complete(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList);
}

- (void)userNotificationCenter:(UNUserNotificationCenter *)center
didReceiveNotificationResponse:(UNNotificationResponse *)response
         withCompletionHandler:(void (^)(void))complete {
    NSString *key = response.notification.request.identifier;
    if ([response.actionIdentifier isEqualToString:UNNotificationDefaultActionIdentifier] &&
        [key hasPrefix:prefix]) {
        activate([key substringFromIndex:prefix.length].UTF8String);
    }
    complete();
}
@end

static ChausarNotices *delegate;
static atomic_bool permitted;

static void check_permission(void) {
    [UNUserNotificationCenter.currentNotificationCenter getNotificationSettingsWithCompletionHandler:
        ^(UNNotificationSettings *settings) {
            permitted = settings.authorizationStatus == UNAuthorizationStatusAuthorized ||
                        settings.authorizationStatus == UNAuthorizationStatusProvisional;
        }];
}

bool chausar_notices_permitted(void) {
    return permitted;
}

void chausar_notices_enable(void) {
    @autoreleasepool {
        if (!delegate) return;
        [UNUserNotificationCenter.currentNotificationCenter requestAuthorizationWithOptions:UNAuthorizationOptionAlert
            completionHandler:^(BOOL granted, __unused NSError *error) { permitted = granted; }];
    }
}

// Never leave an earlier preview visible when this session locks. Generic
// notifications remain useful after unlocking.
static void clear_previews(UNUserNotificationCenter *center) {
    atomic_fetch_add(&preview_epoch, 1);
    [center getPendingNotificationRequestsWithCompletionHandler:^(NSArray<UNNotificationRequest *> *items) {
        NSMutableArray *ids = [NSMutableArray array];
        for (UNNotificationRequest *item in items) {
            if (stale_preview(item)) [ids addObject:item.identifier];
        }
        if (ids.count) {
            [center removePendingNotificationRequestsWithIdentifiers:ids];
            // A pending preview may have been delivered during the lookup.
            [center removeDeliveredNotificationsWithIdentifiers:ids];
        }
    }];
    [center getDeliveredNotificationsWithCompletionHandler:^(NSArray<UNNotification *> *items) {
        NSMutableArray *ids = [NSMutableArray array];
        for (UNNotification *item in items) {
            if (stale_preview(item.request)) [ids addObject:item.request.identifier];
        }
        if (ids.count) [center removeDeliveredNotificationsWithIdentifiers:ids];
    }];
}

static void submit(UNUserNotificationCenter *center, UNNotificationRequest *request) {
    __weak UNUserNotificationCenter *weakCenter = center;
    if (stale_preview(request)) return;
    [center addNotificationRequest:request withCompletionHandler:^(NSError *error) {
        if (!error && stale_preview(request)) {
            UNUserNotificationCenter *center = weakCenter;
            [center removePendingNotificationRequestsWithIdentifiers:@[request.identifier]];
            [center removeDeliveredNotificationsWithIdentifiers:@[request.identifier]];
        }
    }];
}

void chausar_notices_install(void (*callback)(const char *)) {
    @autoreleasepool {
        // The notification center requires an installed app identity.
        if (!NSBundle.mainBundle.bundleIdentifier) return;
        activate = callback;
        delegate = [ChausarNotices new];
        UNUserNotificationCenter.currentNotificationCenter.delegate = delegate;
        check_permission();
        [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationDidBecomeActiveNotification
            object:nil queue:nil usingBlock:^(__unused NSNotification *event) { check_permission(); }];
        [NSDistributedNotificationCenter.defaultCenter addObserverForName:@"com.apple.screenIsLocked"
            object:nil queue:nil usingBlock:^(__unused NSNotification *event) { clear_previews(UNUserNotificationCenter.currentNotificationCenter); }];
        [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceSessionDidResignActiveNotification
            object:nil queue:nil usingBlock:^(__unused NSNotification *event) { clear_previews(UNUserNotificationCenter.currentNotificationCenter); }];
    }
}

void chausar_notice_retire(const char *key) {
    @autoreleasepool {
        if (!delegate) return;
        UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
        NSArray *ids = @[[prefix stringByAppendingString:@(key)]];
        [center removePendingNotificationRequestsWithIdentifiers:ids];
        [center removeDeliveredNotificationsWithIdentifiers:ids];
    }
}

void chausar_notices_remove(void) {
    @autoreleasepool {
        if (!delegate) return;
        UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
        atomic_fetch_add(&preview_epoch, 1);
        [center removeAllPendingNotificationRequests];
        [center removeAllDeliveredNotifications];
    }
}

void chausar_notice_show(const char *key, const char *title, const char *body, bool test, bool preview, uint64_t epoch) {
    @autoreleasepool {
        if (!delegate) return;
        NSString *identifier = [prefix stringByAppendingString:@(key)];
        UNMutableNotificationContent *content = [UNMutableNotificationContent new];
        content.title = @(title);
        content.body = @(body);
        if (preview) content.userInfo = @{@"preview": @YES, @"epoch": @(epoch)};
        UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:identifier
                                                                              content:content
                                                                              trigger:nil];
        UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
        // Only explicit setup or a test can prompt. Never queue private text behind
        // a permission dialog, where the reader or settings could change.
        if (test) {
            [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert
                                  completionHandler:^(BOOL granted, __unused NSError *error) {
                permitted = granted;
                if (granted) submit(center, request);
            }];
        } else {
            submit(center, request);
        }
    }
}
