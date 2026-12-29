// Compile the native implementation with a synthetic selection source and speaker.
#import "../src/selection_reader.m"
#include <assert.h>

typedef struct {
    int snapshots;
    int reads;
    int preparations;
    int plays;
} Calls;

static Calls expect(NSArray<NSNumber *> *statuses, NSArray<NSString *> *fields, NSArray<NSValue *> *ranges,
                    NSArray<NSString *> *texts, bool voice, bool current, ReaderResult expected) {
    __block Calls calls = {};
    ReaderResult result = read_checked(^ReaderResult(Selection *selection) {
        NSUInteger step = calls.snapshots++;
        ReaderResult status = [statuses[step] intValue];
        if (status != ReaderStarted) return status;
        NSRange range = [ranges[step] rangeValue];
        *selection = (Selection){.element = fields[step], .range = CFRangeMake(range.location, range.length)};
        return ReaderStarted;
    }, ^NSString *(id element) {
        assert([element isEqual:fields[calls.reads]]);
        return texts[calls.reads++];
    }, ^bool(NSString *text) {
        assert([text isEqual:texts[0]]);
        calls.preparations++;
        return voice;
    }, ^bool(const Selection *selection) {
        assert([selection->element isEqual:fields[1]]);
        return current;
    }, ^(NSString *text) {
        assert([text isEqual:texts[0]]);
        calls.plays++;
    });
    assert(result == expected);
    assert(calls.plays == (expected == ReaderStarted ? 1 : 0));
    return calls;
}

static NSValue *range(NSUInteger location, NSUInteger length) {
    return [NSValue valueWithRange:NSMakeRange(location, length)];
}

static void check_selection(void) {
    NSArray *ok = @[@(ReaderStarted), @(ReaderStarted)];
    NSArray *sameField = @[@"fixture A", @"fixture A"];
    NSArray *sameRange = @[range(30, 4), range(30, 4)];
    NSArray *sameText = @[@"Test", @"Test"];
    Calls valid = expect(ok, sameField, sameRange, sameText, true, true, ReaderStarted);
    assert(valid.snapshots == 2 && valid.reads == 2 && valid.preparations == 1);
    assert(expect(@[@(ReaderStarted), @(ReaderPermission)], sameField, sameRange, @[@"Test"], true, true, ReaderPermission).reads == 1);
    assert(expect(ok, sameField, @[range(LONG_MAX, 4)], @[], true, true, ReaderNoSelection).reads == 0);
    assert(expect(@[@(ReaderPermission)], @[], @[], @[], true, true, ReaderPermission).reads == 0);
    assert(expect(@[@(ReaderSecure)], @[], @[], @[], true, true, ReaderSecure).reads == 0);
    assert(expect(@[@(ReaderNoSelection)], @[], @[], @[], true, true, ReaderNoSelection).reads == 0);
    assert(expect(@[@(ReaderChanged)], @[], @[], @[], true, false, ReaderChanged).reads == 0);
    assert(expect(ok, sameField, @[range(0, 0)], @[], true, true, ReaderNoSelection).reads == 0);
    assert(expect(ok, sameField, @[range(0, MaxSelection + 1)], @[], true, true, ReaderTooLong).reads == 0);
    NSString *longText = [@"x" stringByPaddingToLength:MaxSelection + 1 withString:@"x" startingAtIndex:0];
    assert(expect(ok, sameField, sameRange, @[longText], true, true, ReaderTooLong).preparations == 0);
    assert(expect(ok, sameField, sameRange, @[@" \t\n "], true, true, ReaderNoSelection).preparations == 0);
    assert(expect(ok, sameField, sameRange, @[@"Hi"], true, true, ReaderChanged).preparations == 0);
    assert(expect(@[@(ReaderStarted), @(ReaderSecure)], sameField, sameRange, @[@"Test"], true, true, ReaderSecure).reads == 1);
    assert(expect(ok, @[@"fixture A", @"fixture B"], sameRange, @[@"Test"], true, true, ReaderChanged).reads == 1);
    assert(expect(ok, sameField, @[range(30, 4), range(32, 4)], @[@"Test"], true, true, ReaderChanged).reads == 1);
    expect(ok, sameField, sameRange, @[@"Test", @"Text"], true, true, ReaderChanged);
    expect(ok, sameField, sameRange, sameText, true, false, ReaderChanged);
    expect(ok, sameField, sameRange, sameText, false, true, ReaderNoVoice);

    NSString *unicode = @"नमस्ते 🌼";
    NSArray *unicodeRange = @[range(0, unicode.length), range(0, unicode.length)];
    expect(ok, sameField, unicodeRange, @[unicode, unicode], true, true, ReaderStarted);
    assert([speech_language(unicode) isEqualToString:@"hi"]);
    assert([speech_language(@"Test 🌼") isEqualToString:@"en"]);
}

