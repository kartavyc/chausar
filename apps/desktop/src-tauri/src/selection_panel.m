// The panel never becomes key. Every action is also available from the keyboard
// through the Chausar status menu, even if another app owns the global shortcut.
#import "selection_reader.h"

static bool hindi;
static NSString *t(NSString *en, NSString *hi) { return hindi ? hi : en; }

static NSString *primary_title(ReaderPlayback state) {
    return state == ReaderIdle ? t(@"Read selection", @"चुना पाठ सुनें") : t(@"Stop", @"बंद करें");
}

static NSString *pause_title(ReaderPlayback state) {
    return state == ReaderPaused ? t(@"Resume reading", @"फिर से सुनें") : t(@"Pause reading", @"थोड़ी देर रोकें");
}

static NSString *settings_title(void) { return t(@"Voice and speed", @"आवाज़ और गति"); }

@interface ChausarReaderMenu : NSObject
- (void)showAt:(NSView *)anchor;
@end

@implementation ChausarReaderMenu

- (void)choose:(NSMenuItem *)item {
    NSArray *choice = item.representedObject;
    BOOL saved = [chausar_reader_preferences() choose:choice.firstObject
                                               value:choice.count == 1 ? nil : choice.lastObject];
    chausar_reader_changed(saved ? ReaderStarted : ReaderNotSaved);
}

- (NSMenuItem *)option:(NSString *)name in:(NSMenu *)menu choice:(NSArray *)choice checked:(BOOL)checked {
    NSMenuItem *item = [menu addItemWithTitle:name action:@selector(choose:) keyEquivalent:@""];
    item.target = self;
    item.representedObject = choice;
    item.state = checked ? NSControlStateValueOn : NSControlStateValueOff;
    return item;
}

- (void)addLanguage:(NSString *)language title:(NSString *)title to:(NSMenu *)menu
             voices:(NSArray<AVSpeechSynthesisVoice *> *)voices {
    NSMenu *choices = [[NSMenu alloc] initWithTitle:title];
    NSString *preferred = [chausar_reader_preferences() voiceFor:language];
    NSString *automatic = t(@"Automatic", @"अपने आप चुनें");
    NSMenuItem *autoItem = [self option:automatic in:choices choice:@[language] checked:NO];
    NSString *selected = nil;
    for (AVSpeechSynthesisVoice *voice in voices) {
        NSString *name = [NSString stringWithFormat:@"%@ (%@)", voice.name, voice.language];
        if (voice.quality == AVSpeechSynthesisVoiceQualityEnhanced)
            name = [name stringByAppendingString:t(@" · Enhanced", @" · उन्नत")];
        if (@available(macOS 13, *)) {
            if (voice.quality == AVSpeechSynthesisVoiceQualityPremium)
                name = [name stringByAppendingString:t(@" · Premium", @" · प्रीमियम")];
        }
        BOOL checked = [preferred isEqual:voice.identifier];
        if (checked) selected = name;
        [self option:name in:choices choice:@[language, voice.identifier] checked:checked];
    }
    if (!selected) {
        autoItem.state = NSControlStateValueOn;
        if (!voices.count) {
            [choices addItemWithTitle:t(@"Add a voice in System Settings › Accessibility",
                                        @"सिस्टम सेटिंग्स › सुलभता में आवाज़ जोड़ें") action:nil keyEquivalent:@""];
        } else if (preferred) {
            [choices addItemWithTitle:t(@"Saved voice unavailable", @"सहेजी आवाज़ उपलब्ध नहीं है")
                               action:nil keyEquivalent:@""];
        }
    }
    NSString *label = voices.count ? (selected ?: automatic) : t(@"No installed voice", @"आवाज़ उपलब्ध नहीं है");
    NSMenuItem *row = [menu addItemWithTitle:[NSString stringWithFormat:@"%@ · %@", title, label]
                                      action:nil keyEquivalent:@""];
    row.submenu = choices;
}

