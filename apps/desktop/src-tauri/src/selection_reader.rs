//! The menu is the only way to enable the shortcut. There is no engine or webview command.
use objc2::MainThreadMarker;
use std::ffi::c_int;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use tauri::menu::{CheckMenuItem, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const KEYS: &str = "CmdOrCtrl+Alt+Shift+R";
const TOGGLE: &str = "selection-reader-toggle";
const PAUSE: &str = "selection-reader-pause";
const SLOW: &str = "selection-reader-slow";
const STOP: &str = "selection-reader-stop";
const HELP: &str = "selection-reader-help";
// Status codes from selection_reader.m.
const STARTED: c_int = 0;
const PERMISSION: c_int = 1;
const SECURE: c_int = 2;
const NO_SELECTION: c_int = 3;
const TOO_LONG: c_int = 4;
const NO_VOICE: c_int = 6;
const IDLE: c_int = 0;
const PAUSED: c_int = 2;

unsafe extern "C" {
    fn chausar_selection_reader_allowed() -> bool;
    fn chausar_selection_reader_start(on_finished: extern "C" fn()) -> c_int;
    fn chausar_selection_reader_playback() -> c_int;
    fn chausar_selection_reader_pause_or_resume();
    fn chausar_selection_reader_stop();
    fn chausar_selection_reader_slow(enabled: bool);
}

struct Controls {
    group: Submenu<Wry>,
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
        let playback = unsafe { chausar_selection_reader_playback() };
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
            "In System Settings, open Privacy & Security, then Accessibility, and allow Chausar. If macOS asks you to relaunch Chausar, do so. Then select text in another app and press ⌥⇧⌘R after enabling the shortcut.",
            "सिस्टम सेटिंग्स में गोपनीयता और सुरक्षा खोलें, फिर सुलभता में Chausar को अनुमति दें। अगर macOS Chausar को फिर से खोलने को कहे, तो ऐसा करें। फिर शॉर्टकट चालू करें, किसी दूसरे ऐप में पाठ चुनें और ⌥⇧⌘R दबाएँ।",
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
    let toggle =
        CheckMenuItem::with_id(app, TOGGLE, "Enable ⌥⇧⌘R for this session", true, false, None::<&str>)?;
    let slow =
        CheckMenuItem::with_id(app, SLOW, "Read new selections more slowly", true, false, None::<&str>)?;
    let pause = MenuItem::with_id(app, PAUSE, "Pause reading", false, None::<&str>)?;
    let stop = MenuItem::with_id(app, STOP, "Stop reading", false, None::<&str>)?;
    let help = MenuItem::with_id(app, HELP, "How to read a selection…", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let group =
        Submenu::with_items(app, "Read selected text", true, &[&toggle, &slow, &pause, &stop, &sep, &help])?;
    app.manage(Controls {
        group: group.clone(),
        toggle,
        slow,
        pause,
        stop,
        help,
        enabled: AtomicBool::new(false),
        hindi: AtomicBool::new(false),
    });
    let _ = APP.set(app.clone());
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
            }
        }
        HELP => controls.dialog(
            app,
            controls.t(
                "Enable the shortcut in this menu. Select text in another app and press ⌥⇧⌘R. The text stays on this Mac and an installed voice reads it. Press ⌥⇧⌘R again to stop, or use the playback controls here. The shortcut turns off when you quit Chausar.",
                "इस मेनू में शॉर्टकट चालू करें। किसी दूसरे ऐप में पाठ चुनें और ⌥⇧⌘R दबाएँ। पाठ इसी Mac पर रहता है और स्थापित आवाज़ उसे पढ़कर सुनाती है। बंद करने के लिए ⌥⇧⌘R फिर दबाएँ या इस मेनू के विकल्प इस्तेमाल करें। Chausar बंद करने पर शॉर्टकट बंद हो जाता है।",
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
            if event.state == ShortcutState::Released && let Some(main) = MainThreadMarker::new() {
                read_or_stop(app, main);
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

fn read_or_stop(app: &AppHandle, main: MainThreadMarker) {
    let controls = app.state::<Controls>();
    if !controls.enabled.load(Relaxed) {
        return;
    }
    // SAFETY: The operation is synchronous on the main thread and returns a fixed status code.
    let result = unsafe {
        if chausar_selection_reader_playback() == IDLE {
            chausar_selection_reader_start(finished)
        } else {
            chausar_selection_reader_stop();
            STARTED
        }
    };
    controls.reflect(main);
    let message = match result {
        STARTED => return,
        PERMISSION => controls.permission(),
        SECURE => controls.t(
            "This field is protected. Select ordinary text in another app and press ⌥⇧⌘R.",
            "यह फ़ील्ड सुरक्षित है। किसी दूसरे ऐप में सामान्य पाठ चुनें और ⌥⇧⌘R दबाएँ।",
        ),
        NO_SELECTION => controls.t(
            "Select text in another app and press ⌥⇧⌘R. If the selection is unavailable, try a standard text editor.",
            "किसी दूसरे ऐप में पाठ चुनें और ⌥⇧⌘R दबाएँ। अगर चुना हुआ पाठ उपलब्ध न हो, तो किसी सामान्य टेक्स्ट एडिटर में कोशिश करें।",
        ),
        TOO_LONG => controls.t(
            "That selection is too long. Select up to 4,000 characters and press ⌥⇧⌘R again.",
            "चुना हुआ पाठ बहुत लंबा है। अधिकतम 4,000 वर्ण चुनें और फिर ⌥⇧⌘R दबाएँ।",
        ),
        NO_VOICE => controls.t(
            "Install an English or Hindi system voice in System Settings under Accessibility, then read the selection again.",
            "सिस्टम सेटिंग्स में सुलभता के तहत अंग्रेज़ी या हिंदी की आवाज़ स्थापित करें, फिर चुना हुआ पाठ दोबारा सुनें।",
        ),
        _ => controls.t(
            "The selection is no longer current. Select the text again and press ⌥⇧⌘R while that app is in front.",
            "चुना हुआ पाठ बदल गया है। ऐप को सामने रखें, पाठ फिर चुनें और ⌥⇧⌘R दबाएँ।",
        ),
    };
    controls.dialog(app, message, MessageDialogKind::Warning);
}

extern "C" fn finished() {
    if let (Some(app), Some(main)) = (APP.get(), MainThreadMarker::new()) {
        app.state::<Controls>().reflect(main);
    }
}

fn stop(_main: MainThreadMarker) {
    // SAFETY: The main-thread token keeps access to native playback state on that thread.
    unsafe { chausar_selection_reader_stop() };
}

pub fn close() {
    if let Some(main) = MainThreadMarker::new() {
        stop(main);
    }
}
