// Selection and playback stay in the Mac shell. Only status codes cross into Rust.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <AVFoundation/AVFoundation.h>
#import <Carbon/Carbon.h>
#include <stdbool.h>

typedef NS_ENUM(int, ReaderResult) {
    ReaderStarted, ReaderPermission, ReaderSecure, ReaderNoSelection,
    ReaderTooLong, ReaderChanged, ReaderNoVoice
};

typedef struct {
    __strong id element;
    CFRange range;
} Selection;

// Both the range advertised by the source and the actual UTF-16 length must fit.
static const CFIndex MaxSelection = 4000;

static ReaderResult read_checked(ReaderResult (^snapshot)(Selection *), NSString *(^read)(id),
                                 bool (^prepare)(NSString *), bool (^current)(const Selection *),
                                 void (^speak)(NSString *)) {
    Selection first = {}, last = {};
    ReaderResult result = snapshot(&first);
    if (result != ReaderStarted) return result;
    if (first.range.length > MaxSelection) return ReaderTooLong;
    if (first.range.location < 0 || first.range.length <= 0) return ReaderNoSelection;
    NSString *text = read(first.element);
    if (text.length > (NSUInteger)MaxSelection) return ReaderTooLong;
    if (text.length != (NSUInteger)first.range.length) return ReaderChanged;
    if (![text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].length) {
        return ReaderNoSelection;
    }

    // Preparing a voice can take time. Take a second snapshot without keeping any
    // text or element around for the next shortcut. The same range can now hold different text.
    bool voiceReady = prepare(text);
    result = snapshot(&last);
    if (result == ReaderSecure) return result;
    if (result != ReaderStarted || !CFEqual((__bridge CFTypeRef)first.element, (__bridge CFTypeRef)last.element)
        || first.range.location != last.range.location || first.range.length != last.range.length) {
        return ReaderChanged;
    }
    NSString *latest = read(last.element);
    if (!latest || ![text isEqualToString:latest] || !current(&last)) return ReaderChanged;
    if (!voiceReady) return ReaderNoVoice;
    speak(text);
    return ReaderStarted;
}

static NSString *speech_language(NSString *text) {
    for (NSUInteger i = 0; i < text.length; ++i) {
        unichar c = [text characterAtIndex:i];
        if (c >= 0x0904 && c <= 0x0939) return @"hi";
    }
    return @"en";
}

@interface ChausarSelectionAttempt : NSObject
@property(nonatomic) pid_t pid;
@property(nonatomic) NSTimeInterval expires;
- (bool)current;
- (ReaderResult)snapshot:(Selection *)selection;
- (bool)isStillSelected:(const Selection *)selection;
- (NSString *)textFrom:(id)element;
@end

@implementation ChausarSelectionAttempt

- (bool)current {
    return !IsSecureEventInputEnabled()
        && NSProcessInfo.processInfo.systemUptime < self.expires
        && NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier == self.pid;
}

- (AXError)copy:(CFStringRef)name of:(AXUIElementRef)element to:(CFTypeRef *)value {
    if (![self current]) return kAXErrorCannotComplete;
    // Set the timeout on this object only. No effect on the shell's other features.
    AXError result = AXUIElementSetMessagingTimeout(element, 0.10f);
    if (result != kAXErrorSuccess) return result;
    return AXUIElementCopyAttributeValue(element, name, value);
}

- (id)focusedField {
    id app = CFBridgingRelease(AXUIElementCreateApplication(self.pid));
    if (!app) return nil;
    CFTypeRef value = NULL;
    AXError result = [self copy:kAXFocusedUIElementAttribute of:(__bridge AXUIElementRef)app to:&value];
    id field = CFBridgingRelease(value);
    if (result != kAXErrorSuccess || !field || CFGetTypeID((__bridge CFTypeRef)field) != AXUIElementGetTypeID()) {
        return nil;
    }
    return field;
}

