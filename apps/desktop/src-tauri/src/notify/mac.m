// Install before AppKit finishes launching. The system may deliver the same
// response before the engine or its first webview exists. No URL or work
// identifier goes in userInfo, and dismissal never opens anything.
#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#include <stdatomic.h>

static NSString *const prefix = @"chausar.notice.";
static void (*activate)(const char *);

@interface ChausarNotices : NSObject <UNUserNotificationCenterDelegate>
@end
@implementation ChausarNotices
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))complete {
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
static void hide_previews(__unused NSNotification *event) {
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    [center getDeliveredNotificationsWithCompletionHandler:^(NSArray<UNNotification *> *items) {
        NSMutableArray *ids = [NSMutableArray array];
        for (UNNotification *item in items) {
            if ([item.request.identifier hasPrefix:prefix] && [item.request.content.userInfo[@"preview"] boolValue])
                [ids addObject:item.request.identifier];
        }
        if (ids.count) [center removeDeliveredNotificationsWithIdentifiers:ids];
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
            object:nil queue:nil usingBlock:^(NSNotification *event) { hide_previews(event); }];
        [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceSessionDidResignActiveNotification
            object:nil queue:nil usingBlock:^(NSNotification *event) { hide_previews(event); }];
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
        [center removeAllPendingNotificationRequests];
        [center removeAllDeliveredNotifications];
    }
}

void chausar_notice_show(const char *key, const char *title, const char *body, bool test, bool preview) {
    @autoreleasepool {
        if (!delegate) return;
        NSString *identifier = [prefix stringByAppendingString:@(key)];
        UNMutableNotificationContent *content = [UNMutableNotificationContent new];
        content.title = @(title);
        content.body = @(body);
        if (preview) content.userInfo = @{@"preview": @YES};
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
                if (granted) [center addNotificationRequest:request withCompletionHandler:nil];
            }];
        } else {
            [center addNotificationRequest:request withCompletionHandler:nil];
        }
    }
}
