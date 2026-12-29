//! The menu is the only way to enable the shortcut. There is no engine or webview command.
use objc2::MainThreadMarker;
use std::ffi::{CString, c_char, c_int};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use tauri::menu::{CheckMenuItem, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const KEYS: &str = "CmdOrCtrl+Alt+Shift+R";
const PANEL: &str = "selection-reader-panel";
const READ: &str = "selection-reader-read";
const SETTINGS: &str = "selection-reader-settings";
const TOGGLE: &str = "selection-reader-toggle";
const PAUSE: &str = "selection-reader-pause";
const SLOW: &str = "selection-reader-slow";
const STOP: &str = "selection-reader-stop";
const HELP: &str = "selection-reader-help";
// Status codes from selection_reader.h.
const STARTED: c_int = 0;
const PERMISSION: c_int = 1;
const SECURE: c_int = 2;
const NO_SELECTION: c_int = 3;
const TOO_LONG: c_int = 4;
const NO_VOICE: c_int = 6;
const NOT_SAVED: c_int = 7;
const IDLE: c_int = 0;
const PAUSED: c_int = 2;

unsafe extern "C" {
    fn chausar_selection_reader_allowed() -> bool;
    fn chausar_selection_reader_install(path: *const c_char, changed: extern "C" fn(c_int));
    fn chausar_selection_reader_panel(visible: bool);
    fn chausar_selection_reader_visible() -> bool;
    fn chausar_selection_reader_sync(hindi: bool);
    fn chausar_selection_reader_notice(message: *const c_char) -> bool;
    fn chausar_selection_reader_settings();
    fn chausar_selection_reader_is_slow() -> bool;
    fn chausar_selection_reader_toggle();
    fn chausar_selection_reader_shutdown();
    fn chausar_selection_reader_playback() -> c_int;
    fn chausar_selection_reader_pause_or_resume();
    fn chausar_selection_reader_stop();
    fn chausar_selection_reader_slow(enabled: bool);
}

struct Controls {
    group: Submenu<Wry>,
    panel: CheckMenuItem<Wry>,
    read: MenuItem<Wry>,
    settings: MenuItem<Wry>,
    toggle: CheckMenuItem<Wry>,
    pause: MenuItem<Wry>,
    slow: CheckMenuItem<Wry>,
    stop: MenuItem<Wry>,
    help: MenuItem<Wry>,
    enabled: AtomicBool,
    hindi: AtomicBool,
}

impl Controls {
    fn t(&self, en: &'static str, hi: &'static str) -> &'static str {
        if self.hindi.load(Relaxed) { hi } else { en }
    }

    fn title(&self) -> &'static str {
        self.t("Read selected text", "चुना हुआ पाठ पढ़कर सुनाएँ")
    }

    fn reflect(&self, _main: MainThreadMarker) {
        // SAFETY: Playback state is read and written only on the Mac main thread.
        let (playback, visible, slow) = unsafe {
            chausar_selection_reader_sync(self.hindi.load(Relaxed));
            (
                chausar_selection_reader_playback(),
                chausar_selection_reader_visible(),
                chausar_selection_reader_is_slow(),
            )
        };
        let _ = self.panel.set_text(self.t("Show floating reader", "फ़्लोटिंग रीडर दिखाएँ"));
        let _ = self.panel.set_checked(visible);
        let _ = self.read.set_text(self.t("Read now", "अभी सुनें"));
        let _ = self.read.set_enabled(playback == IDLE);
        let _ = self.settings.set_text(self.t("Voice and speed…", "आवाज़ और गति…"));
        let _ = self.slow.set_checked(slow);
        let _ = self.group.set_text(self.title());
        let _ = self.toggle.set_text(self.t("Enable ⌥⇧⌘R for this session", "इस सत्र के लिए ⌥⇧⌘R चालू करें"));
        let _ = self.toggle.set_checked(self.enabled.load(Relaxed));
        let _ = self.pause.set_text(if playback == PAUSED {
            self.t("Resume reading", "फिर से पढ़ना शुरू करें")
        } else {
            self.t("Pause reading", "पढ़ना रोककर रखें")
        });
        let _ = self.slow.set_text(self.t("Read new selections more slowly", "नया चुना हुआ पाठ धीमे पढ़ें"));
        let _ = self.pause.set_enabled(playback != IDLE);
        let _ = self.stop.set_text(self.t("Stop reading", "पढ़ना बंद करें"));
        let _ = self.stop.set_enabled(playback != IDLE);
        let _ = self.help.set_text(self.t("How to read a selection…", "चुना हुआ पाठ कैसे सुनें…"));
    }

    fn permission(&self) -> &'static str {
        self.t(
            "In System Settings, open Privacy & Security, then Accessibility, and allow Chausar. If macOS asks you to relaunch Chausar, do so. Then select text in another app and try again.",
            "सिस्टम सेटिंग्स में गोपनीयता और सुरक्षा खोलें, फिर सुलभता में Chausar को अनुमति दें। अगर macOS Chausar को फिर से खोलने को कहे, तो ऐसा करें। फिर किसी दूसरे ऐप में पाठ चुनें और दोबारा कोशिश करें।",
        )
    }

    fn dialog(&self, app: &AppHandle, message: &'static str, kind: MessageDialogKind) {
        app.dialog()
            .message(message)
            .title(self.title())
            .buttons(crate::locale::ok(self.hindi.load(Relaxed)))
            .kind(kind)
            .show(|_| {});
    }
}

