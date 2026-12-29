// Install before AppKit finishes launching. The system may deliver the same
// response before the engine or its first webview exists. No URL or work
// identifier goes in userInfo, and dismissal never opens anything.
#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#include <stdatomic.h>
#import <dispatch/dispatch.h>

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
    UNNotificationPresentationOptions options = UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList;
    if (notification.request.content.sound) options |= UNNotificationPresentationOptionSound;
    complete(options);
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
// Shared with permission() in mac.rs.
enum { NoticeUnavailable, NoticeAsk, NoticeBlocked, NoticeAllowed, NoticeSilent };
static atomic_int permission;
static void (*permissionChanged)(void);

static void check_permission(void) {
    [UNUserNotificationCenter.currentNotificationCenter getNotificationSettingsWithCompletionHandler:
        ^(UNNotificationSettings *settings) {
            int next = NoticeUnavailable;
            switch (settings.authorizationStatus) {
                case UNAuthorizationStatusNotDetermined: next = NoticeAsk; break;
                case UNAuthorizationStatusDenied: next = NoticeBlocked; break;
                case UNAuthorizationStatusAuthorized:
                case UNAuthorizationStatusProvisional:
                    next = settings.soundSetting == UNNotificationSettingEnabled ? NoticeAllowed : NoticeSilent;
                    break;
                default: break;
            }
            if (atomic_exchange(&permission, next) != next && permissionChanged) permissionChanged();
        }];
}

int chausar_notices_permission(void) {
    return permission;
}

void chausar_notices_enable(void) {
    @autoreleasepool {
        if (!delegate || permission != NoticeAsk) return;
        [UNUserNotificationCenter.currentNotificationCenter
            requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionSound
            completionHandler:^(__unused BOOL granted, __unused NSError *error) { check_permission(); }];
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

void chausar_notices_install(void (*callback)(const char *), void (*changed)(void)) {
    @autoreleasepool {
        // The notification center requires an installed app identity.
        if (!NSBundle.mainBundle.bundleIdentifier) return;
        activate = callback;
        permissionChanged = changed;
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

// The test has no click target or receipt. Only the explicit permission control
// may display the system prompt. Acceptance does not guarantee a visible banner.
static int submit_test(UNUserNotificationCenter *center, NSString *message, bool sound) {
    UNMutableNotificationContent *content = [UNMutableNotificationContent new];
    content.title = @"Chausar";
    content.body = message;
    if (sound) content.sound = UNNotificationSound.defaultSound;
    UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:@"chausar.test"
                                                                          content:content
                                                                          trigger:nil];
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block int accepted = 0;
    [center addNotificationRequest:request withCompletionHandler:^(NSError *error) {
        accepted = error ? 0 : 1;
        dispatch_semaphore_signal(done);
    }];
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC))) return -1;
    return accepted;
}

int chausar_notice_test(const char *message, bool sound) {
    @autoreleasepool {
        if (!delegate || (permission != NoticeAllowed && permission != NoticeSilent) || NSThread.isMainThread) return 0;
        return submit_test(UNUserNotificationCenter.currentNotificationCenter, @(message), sound);
    }
}

void chausar_notice_show(const char *key, const char *title, const char *body, bool sound, bool preview, uint64_t epoch) {
    @autoreleasepool {
        if (!delegate) return;
        NSString *identifier = [prefix stringByAppendingString:@(key)];
        UNMutableNotificationContent *content = [UNMutableNotificationContent new];
        content.title = @(title);
        content.body = @(body);
        if (sound) content.sound = UNNotificationSound.defaultSound;
        if (preview) content.userInfo = @{@"preview": @YES, @"epoch": @(epoch)};
        UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:identifier
                                                                              content:content
                                                                              trigger:nil];
        submit(UNUserNotificationCenter.currentNotificationCenter, request);
    }
}
