// Selection and playback stay in the Mac shell. Only status codes cross into Rust.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <AVFoundation/AVFoundation.h>
#import <Carbon/Carbon.h>
#include <stdbool.h>
#import "selection_access.h"

#import "selection_reader.h"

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
    if (!first.element || first.range.location < 0 || first.range.length <= 0
        || first.range.location > LONG_MAX - first.range.length) return ReaderNoSelection;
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
    if (result == ReaderSecure || result == ReaderPermission) return result;
    if (result != ReaderStarted || !last.element || !CFEqual((__bridge CFTypeRef)first.element, (__bridge CFTypeRef)last.element)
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
@property(nonatomic, strong) NSRunningApplication *owner;
@property(nonatomic, strong) id window;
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
        && !self.owner.isTerminated && [self.owner isEqual:NSWorkspace.sharedWorkspace.frontmostApplication];
}

- (AXError)copy:(CFStringRef)name of:(AXUIElementRef)element to:(CFTypeRef *)value {
    if (![self current]) return kAXErrorCannotComplete;
    return chausar_ax_copy(element, name, value);
}

- (id)focusedField {
    id app = CFBridgingRelease(AXUIElementCreateApplication(self.pid));
    if (!app) return nil;
    CFTypeRef value = NULL;
    AXError result = [self copy:kAXFocusedUIElementAttribute of:(__bridge AXUIElementRef)app to:&value];
    id field = CFBridgingRelease(value);
    if (result != kAXErrorSuccess || !chausar_ax_element(field)) {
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
        if (chausar_ax_secure(role)) return ReaderSecure;

        value = NULL;
        result = [self copy:kAXSubroleAttribute of:element to:&value];
        id subrole = CFBridgingRelease(value);
        if (result == kAXErrorSuccess) {
            if (![subrole isKindOfClass:NSString.class]) return ReaderNoSelection;
            if (chausar_ax_secure(subrole)) return ReaderSecure;
        } else if (result != kAXErrorNoValue && result != kAXErrorAttributeUnsupported) {
            return ReaderNoSelection;
        }

        if ([role isEqual:(__bridge id)kAXWindowRole]) {
            if (!self.window) self.window = node;
            return [self.window isEqual:node] ? ReaderStarted : ReaderChanged;
        }
        if ([role isEqual:(__bridge id)kAXApplicationRole]) return ReaderNoSelection;
        value = NULL;
        result = [self copy:kAXParentAttribute of:element to:&value];
        node = CFBridgingRelease(value);
        if (result != kAXErrorSuccess || !chausar_ax_element(node)) {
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
    if (!AXIsProcessTrusted()) return ReaderPermission;
    if (!chausar_ax_available()) return ReaderChanged;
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
        && range.length == selection->range.length
        && [self checkField:(__bridge AXUIElementRef)focus] == ReaderStarted
        && chausar_ax_available() && [self current];
}

- (NSString *)textFrom:(id)element {
    id focus = [self focusedField];
    if (!focus || !CFEqual((__bridge CFTypeRef)focus, (__bridge CFTypeRef)element)
        || [self checkField:(__bridge AXUIElementRef)focus] != ReaderStarted || !chausar_ax_available()) return nil;
    CFTypeRef value = NULL;
    AXError result = [self copy:kAXSelectedTextAttribute of:(__bridge AXUIElementRef)element to:&value];
    id text = CFBridgingRelease(value);
    return result == kAXErrorSuccess && [text isKindOfClass:NSString.class] ? text : nil;
}
@end

static BOOL apple_voice(NSString *identifier) {
    return [identifier isKindOfClass:NSString.class] && identifier.length <= 256
        && ([identifier hasPrefix:@"com.apple.voice."] || [identifier hasPrefix:@"com.apple.ttsbundle."]);
}

static BOOL matches_voice(AVSpeechSynthesisVoice *voice, NSString *language) {
    return apple_voice(voice.identifier) && ([voice.language isEqualToString:language]
        || [voice.language hasPrefix:[language stringByAppendingString:@"-"]]);
}

static AVSpeechSynthesisVoice *choose_voice(NSString *language, NSString *preferred,
        NSArray<AVSpeechSynthesisVoice *> *voices, AVSpeechSynthesisVoice *(^resolve)(NSString *)) {
    // Only resolve IDs advertised by the system, never arbitrary IDs from disk.
    AVSpeechSynthesisVoice *fallback = nil;
    for (AVSpeechSynthesisVoice *candidate in voices) {
        if (!matches_voice(candidate, language)) continue;
        BOOL selected = [candidate.identifier isEqualToString:preferred];
        if (fallback && !selected) continue;
        AVSpeechSynthesisVoice *voice = resolve(candidate.identifier);
        if (![voice.identifier isEqualToString:candidate.identifier] || !matches_voice(voice, language)) continue;
        if (!preferred || selected) return voice;
        fallback = voice;
    }
    return fallback;
}

NSArray<AVSpeechSynthesisVoice *> *chausar_reader_voices(NSString *language) {
    NSMutableArray *installed = [NSMutableArray array];
    for (AVSpeechSynthesisVoice *voice in AVSpeechSynthesisVoice.speechVoices) {
        if (!matches_voice(voice, language)) continue;
        AVSpeechSynthesisVoice *resolved = [AVSpeechSynthesisVoice voiceWithIdentifier:voice.identifier];
        if ([resolved.identifier isEqualToString:voice.identifier] && matches_voice(resolved, language))
            [installed addObject:resolved];
    }
    return installed;
}

@implementation ChausarReaderPreferences {
    NSString *_path;
    NSMutableDictionary *_values;
}

- (instancetype)initWithPath:(NSString *)path {
    if (!(self = [super init])) return nil;
    _path = [path copy];
    _values = [NSMutableDictionary dictionary];
    NSDictionary *attrs = [NSFileManager.defaultManager attributesOfItemAtPath:path error:nil];
    if (![attrs.fileType isEqual:NSFileTypeRegular] || attrs.fileSize > 4096
        || attrs.fileOwnerAccountID.unsignedIntValue != getuid()) return self;
    NSDictionary *stored = [NSDictionary dictionaryWithContentsOfURL:[NSURL fileURLWithPath:path] error:nil];
    for (NSString *key in @[@"en", @"hi"]) {
        if (apple_voice(stored[key])) _values[key] = stored[key];
    }
    if ([reader_speeds() containsObject:stored[@"speed"]]) _values[@"speed"] = stored[@"speed"];
    return self;
}

- (NSString *)voiceFor:(NSString *)language { return _values[language]; }
- (NSInteger)speed { return [_values[@"speed"] integerValue] ?: 100; }

- (BOOL)choose:(NSString *)key value:(id)value {
    if ([key isEqual:@"speed"]) {
        if (![reader_speeds() containsObject:value]) return NO;
    } else if (!([key isEqual:@"en"] || [key isEqual:@"hi"]) || (value && !apple_voice(value))) {
        return NO;
    }
    _values[key] = value;
    // The engine's local home already exists. A failed save still works for this session.
    return [_values writeToURL:[NSURL fileURLWithPath:_path] error:nil];
}
@end

// Main thread only. Install once for the local desktop, independently of chat and its accounts.
static ChausarReaderPreferences *preferences;
static void (*changed)(ReaderResult);
static AVSpeechSynthesizer *speaker;
static AVSpeechUtterance *reading;
static ReaderPlayback playback;

void chausar_selection_reader_install(const char *path, void (*callback)(ReaderResult)) {
    NSString *file = [NSFileManager.defaultManager stringWithFileSystemRepresentation:path length:strlen(path)];
    preferences = [[ChausarReaderPreferences alloc] initWithPath:file];
    changed = callback;
}

ChausarReaderPreferences *chausar_reader_preferences(void) { return preferences; }
void chausar_reader_changed(ReaderResult result) { if (changed) changed(result); }
bool chausar_selection_reader_is_slow(void) { return preferences.speed < 100; }
void chausar_selection_reader_slow(bool enabled) {
    chausar_reader_changed([preferences choose:@"speed" value:enabled ? @80 : @100] ? ReaderStarted : ReaderNotSaved);
}

static float reading_rate(void) {
    return AVSpeechUtteranceDefaultSpeechRate * preferences.speed / 100.0f;
}

static void complete(AVSpeechSynthesizer *source, AVSpeechUtterance *utterance) {
    if (source != speaker || utterance != reading) return;
    reading = nil;
    speaker = nil;
    playback = ReaderIdle;
    chausar_reader_changed(ReaderStarted);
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

// Once accepted, playback owns only the utterance and speaker. It never
// consults the frontmost app again, even when resuming after an app switch.
static void begin_reading(AVSpeechSynthesizer *prepared, AVSpeechUtterance *utterance,
                          AVSpeechSynthesisVoice *voice) {
    static ChausarSelectionSpeechDelegate *delegate;
    if (!delegate) delegate = [ChausarSelectionSpeechDelegate new];
    speaker = prepared;
    speaker.delegate = delegate;
    reading = utterance;
    reading.voice = voice;
    reading.rate = reading_rate();
    playback = ReaderPlaying;
    [speaker speakUtterance:reading];
}

static ReaderResult start_reading(void) {
    @autoreleasepool {
        if (playback != ReaderIdle) return ReaderStarted;
        if (!chausar_selection_reader_allowed()) return ReaderPermission;
        NSRunningApplication *owner = NSWorkspace.sharedWorkspace.frontmostApplication;
        pid_t pid = owner.processIdentifier;
        if (pid <= 0 || pid == NSProcessInfo.processInfo.processIdentifier) return ReaderNoSelection;
        ChausarSelectionAttempt *attempt = [ChausarSelectionAttempt new];
        attempt.pid = pid;
        attempt.owner = owner;
        attempt.expires = NSProcessInfo.processInfo.systemUptime + 0.65;
        __block AVSpeechSynthesisVoice *voice = nil;
        __block AVSpeechSynthesizer *prepared = nil;
        return read_checked(^ReaderResult(Selection *selection) { return [attempt snapshot:selection]; },
            ^NSString *(id field) { return [attempt textFrom:field]; },
            ^bool(NSString *text) {
                NSString *language = speech_language(text);
                voice = choose_voice(language, [preferences voiceFor:language], AVSpeechSynthesisVoice.speechVoices,
                    ^AVSpeechSynthesisVoice *(NSString *identifier) {
                        return [AVSpeechSynthesisVoice voiceWithIdentifier:identifier];
                    });
                if (voice) prepared = [AVSpeechSynthesizer new];
                return prepared != nil;
            },
            ^bool(const Selection *selection) { return [attempt isStillSelected:selection]; },
            ^(NSString *text) {
                begin_reading(prepared, [AVSpeechUtterance speechUtteranceWithString:text], voice);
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
    AVSpeechSynthesizer *previous = speaker;
    reading = nil;
    speaker = nil;
    playback = ReaderIdle;
    [previous stopSpeakingAtBoundary:AVSpeechBoundaryImmediate];
}

void chausar_selection_reader_toggle(void) {
    if (!changed) return;
    if (playback == ReaderIdle) {
        chausar_reader_changed(start_reading());
    } else {
        chausar_selection_reader_stop();
        chausar_reader_changed(ReaderStarted);
    }
}

void chausar_selection_reader_shutdown(void) {
    changed = NULL;
    chausar_selection_reader_stop();
    chausar_selection_reader_panel(false);
    preferences = nil;
}