static APP: OnceLock<AppHandle> = OnceLock::new();

pub fn install(app: &AppHandle) -> tauri::Result<Submenu<Wry>> {
    let panel = CheckMenuItem::with_id(app, PANEL, "Show floating reader", true, false, None::<&str>)?;
    let read = MenuItem::with_id(app, READ, "Read now", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, SETTINGS, "Voice and speed…", true, None::<&str>)?;
    let toggle =
        CheckMenuItem::with_id(app, TOGGLE, "Enable ⌥⇧⌘R for this session", true, false, None::<&str>)?;
    let slow =
        CheckMenuItem::with_id(app, SLOW, "Read new selections more slowly", true, false, None::<&str>)?;
    let pause = MenuItem::with_id(app, PAUSE, "Pause reading", false, None::<&str>)?;
    let stop = MenuItem::with_id(app, STOP, "Stop reading", false, None::<&str>)?;
    let help = MenuItem::with_id(app, HELP, "How to read a selection…", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let group = Submenu::with_items(
        app,
        "Read selected text",
        true,
        &[&panel, &read, &pause, &stop, &sep, &settings, &slow, &toggle, &help],
    )?;
    app.manage(Controls {
        group: group.clone(),
        panel,
        read,
        settings,
        toggle,
        slow,
        pause,
        stop,
        help,
        enabled: AtomicBool::new(false),
        hindi: AtomicBool::new(false),
    });
    let _ = APP.set(app.clone());
    if let Some(main) = MainThreadMarker::new() {
        let path = app.state::<Arc<crate::Engine>>().home.join("selection-reader-v1.plist");
        let file = CString::new(path.as_os_str().as_encoded_bytes()).expect("local file path");
        // SAFETY: Native setup copies the path synchronously. The callback has static lifetime.
        unsafe { chausar_selection_reader_install(file.as_ptr(), changed) };
        app.state::<Controls>().reflect(main);
    }
    Ok(group)
}

pub fn language(app: &AppHandle, hindi: bool) {
    if let Some(state) = app.try_state::<Controls>()
        && state.hindi.swap(hindi, Relaxed) != hindi
    {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(main) = MainThreadMarker::new() {
                handle.state::<Controls>().reflect(main);
            }
        });
    }
}

pub fn menu_event(app: &AppHandle, id: &str) {
    let Some(main) = MainThreadMarker::new() else { return };
    let controls = app.state::<Controls>();
    match id {
        // SAFETY: Each is an explicit tray action on the main thread. Only READ reads a selection.
        PANEL => unsafe { chausar_selection_reader_panel(!chausar_selection_reader_visible()) },
        READ => {
            // SAFETY: The callback refreshes both controls and any inline warning.
            unsafe { chausar_selection_reader_toggle() };
            return;
        }
        SETTINGS => {
            // SAFETY: The native menu is opened by the user on the main thread.
            unsafe { chausar_selection_reader_settings() };
            return;
        }
        TOGGLE => toggle(app, &controls, main),
        PAUSE => {
            // SAFETY: This is an explicit native menu action on the main thread.
            unsafe { chausar_selection_reader_pause_or_resume() };
        }
        STOP => stop(main),
        SLOW => {
            if let Ok(enabled) = controls.slow.is_checked() {
                // SAFETY: main thread only. Does not change the current utterance.
                unsafe { chausar_selection_reader_slow(enabled) };
                return;
            }
        }
        HELP => controls.dialog(
            app,
            controls.t(
                "Show the floating reader, then select text in another app and click Read selection. Click Stop to finish. You can also enable ⌥⇧⌘R here to start or stop for this session. Reading continues when you switch apps. Voice and speed apply to new selections. Only these settings are saved on this Mac.",
                "फ़्लोटिंग रीडर दिखाएँ। दूसरे ऐप में पाठ चुनें और ‘चुना पाठ सुनें’ दबाएँ। रोकने के लिए ‘बंद करें’ दबाएँ। इस सत्र के लिए आप यहाँ ⌥⇧⌘R भी चालू कर सकते हैं। ऐप बदलने पर भी पाठ सुनाई देता रहेगा। आवाज़ और गति अगली बार चुने गए पाठ पर लागू होंगी। इस Mac पर सिर्फ़ ये सेटिंग्स सहेजी जाती हैं।",
            ),
            MessageDialogKind::Info,
        ),
        _ => return,
    }
    controls.reflect(main);
}