- (ReaderResult)checkField:(AXUIElementRef)field {
    id node = (__bridge id)field;
    for (unsigned depth = 0; depth < 16; ++depth) {
        AXUIElementRef element = (__bridge AXUIElementRef)node;
        pid_t pid = 0;
        if (AXUIElementGetPid(element, &pid) != kAXErrorSuccess || pid != self.pid) return ReaderNoSelection;

        CFTypeRef value = NULL;
        AXError result = [self copy:kAXRoleAttribute of:element to:&value];
        id role = CFBridgingRelease(value);
        if (result != kAXErrorSuccess || ![role isKindOfClass:NSString.class]) return ReaderNoSelection;
        if ([role isEqual:(__bridge id)kAXSecureTextFieldSubrole]) return ReaderSecure;

        value = NULL;
        result = [self copy:kAXSubroleAttribute of:element to:&value];
        id subrole = CFBridgingRelease(value);
        if (result == kAXErrorSuccess) {
            if (![subrole isKindOfClass:NSString.class]) return ReaderNoSelection;
            if ([subrole isEqual:(__bridge id)kAXSecureTextFieldSubrole]) return ReaderSecure;
        } else if (result != kAXErrorNoValue && result != kAXErrorAttributeUnsupported) {
            return ReaderNoSelection;
        }

        if ([role isEqual:(__bridge id)kAXWindowRole] || [role isEqual:(__bridge id)kAXApplicationRole]) {
            return ReaderStarted;
        }
        value = NULL;
        result = [self copy:kAXParentAttribute of:element to:&value];
        node = CFBridgingRelease(value);
        if (result != kAXErrorSuccess || !node || CFGetTypeID((__bridge CFTypeRef)node) != AXUIElementGetTypeID()) {
            return ReaderNoSelection;
        }
    }
    return ReaderNoSelection;
}

- (bool)rangeFor:(id)field to:(CFRange *)bounds {
    CFTypeRef value = NULL;
    AXError result = [self copy:kAXSelectedTextRangeAttribute of:(__bridge AXUIElementRef)field to:&value];
    id range = CFBridgingRelease(value);
    return result == kAXErrorSuccess && range && CFGetTypeID((__bridge CFTypeRef)range) == AXValueGetTypeID()
        && AXValueGetValue((__bridge AXValueRef)range, kAXValueCFRangeType, bounds);
}

- (ReaderResult)snapshot:(Selection *)selection {
    if (IsSecureEventInputEnabled()) return ReaderSecure;
    if (![self current]) return ReaderChanged;
    id field = [self focusedField];
    if (!field) return [self current] ? ReaderNoSelection : ReaderChanged;
    ReaderResult checked = [self checkField:(__bridge AXUIElementRef)field];
    if (checked != ReaderStarted) return [self current] ? checked : ReaderChanged;

    CFRange bounds;
    if (![self rangeFor:field to:&bounds]) {
        return [self current] ? ReaderNoSelection : ReaderChanged;
    }
    *selection = (Selection){.element = field, .range = bounds};
    return ReaderStarted;
}

- (bool)isStillSelected:(const Selection *)selection {
    id focus = [self focusedField];
    CFRange range;
    return focus && CFEqual((__bridge CFTypeRef)focus, (__bridge CFTypeRef)selection->element)
        && [self rangeFor:focus to:&range] && range.location == selection->range.location
        && range.length == selection->range.length && [self current];
}

- (NSString *)textFrom:(id)element {
    id focus = [self focusedField];
    if (!focus || !CFEqual((__bridge CFTypeRef)focus, (__bridge CFTypeRef)element)) return nil;
    CFTypeRef value = NULL;
    AXError result = [self copy:kAXSelectedTextAttribute of:(__bridge AXUIElementRef)element to:&value];
    id text = CFBridgingRelease(value);
    return result == kAXErrorSuccess && [text isKindOfClass:NSString.class] ? text : nil;
}
@end