@interface FakeSpeaker : NSObject
@property(nonatomic) NSUInteger pauses;
@property(nonatomic) NSUInteger resumes;
@property(nonatomic) NSUInteger stops;
@property(nonatomic) BOOL responds;
@end

@implementation FakeSpeaker
- (BOOL)pauseSpeakingAtBoundary:(AVSpeechBoundary)boundary {
    assert(boundary == AVSpeechBoundaryImmediate);
    self.pauses++;
    return self.responds;
}
- (BOOL)continueSpeaking {
    self.resumes++;
    return self.responds;
}
- (BOOL)stopSpeakingAtBoundary:(AVSpeechBoundary)boundary {
    assert(boundary == AVSpeechBoundaryImmediate);
    self.stops++;
    return self.responds;
}
@end

static unsigned completions;
static void mark_finished(ReaderResult result) {
    assert(result == ReaderStarted);
    completions++;
}

static void check_controls(void) {
    NSMutableDictionary *session = [@{(__bridge NSString *)kCGSessionUserIDKey: @501,
        (__bridge NSString *)kCGSessionOnConsoleKey: @YES, (__bridge NSString *)kCGSessionLoginDoneKey: @YES} mutableCopy];
    assert(chausar_ax_session(session, 501));
    assert(!chausar_ax_session(nil, 501) && !chausar_ax_session(session, 502));
    session[@"CGSSessionScreenIsLocked"] = @YES;
    assert(!chausar_ax_session(session, 501));
    session[@"CGSSessionScreenIsLocked"] = @"unknown";
    assert(!chausar_ax_session(session, 501));
    NSString *home = NSProcessInfo.processInfo.environment[@"CHAUSAR_HOME"];
    assert(home.length);
    NSString *file = [home stringByAppendingPathComponent:@"selection-reader-v1.plist"];
    chausar_selection_reader_install(file.fileSystemRepresentation, mark_finished);
    float normal = reading_rate();
    chausar_selection_reader_slow(true);
    assert(reading_rate() < normal);
    chausar_selection_reader_slow(false);
    assert(reading_rate() == normal);
    FakeSpeaker *fake = [FakeSpeaker new];
    speaker = (id)fake;
    reading = (id)[NSObject new];
    playback = ReaderPlaying;
    chausar_selection_reader_pause_or_resume();
    assert(chausar_selection_reader_playback() == ReaderPlaying);
    fake.responds = YES;
    chausar_selection_reader_pause_or_resume();
    assert(chausar_selection_reader_playback() == ReaderPaused && fake.pauses == 2);
    chausar_selection_reader_pause_or_resume();
    assert(chausar_selection_reader_playback() == ReaderPlaying && fake.resumes == 1);
    chausar_selection_reader_pause_or_resume();
    AVSpeechUtterance *old = reading;
    chausar_selection_reader_stop();
    assert(chausar_selection_reader_playback() == ReaderIdle && fake.stops == 1 && !speaker && !reading);

    speaker = (id)fake;
    reading = (id)[NSObject new];
    playback = ReaderPlaying;
    completions = 0;
    complete(speaker, old);
    assert(chausar_selection_reader_playback() == ReaderPlaying && completions == 0);
    complete(speaker, reading);
    assert(chausar_selection_reader_playback() == ReaderIdle && completions == 1 && !speaker && !reading);
}

int main(void) {
    @autoreleasepool {
        check_selection();
        check_controls();
        chausar_selection_reader_shutdown();
    }
    puts("Synthetic selection and playback checks passed.");
}