fn toggle(app: &AppHandle, controls: &Controls, main: MainThreadMarker) {
    let shortcuts = app.global_shortcut();
    let issue = if controls.enabled.swap(false, Relaxed) {
        stop(main);
        shortcuts.unregister(KEYS).err().map(|_| {
            controls.t(
                "The shortcut is off. Quit Chausar to release the keys.",
                "शॉर्टकट बंद है। कुंजियाँ खाली करने के लिए Chausar बंद करें।",
            )
        })
    // SAFETY: This only checks the shell's macOS permission and never prompts.
    } else if !unsafe { chausar_selection_reader_allowed() } {
        Some(controls.permission())
    } else if shortcuts.is_registered(KEYS) {
        // A failed release may leave the shortcut in the plugin's map.
        Some(controls.t(
            "Relaunch Chausar to restore the shortcut.",
            "शॉर्टकट फिर चालू करने के लिए Chausar को दोबारा खोलें।",
        ))
    } else {
        match shortcuts.on_shortcut(KEYS, |app, _, event| {
            // Carbon delivers the registered key on the main thread. Release avoids repeats.
            if event.state == ShortcutState::Released
                && MainThreadMarker::new().is_some()
                && app.state::<Controls>().enabled.load(Relaxed)
            {
                // SAFETY: Only the still-enabled shortcut on the Mac main thread can start a read.
                unsafe { chausar_selection_reader_toggle() };
            }
        }) {
            Ok(()) => {
                controls.enabled.store(true, Relaxed);
                None
            }
            Err(_) => Some(controls.t(
                "The shortcut ⌥⇧⌘R is unavailable. Free it in the other app or in Keyboard Shortcuts in System Settings, then try again.",
                "शॉर्टकट ⌥⇧⌘R उपलब्ध नहीं है। इसे दूसरे ऐप में या सिस्टम सेटिंग्स के कीबोर्ड शॉर्टकट में खाली करें, फिर कोशिश करें।",
            )),
        }
    };
    if let Some(message) = issue {
        controls.dialog(app, message, MessageDialogKind::Warning);
    }
}

extern "C" fn changed(result: c_int) {
    let (Some(app), Some(main)) = (APP.get(), MainThreadMarker::new()) else { return };
    let controls = app.state::<Controls>();
    controls.reflect(main);
    let message = match result {
        STARTED => return,
        PERMISSION => controls.permission(),
        SECURE => controls.t(
            "This field is protected. Select ordinary text in another app.",
            "यह फ़ील्ड सुरक्षित है। किसी दूसरे ऐप में सामान्य पाठ चुनें।",
        ),
        NO_SELECTION => controls.t(
            "Select text in another app. If the selection is unavailable, try a standard text editor.",
            "किसी दूसरे ऐप में पाठ चुनें। अगर चुना हुआ पाठ उपलब्ध न हो, तो किसी सामान्य टेक्स्ट एडिटर में कोशिश करें।",
        ),
        TOO_LONG => controls.t(
            "That selection is too long. Select up to 4,000 characters and try again.",
            "चुना हुआ पाठ बहुत लंबा है। अधिकतम 4,000 वर्ण चुनें और फिर कोशिश करें।",
        ),
        NOT_SAVED => controls.t(
            "This change works until you quit. Check that Chausar can save files on this Mac and try again.",
            "यह बदलाव ऐप बंद करने तक लागू रहेगा। जाँचें कि Chausar इस Mac पर फ़ाइलें सहेज सकता है, फिर कोशिश करें।",
        ),
        NO_VOICE => controls.t(
            "Install an English or Hindi system voice in System Settings under Accessibility, then read the selection again.",
            "सिस्टम सेटिंग्स में सुलभता के तहत अंग्रेज़ी या हिंदी की आवाज़ स्थापित करें, फिर चुना हुआ पाठ दोबारा सुनें।",
        ),
        _ => controls.t(
            "The selection is no longer current. Select the text again and keep that app in front.",
            "चुना हुआ पाठ बदल गया है। ऐप को सामने रखें और पाठ फिर चुनें।",
        ),
    };
    // SAFETY: AppKit copies this fixed, localized message before returning.
    if let Ok(text) = CString::new(message)
        && unsafe { chausar_selection_reader_notice(text.as_ptr()) }
    {
        return;
    }
    controls.dialog(app, message, MessageDialogKind::Warning);
}

fn stop(_main: MainThreadMarker) {
    // SAFETY: The main-thread token keeps access to native playback state on that thread.
    unsafe { chausar_selection_reader_stop() };
}

pub fn close() {
    if MainThreadMarker::new().is_some() {
        // SAFETY: Main-thread teardown disconnects callbacks before stopping speech.
        unsafe { chausar_selection_reader_shutdown() };
    }
}
