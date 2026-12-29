// Internal to the native reader. No selected text crosses the shell boundary.
#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#include <stdbool.h>

typedef NS_ENUM(int, ReaderResult) {
    ReaderStarted, ReaderPermission, ReaderSecure, ReaderNoSelection,
    ReaderTooLong, ReaderChanged, ReaderNoVoice, ReaderNotSaved
};
typedef NS_ENUM(int, ReaderPlayback) { ReaderIdle, ReaderPlaying, ReaderPaused };

static inline NSArray<NSNumber *> *reader_speeds(void) { return @[@60, @80, @100, @120, @140]; }

@interface ChausarReaderPreferences : NSObject
- (instancetype)initWithPath:(NSString *)path;
- (NSString *)voiceFor:(NSString *)language;
- (NSInteger)speed;
- (BOOL)choose:(NSString *)key value:(id)value;
@end

NSArray<AVSpeechSynthesisVoice *> *chausar_reader_voices(NSString *language);
ChausarReaderPreferences *chausar_reader_preferences(void);
void chausar_reader_changed(ReaderResult result);
void chausar_selection_reader_toggle(void);
ReaderPlayback chausar_selection_reader_playback(void);
void chausar_selection_reader_pause_or_resume(void);
void chausar_selection_reader_stop(void);
void chausar_selection_reader_panel(bool visible);
void chausar_selection_reader_sync(bool hindi);
