// Compile the native implementation with a synthetic selection source and speaker.
#import "../src/selection_reader.m"
#import "../src/selection_panel.m"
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

@interface FakeUtterance : NSObject
@property(nonatomic) id voice;
@property(nonatomic) float rate;
@end
@implementation FakeUtterance
@end

@interface FakeSpeaker : NSObject
@property(nonatomic, weak) id delegate;
@property(nonatomic, weak) id spoken;
@property(nonatomic) NSUInteger pauses;
@property(nonatomic) NSUInteger resumes;
@property(nonatomic) NSUInteger stops;
@property(nonatomic) BOOL responds;
@end

@implementation FakeSpeaker
- (void)speakUtterance:(id)utterance { self.spoken = utterance; }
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

@interface FakeVoice : NSObject
@property(nonatomic) NSString *identifier;
@property(nonatomic) NSString *language;
@end
@implementation FakeVoice
@end

static AVSpeechSynthesisVoice *voice(NSString *identifier, NSString *language) {
    FakeVoice *item = [FakeVoice new];
    item.identifier = identifier;
    item.language = language;
    return (id)item;
}

static void check_voices(void) {
    AVSpeechSynthesisVoice *en = voice(@"com.apple.voice.a", @"en-IN");
    AVSpeechSynthesisVoice *en2 = voice(@"com.apple.ttsbundle.b", @"en-US");
    AVSpeechSynthesisVoice *hi = voice(@"com.apple.voice.c", @"hi-IN");
    AVSpeechSynthesisVoice *external = voice(@"third.party.voice.d", @"en");
    NSArray *all = @[external, hi, en, en2];
    AVSpeechSynthesisVoice *(^resolve)(NSString *) = ^AVSpeechSynthesisVoice *(NSString *identifier) {
        assert(![identifier isEqual:external.identifier]);
        for (AVSpeechSynthesisVoice *candidate in all) {
            if ([candidate.identifier isEqual:identifier]) return candidate;
        }
        assert(false);
        return nil;
    };
    assert(choose_voice(@"en", nil, all, resolve) == en);
    assert(choose_voice(@"en", en2.identifier, all, resolve) == en2);
    assert(choose_voice(@"hi", en.identifier, all, resolve) == hi);
    assert(choose_voice(@"en", @"com.apple.voice.removed", all, resolve) == en);
    assert(!choose_voice(@"hi", hi.identifier, @[en], resolve));
    assert(!choose_voice(@"en", external.identifier, @[external], resolve));
    assert(!choose_voice(@"en", en.identifier, @[], resolve));
    // A voice can disappear between listing and resolution. Recheck its identity and language.
    assert(choose_voice(@"en", en.identifier, all, ^AVSpeechSynthesisVoice *(NSString *identifier) {
        return [identifier isEqual:en.identifier] ? nil : en2;
    }) == en2);
    assert(!choose_voice(@"en", en.identifier, @[en], ^AVSpeechSynthesisVoice *(NSString *identifier) {
        return voice(identifier, @"hi-IN");
    }));
    assert(!choose_voice(@"en", nil, @[en], ^AVSpeechSynthesisVoice *(__unused NSString *identifier) {
        return en2;
    }));
}

@interface FakeChoice : NSObject
@property(nonatomic) NSArray *representedObject;
@end
@implementation FakeChoice
@end

static void pick(NSArray *values) {
    FakeChoice *item = [FakeChoice new];
    item.representedObject = values;
    [[ChausarReaderMenu new] choose:(id)item];
}