static AVSpeechSynthesisVoice *installed_voice(NSString *language) {
    NSString *prefix = [language stringByAppendingString:@"-"];
    for (AVSpeechSynthesisVoice *voice in AVSpeechSynthesisVoice.speechVoices) {
        NSString *identifier = voice.identifier;
        if (([identifier hasPrefix:@"com.apple.voice."] || [identifier hasPrefix:@"com.apple.ttsbundle."])
            && ([voice.language isEqualToString:language] || [voice.language hasPrefix:prefix])) {
            // An identifier is available through this API only when its voice is installed.
            AVSpeechSynthesisVoice *installed = [AVSpeechSynthesisVoice voiceWithIdentifier:identifier];
            if (installed) return installed;
        }
    }
    return nil;
}

typedef NS_ENUM(int, ReaderPlayback) { ReaderIdle, ReaderPlaying, ReaderPaused };

// The shell calls these entry points on the main thread, as do the dispatched delegate updates.
static AVSpeechSynthesizer *speaker;
static AVSpeechUtterance *reading;
static ReaderPlayback playback;
static void (*finished)(void);

static void complete(AVSpeechSynthesizer *source, AVSpeechUtterance *utterance) {
    if (source != speaker || utterance != reading) return;
    reading = nil;
    speaker = nil;
    playback = ReaderIdle;
    if (finished) finished();
}

@interface ChausarSelectionSpeechDelegate : NSObject <AVSpeechSynthesizerDelegate>
@end

@implementation ChausarSelectionSpeechDelegate
- (void)speechSynthesizer:(AVSpeechSynthesizer *)source didFinishSpeechUtterance:(AVSpeechUtterance *)utterance {
    dispatch_async(dispatch_get_main_queue(), ^{ complete(source, utterance); });
}
- (void)speechSynthesizer:(AVSpeechSynthesizer *)source didCancelSpeechUtterance:(AVSpeechUtterance *)utterance {
    [self speechSynthesizer:source didFinishSpeechUtterance:utterance];
}
@end

bool chausar_selection_reader_allowed(void) { return AXIsProcessTrusted(); }

ReaderResult chausar_selection_reader_start(void (*on_finished)(void)) {
    @autoreleasepool {
        if (playback != ReaderIdle) return ReaderStarted;
        if (!chausar_selection_reader_allowed()) return ReaderPermission;
        pid_t pid = NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
        if (pid <= 0 || pid == NSProcessInfo.processInfo.processIdentifier) return ReaderNoSelection;
        ChausarSelectionAttempt *attempt = [ChausarSelectionAttempt new];
        attempt.pid = pid;
        attempt.expires = NSProcessInfo.processInfo.systemUptime + 0.65;
        __block AVSpeechSynthesisVoice *voice = nil;
        __block AVSpeechSynthesizer *prepared = nil;
        return read_checked(^ReaderResult(Selection *selection) { return [attempt snapshot:selection]; },
            ^NSString *(id field) { return [attempt textFrom:field]; },
            ^bool(NSString *text) {
                voice = installed_voice(speech_language(text));
                if (voice) prepared = [AVSpeechSynthesizer new];
                return prepared != nil;
            },
            ^bool(const Selection *selection) { return [attempt isStillSelected:selection]; },
            ^(NSString *text) {
                static ChausarSelectionSpeechDelegate *delegate;
                if (!delegate) delegate = [ChausarSelectionSpeechDelegate new];
                speaker = prepared;
                speaker.delegate = delegate;
                reading = [AVSpeechUtterance speechUtteranceWithString:text];
                reading.voice = voice;
                finished = on_finished;
                playback = ReaderPlaying;
                [speaker speakUtterance:reading];
            });
    }
}

ReaderPlayback chausar_selection_reader_playback(void) { return playback; }

void chausar_selection_reader_pause_or_resume(void) {
    if (playback == ReaderPlaying && [speaker pauseSpeakingAtBoundary:AVSpeechBoundaryImmediate]) {
        playback = ReaderPaused;
    } else if (playback == ReaderPaused && [speaker continueSpeaking]) {
        playback = ReaderPlaying;
    }
}

void chausar_selection_reader_stop(void) {
    [speaker stopSpeakingAtBoundary:AVSpeechBoundaryImmediate];
    reading = nil;
    speaker = nil;
    playback = ReaderIdle;
}
