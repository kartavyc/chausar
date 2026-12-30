//! Native decisions run on a worker. A dismissed dialog or a failed dispatch
//! must have the same outcome as choosing Cancel, regardless of the language.
use super::{cancel, menu, text};
use tauri::AppHandle;

#[derive(Clone, Copy)]
pub struct Decision {
    pub title: &'static str,
    pub message: &'static str,
    pub cancel: &'static str,
    pub first: &'static str,
    pub second: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Cancel,
    First,
    Second,
}

pub fn quit(hindi: bool) -> Decision {
    Decision {
        title: menu::t(hindi, menu::QUIT),
        message: text(
            hindi,
            "Keep work running on the main server on this computer? Stopping it interrupts work in all local workspaces. Extra servers stop when you quit. Cancel keeps Chausar open.",
            "इस कंप्यूटर के मुख्य सर्वर पर काम जारी रखें? इसे रोकने से सभी स्थानीय कार्यस्थलों का काम रुक जाएगा। Chausar बंद करने पर अतिरिक्त सर्वर रुक जाएँगे। रद्द करने पर Chausar खुला रहेगा।",
        ),
        cancel: cancel(hindi),
        first: text(hindi, "Keep work running", "काम जारी रखें"),
        second: text(hindi, "Stop server", "सर्वर रोकें"),
    }
}

pub fn stop_failed(hindi: bool) -> Decision {
    Decision {
        title: text(hindi, "Could not confirm the server stopped", "सर्वर रुकने की पुष्टि नहीं हुई"),
        message: text(
            hindi,
            "The server may still be running. Try again to stop it, or cancel to keep Chausar open. Chausar won’t stop a different server or one open to other computers.",
            "हो सकता है कि सर्वर अभी भी चल रहा हो। इसे रोकने के लिए फिर कोशिश करें या Chausar खुला रखने के लिए रद्द करें। Chausar किसी दूसरे सर्वर को या दूसरे कंप्यूटरों के लिए खुले सर्वर को नहीं रोकेगा।",
        ),
        cancel: cancel(hindi),
        first: text(hindi, "Quit anyway", "फिर भी बंद करें"),
        second: text(hindi, "Try again", "फिर कोशिश करें"),
    }
}

impl Decision {
    pub fn ask(self, app: &AppHandle) -> Answer {
        self.ask_with(app, self.message.into())
    }
}

#[cfg(target_os = "macos")]
impl Decision {
    fn answer(response: isize) -> Answer {
        use objc2_app_kit::{NSAlertSecondButtonReturn, NSAlertThirdButtonReturn};
        if response == NSAlertSecondButtonReturn {
            Answer::First
        } else if response == NSAlertThirdButtonReturn {
            Answer::Second
        } else {
            Answer::Cancel
        }
    }

    pub fn ask_with(self, app: &AppHandle, message: String) -> Answer {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSAlert;
        use objc2_foundation::NSString;
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        let _ = app.run_on_main_thread(move || {
            let Some(main) = MainThreadMarker::new() else { return };
            let alert = NSAlert::new(main);
            alert.setMessageText(&NSString::from_str(self.title));
            alert.setInformativeText(&NSString::from_str(&message));
            // AppKit reserves Return for the first button and infers Escape
            // from the English word "Cancel". Bind it explicitly in both languages.
            let cancel = alert.addButtonWithTitle(&NSString::from_str(self.cancel));
            cancel.setKeyEquivalent(&NSString::from_str("\x1b"));
            for label in [self.first, self.second] {
                let button = alert.addButtonWithTitle(&NSString::from_str(label));
                button.setKeyEquivalent(&NSString::from_str(""));
            }
            let _ = send.send(Self::answer(alert.runModal()));
        });
        receive.recv().unwrap_or(Answer::Cancel)
    }
}

#[cfg(not(target_os = "macos"))]
impl Decision {
    pub fn ask_with(self, app: &AppHandle, message: String) -> Answer {
        use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult};
        let answer = app
            .dialog()
            .message(message)
            .title(self.title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::YesNoCancelCustom(
                self.first.into(),
                self.second.into(),
                self.cancel.into(),
            ))
            .blocking_show_with_result();
        match answer {
            // Some non-Mac backends return button roles even with custom labels.
            MessageDialogResult::Yes => Answer::First,
            MessageDialogResult::No => Answer::Second,
            MessageDialogResult::Custom(s) if s == self.first => Answer::First,
            MessageDialogResult::Custom(s) if s == self.second => Answer::Second,
            _ => Answer::Cancel,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_names_the_scope_and_both_actions_in_each_language() {
        for hindi in [false, true] {
            let q = quit(hindi);
            assert!(q.message.contains(if hindi { "सभी स्थानीय" } else { "all local" }));
            assert!(q.second.contains(if hindi { "सर्वर" } else { "server" }));
            assert_eq!(q.cancel, if hindi { "रद्द करें" } else { "Cancel" });
            for button in [q.cancel, q.first, q.second] {
                assert!(button.chars().count() <= 20);
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_explicit_nondefault_buttons_select_an_action() {
        use objc2_app_kit::{NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertThirdButtonReturn};
        for response in [NSAlertFirstButtonReturn, -1, 0, 1, 1003] {
            assert_eq!(Decision::answer(response), Answer::Cancel);
        }
        assert_eq!(Decision::answer(NSAlertSecondButtonReturn), Answer::First);
        assert_eq!(Decision::answer(NSAlertThirdButtonReturn), Answer::Second);
    }
}
