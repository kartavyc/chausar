#import <ApplicationServices/ApplicationServices.h>
#import <Foundation/Foundation.h>

// Use per-object timeouts and never wait indefinitely for another app's AX server.
static inline AXError chausar_ax_copy(AXUIElementRef element, CFStringRef name, CFTypeRef *value) {
    AXError result = AXUIElementSetMessagingTimeout(element, 0.10f);
    return result == kAXErrorSuccess ? AXUIElementCopyAttributeValue(element, name, value) : result;
}

static inline bool chausar_ax_secure(NSString *role) {
    return [role isEqual:(__bridge id)kAXSecureTextFieldSubrole];
}

static inline bool chausar_ax_element(id value) {
    return value && CFGetTypeID((__bridge CFTypeRef)value) == AXUIElementGetTypeID();
}

#include <unistd.h>
static inline bool chausar_ax_session(NSDictionary *session, uid_t uid) {
    id locked = session[@"CGSSessionScreenIsLocked"];
    id user = session[(__bridge NSString *)kCGSessionUserIDKey];
    return session[(__bridge NSString *)kCGSessionOnConsoleKey] == (__bridge id)kCFBooleanTrue
        && session[(__bridge NSString *)kCGSessionLoginDoneKey] == (__bridge id)kCFBooleanTrue
        && [user isKindOfClass:NSNumber.class] && [user unsignedIntValue] == uid
        && (!locked || locked == (__bridge id)kCFBooleanFalse);
}

static inline bool chausar_ax_available(void) {
    return AXIsProcessTrusted()
        && chausar_ax_session(CFBridgingRelease(CGSessionCopyCurrentDictionary()), getuid());
}