static void check_preferences(void) {
    NSString *home = NSProcessInfo.processInfo.environment[@"CHAUSAR_HOME"];
    NSString *file = [home stringByAppendingPathComponent:@"selection-reader-v1.plist"];
    NSString *other = [home stringByAppendingPathComponent:@"other.plist"];
    NSString *en = @"com.apple.ttsbundle.b";
    NSString *hi = @"com.apple.voice.c";
    pick(@[@"en", en]);
    pick(@[@"hi", hi]);
    pick(@[@"speed", @120]);
    assert(![preferences choose:@"speed" value:@180]);
    assert(![preferences choose:@"en" value:@"third.party.d"]);
    assert(![preferences choose:@"text" value:@"Fictional selection"]);
    NSDictionary *expected = @{@"en": en, @"hi": hi, @"speed": @120};
    assert([[NSDictionary dictionaryWithContentsOfURL:[NSURL fileURLWithPath:file] error:nil] isEqual:expected]);

    chausar_selection_reader_shutdown();
    chausar_selection_reader_install(other.fileSystemRepresentation, mark_finished);
    assert(![preferences voiceFor:@"en"] && ![preferences voiceFor:@"hi"] && preferences.speed == 100);
    assert(!chausar_selection_reader_visible());
    chausar_selection_reader_shutdown();
    chausar_selection_reader_install(file.fileSystemRepresentation, mark_finished);
    assert([[preferences voiceFor:@"en"] isEqual:en] && [[preferences voiceFor:@"hi"] isEqual:hi]);
    assert(preferences.speed == 120 && !chausar_selection_reader_is_slow());

    pick(@[@"en"]);
    assert(![preferences voiceFor:@"en"] && [[preferences voiceFor:@"hi"] isEqual:hi]);
    for (NSNumber *speed in reader_speeds()) {
        pick(@[@"speed", speed]);
        assert(chausar_selection_reader_is_slow() == (speed.integerValue < 100));
        assert(reading_rate() == AVSpeechUtteranceDefaultSpeechRate * speed.integerValue / 100.0f);
    }
    NSDictionary *bad = @{@"en": @42, @"hi": @"third.party.voice.d", @"speed": @"140"};
    assert([bad writeToURL:[NSURL fileURLWithPath:other] error:nil]);
    ChausarReaderPreferences *invalid = [[ChausarReaderPreferences alloc] initWithPath:other];
    assert(![invalid voiceFor:@"en"] && ![invalid voiceFor:@"hi"] && invalid.speed == 100);
    NSString *missing = [home stringByAppendingPathComponent:@"missing/reader.plist"];
    ChausarReaderPreferences *temporary = [[ChausarReaderPreferences alloc] initWithPath:missing];
    assert(![temporary choose:@"speed" value:@80] && temporary.speed == 80);
}

static void check_panel_and_shutdown(void) {
    chausar_selection_reader_sync(false);
    assert([primary_title(ReaderIdle) isEqual:@"Read selection"]);
    assert([primary_title(ReaderPlaying) isEqual:@"Stop"]);
    assert([pause_title(ReaderPaused) isEqual:@"Resume reading"]);
    assert([settings_title() isEqual:@"Voice and speed"]);
    chausar_selection_reader_sync(true);
    assert([primary_title(ReaderIdle) isEqual:@"चुना पाठ सुनें"]);
    assert([primary_title(ReaderPaused) isEqual:@"बंद करें"]);
    assert([pause_title(ReaderPlaying) isEqual:@"थोड़ी देर रोकें"]);
    assert([settings_title() isEqual:@"आवाज़ और गति"]);

    FakeSpeaker *fake = [FakeSpeaker new];
    fake.responds = YES;
    FakeUtterance *first = [FakeUtterance new];
    AVSpeechSynthesisVoice *hi = voice([preferences voiceFor:@"hi"], @"hi-IN");
    pick(@[@"speed", @80]);
    begin_reading((id)fake, (id)first, hi);
    assert(fake.spoken == first && first.voice == hi && first.rate == reading_rate());
    // Changing focus, locale or settings must never restart speech or reread the source.
    chausar_selection_reader_sync(false);
    chausar_selection_reader_panel(false);
    pick(@[@"speed", @120]);
    pick(@[@"hi"]);
    assert(playback == ReaderPlaying && reading == (id)first && first.rate < reading_rate() && first.voice == hi);
    chausar_selection_reader_pause_or_resume();
    assert(playback == ReaderPaused);
    chausar_selection_reader_toggle();
    assert(fake.stops == 1 && !speaker && !reading && playback == ReaderIdle);

    FakeUtterance *second = [FakeUtterance new];
    begin_reading((id)fake, (id)second, hi);
    complete((id)fake, (id)first);
    assert(reading == (id)second && second.rate == reading_rate() && playback == ReaderPlaying);
    unsigned before = completions;
    [fake.delegate speechSynthesizer:(id)fake didCancelSpeechUtterance:(id)second];
    // Run the delegate's queued callback on the main thread, without a real speech service.
    dispatch_async(dispatch_get_main_queue(), ^{ CFRunLoopStop(CFRunLoopGetMain()); });
    CFRunLoopRunInMode(kCFRunLoopDefaultMode, 1.0, false);
    assert(playback == ReaderIdle && !speaker && !reading && completions == before + 1);
    FakeUtterance *third = [FakeUtterance new];
    begin_reading((id)fake, (id)third, hi);
    before = completions;
    chausar_selection_reader_shutdown();
    complete((id)fake, (id)third);
    assert(fake.stops == 2 && !speaker && !reading && playback == ReaderIdle);
    assert(!preferences && !changed && completions == before);
}

int main(void) {
    @autoreleasepool {
        check_selection();
        check_controls();
        check_voices();
        check_preferences();
        check_panel_and_shutdown();
    }
    puts("Synthetic selection, voice, preference, panel state and playback checks passed.");
}