- (void)showAt:(NSView *)anchor {
    NSMenu *menu = [[NSMenu alloc] initWithTitle:settings_title()];
    [menu addItemWithTitle:t(@"For the next selection", @"अगली बार चुने गए पाठ के लिए")
                    action:nil keyEquivalent:@""];
    [self addLanguage:@"en" title:t(@"English", @"अंग्रेज़ी") to:menu voices:chausar_reader_voices(@"en")];
    [self addLanguage:@"hi" title:t(@"Hindi", @"हिंदी") to:menu voices:chausar_reader_voices(@"hi")];
    [menu addItem:NSMenuItem.separatorItem];
    [menu addItemWithTitle:t(@"Speed", @"गति") action:nil keyEquivalent:@""];
    for (NSNumber *speed in reader_speeds()) {
        NSString *name = [NSString stringWithFormat:@"%@%%", speed];
        if (speed.integerValue == 100) name = t(@"100% · Normal", @"100% · सामान्य");
        [self option:name in:menu choice:@[@"speed", speed] checked:chausar_reader_preferences().speed == speed.integerValue];
    }
    NSPoint point = anchor ? NSMakePoint(0, -4) : NSEvent.mouseLocation;
    [menu popUpMenuPositioningItem:nil atLocation:point inView:anchor];
}
@end

void chausar_selection_reader_settings(void) {
    [[ChausarReaderMenu new] showAt:nil];
}

@interface ChausarReaderBackground : NSView
@end

@implementation ChausarReaderBackground
- (BOOL)mouseDownCanMoveWindow { return YES; }
- (void)drawRect:(NSRect)dirtyRect {
    [NSColor.windowBackgroundColor setFill];
    [[NSBezierPath bezierPathWithRoundedRect:self.bounds xRadius:14 yRadius:14] fill];
}
@end

@interface ChausarReaderButton : NSButton
@end

@implementation ChausarReaderButton
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)needsPanelToBecomeKey { return NO; }
@end

@interface ChausarReaderPanel : NSPanel
@property(nonatomic) NSButton *primary;
@property(nonatomic) NSButton *pauseButton;
@property(nonatomic) NSButton *settings;
@property(nonatomic) NSButton *hideButton;
@property(nonatomic) NSTextField *notice;
@end

static const CGFloat width = 296, height = 54;
static ChausarReaderPanel *panel;

static void label_button(NSButton *button, NSString *symbol, NSString *label) {
    button.image = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:nil];
    button.accessibilityLabel = label;
    button.toolTip = label;
}

@implementation ChausarReaderPanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }

- (NSButton *)buttonAt:(CGFloat)x action:(SEL)action {
    NSButton *button = [ChausarReaderButton buttonWithTitle:@"" target:self action:action];
    button.frame = NSMakeRect(x, 10, 34, 34);
    button.autoresizingMask = NSViewMinYMargin;
    button.bordered = NO;
    button.imagePosition = NSImageOnly;
    [self.contentView addSubview:button];
    return button;
}

- (instancetype)init {
    NSRect rect = NSMakeRect(0, 0, width, height);
    if (!(self = [super initWithContentRect:rect styleMask:NSWindowStyleMaskNonactivatingPanel
                                    backing:NSBackingStoreBuffered defer:NO])) return nil;
    self.level = NSFloatingWindowLevel;
    self.hidesOnDeactivate = NO;
    self.floatingPanel = YES;
    self.becomesKeyOnlyIfNeeded = YES;
    self.movableByWindowBackground = YES;
    self.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary;
    self.releasedWhenClosed = NO;
    self.restorable = NO;
    self.opaque = NO;
    self.backgroundColor = NSColor.clearColor;
    self.hasShadow = YES;
    self.contentView = [[ChausarReaderBackground alloc] initWithFrame:rect];

    self.primary = [self buttonAt:12 action:@selector(readOrStop:)];
    self.primary.frame = NSMakeRect(12, 10, 152, 34);
    self.primary.bordered = YES;
    self.primary.bezelStyle = NSBezelStyleRounded;
    self.primary.imagePosition = NSImageLeft;
    self.primary.bezelColor = [NSColor colorWithSRGBRed:47/255.0 green:182/255.0 blue:124/255.0 alpha:1];
    self.primary.contentTintColor = [NSColor colorWithSRGBRed:11/255.0 green:13/255.0 blue:14/255.0 alpha:1];
    self.pauseButton = [self buttonAt:170 action:@selector(pauseOrResume:)];
    self.settings = [self buttonAt:210 action:@selector(openSettings:)];
    self.hideButton = [self buttonAt:250 action:@selector(hideReader:)];
    self.notice = [NSTextField wrappingLabelWithString:@""];
    self.notice.font = [NSFont systemFontOfSize:13];
    self.notice.hidden = YES;
    [self.contentView addSubview:self.notice];
    return self;
}

- (void)readOrStop:(id)sender { chausar_selection_reader_toggle(); }
- (void)pauseOrResume:(id)sender {
    chausar_selection_reader_pause_or_resume();
    chausar_reader_changed(ReaderStarted);
}
- (void)openSettings:(NSButton *)sender { [[ChausarReaderMenu new] showAt:sender]; }
- (void)hideReader:(id)sender {
    chausar_selection_reader_panel(false);
    chausar_reader_changed(ReaderStarted);
}

- (void)showNotice:(NSString *)message {
    if (self.notice.hidden && !message) return;
    self.notice.hidden = !message;
    self.notice.stringValue = message ?: @"";
    CGFloat contentWidth = width - 32;
    CGFloat lines = message ? ceil([self.notice.cell cellSizeForBounds:
        NSMakeRect(0, 0, contentWidth, CGFLOAT_MAX)].height) : 0;
    NSRect frame = self.frame;
    CGFloat top = NSMaxY(frame);
    frame.size.height = height + (message ? lines + 12 : 0);
    frame.origin.y = top - frame.size.height;
    if (self.screen) frame.origin.y = MAX(frame.origin.y, NSMinY(self.screen.visibleFrame));
    [self setFrame:frame display:YES];
    self.notice.frame = NSMakeRect(16, 12, contentWidth, lines);
    if (message) {
        NSAccessibilityPostNotificationWithUserInfo(self, NSAccessibilityAnnouncementRequestedNotification, @{
            NSAccessibilityAnnouncementKey: message,
            NSAccessibilityPriorityKey: @(NSAccessibilityPriorityHigh),
        });
    }
}

- (void)sync {
    ReaderPlayback state = chausar_selection_reader_playback();
    self.title = t(@"Chausar selection reader", @"Chausar पाठ रीडर");
    self.primary.title = primary_title(state);
    label_button(self.primary, state == ReaderIdle ? @"play.fill" : @"stop.fill", primary_title(state));
    label_button(self.pauseButton, state == ReaderPaused ? @"play.fill" : @"pause.fill", pause_title(state));
    self.pauseButton.enabled = state != ReaderIdle;
    label_button(self.settings, @"slider.horizontal.3", settings_title());
    label_button(self.hideButton, @"xmark", t(@"Hide reader", @"रीडर छिपाएँ"));
    [self showNotice:nil];
}
@end

void chausar_selection_reader_sync(bool useHindi) {
    hindi = useHindi;
    [panel sync];
}

bool chausar_selection_reader_visible(void) { return panel != nil; }

void chausar_selection_reader_panel(bool visible) {
    if (!visible) {
        [panel orderOut:nil];
        [panel close];
        panel = nil;
    } else if (!panel) {
        NSScreen *screen = NSScreen.mainScreen ?: NSScreen.screens.firstObject;
        if (!screen) return;
        panel = [ChausarReaderPanel new];
        [panel sync];
        NSRect area = screen.visibleFrame;
        [panel setFrameTopLeftPoint:NSMakePoint(NSMaxX(area) - width - 24, NSMaxY(area) - 24)];
        [panel orderFrontRegardless];
    }
}

bool chausar_selection_reader_notice(const char *message) {
    if (!panel) return false;
    [panel showNotice:[NSString stringWithUTF8String:message]];
    return true;
}
