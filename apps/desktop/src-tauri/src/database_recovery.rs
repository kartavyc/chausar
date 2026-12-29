//! Local owner recovery runs before a window or login is available. Only a
//! failed startup check and the native tray can enter it. No webview command.
mod check;

use crate::engine::Engine;
use crate::locale::{
    self,
    decision::{Answer, Decision},
    text,
};
use crate::tray::status::Status;
use check::{Finding, Phase, Snapshot, inspect};
use std::sync::{Arc, Mutex, atomic::Ordering};
use tauri::menu::MenuItem;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

pub struct Recovery {
    status: MenuItem<Wry>,
    phase: Mutex<Phase>,
}

impl Recovery {
    pub fn new(status: MenuItem<Wry>) -> Self {
        Self { status, phase: Mutex::default() }
    }

    pub fn paused(&self) -> bool {
        !matches!(*self.phase.lock().unwrap(), Phase::Running)
    }
}

pub fn damaged(app: &AppHandle) {
    begin(app, false);
}

pub fn reopen(app: &AppHandle) {
    begin(app, true);
}

fn begin(app: &AppHandle, from_tray: bool) {
    let recovery = app.state::<Recovery>();
    let engine = app.state::<Arc<Engine>>().inner().clone();
    let Some(previous) = recovery.phase.lock().unwrap().begin(from_tray) else { return };
    let failed = match previous {
        Phase::Later(snapshot) => snapshot,
        _ => Snapshot::read(&engine.home),
    };
    let app = app.clone();
    std::thread::spawn(move || {
        let recovery = app.state::<Recovery>();
        let _ = recovery.status.set_enabled(false);
        Status::Message("Database check").publish(&app);
        if available(&engine) && review(&app, &engine, failed) {
            Status::Message("Starting").publish(&app);
            *recovery.phase.lock().unwrap() = Phase::Running;
        } else {
            Status::Message("Check database…").publish(&app);
            *recovery.phase.lock().unwrap() = Phase::Later(failed);
            let _ = recovery.status.set_enabled(true);
        }
    });
}

fn available(engine: &Engine) -> bool {
    !engine.stopping.load(Ordering::SeqCst) && engine.connection().is_none()
}

fn initial(hindi: bool) -> Decision {
    Decision {
        title: "Chausar",
        message: text(
            hindi,
            "Chausar couldn't verify the local database. Check the file without changing it. You can return from the tray menu.",
            "Chausar स्थानीय डेटाबेस की पुष्टि नहीं कर सका। फ़ाइल को बदले बिना जाँचें। आप ट्रे मेन्यू से वापस आ सकते हैं।",
        ),
        first: text(hindi, "Check database", "डेटाबेस जाँचें"),
        // Keep another language reachable even on first launch or with a damaged preference.
        second: text(hindi, "हिन्दी में जाँचें", "Check in English"),
        cancel: text(hindi, "Later", "बाद में"),
    }
}

fn language(hindi: bool, answer: Answer) -> Option<bool> {
    match answer {
        Answer::Cancel => None,
        Answer::First => Some(hindi),
        Answer::Second => Some(!hindi),
    }
}

// Run only on the recovery worker. Retry releases the normal supervisor,
// never a second start process or a write to the user's stop flag.
fn review(app: &AppHandle, engine: &Engine, failed: Option<Snapshot>) -> bool {
    let preferred = locale::hindi(app);
    let Some(hindi) = language(preferred, initial(preferred).ask(app)) else { return false };
    let t = |en, hi| text(hindi, en, hi);
    let later = t("Decide later", "बाद में");
    let retry = t("Try again", "फिर कोशिश करें");
    loop {
        if !available(engine) {
            return false;
        }
        let finding = inspect(&engine.home, failed);
        let message = match finding {
            Finding::Unavailable => t(
                "Chausar can't read the local database. Check that the drive is connected and the file is accessible, then check again.",
                "Chausar स्थानीय डेटाबेस नहीं पढ़ पा रहा है। देखें कि ड्राइव जुड़ी है और फ़ाइल पढ़ी जा सकती है, फिर दोबारा जाँचें।",
            ),
            Finding::Changed => t(
                "The database has changed. Try starting Chausar again to run the full startup check.",
                "डेटाबेस बदल गया है। इसकी पूरी जाँच के लिए Chausar फिर से शुरू करने की कोशिश करें।",
            ),
            Finding::InvalidHeader => t(
                "The file is incomplete or isn't a recognized database. Try again to repeat the startup check, or review recovery options.",
                "फ़ाइल अधूरी है या डेटाबेस के रूप में पहचानी नहीं गई। शुरू करते समय होने वाली जाँच दोहराएँ या डेटा वापस पाने के विकल्प देखें।",
            ),
            Finding::Recognized => t(
                "Chausar recognizes the file, but the startup check failed. Close other apps using the database and try again, or review recovery options.",
                "Chausar ने फ़ाइल पहचान ली, लेकिन शुरू करते समय जाँच विफल रही। डेटाबेस का इस्तेमाल करने वाले दूसरे ऐप बंद करके फिर कोशिश करें या डेटा वापस पाने के विकल्प देखें।",
            ),
        };
        if matches!(finding, Finding::Unavailable | Finding::Changed) {
            let check = if finding == Finding::Changed {
                retry
            } else {
                t("Check again", "दोबारा जाँचें")
            };
            if !app
                .dialog()
                .message(message)
                .title("Chausar")
                .buttons(MessageDialogButtons::OkCancelCustom(check.into(), later.into()))
                .blocking_show()
            {
                return false;
            }
            if finding == Finding::Changed && Snapshot::read(&engine.home).is_some() {
                return available(engine);
            }
            continue;
        }
        let review = Decision {
            title: "Chausar",
            message,
            first: retry,
            second: t("Recovery options", "डेटा वापस पाएँ"),
            cancel: later,
        };
        match review.ask(app) {
            Answer::Cancel => return false,
            Answer::First if Snapshot::read(&engine.home).is_some() => return available(engine),
            Answer::First => continue,
            Answer::Second => {}
        }
        let replace = Decision {
            title: "Chausar",
            message: t(
                "Both options keep the damaged file. Restoring replaces current data with the latest backup. Start empty only if you have no usable backup. This affects all local workspaces.",
                "दोनों विकल्पों में खराब फ़ाइल सुरक्षित रहेगी। सबसे हाल के बैकअप से सभी स्थानीय कार्यस्थलों का मौजूदा डेटा बदल जाएगा। कोई उपयोगी बैकअप न हो तभी खाली डेटा से शुरू करें।",
            ),
            first: t("Restore backup", "बैकअप से बहाल करें"),
            second: t("Start empty", "खाली डेटा से शुरू करें"),
            cancel: t("Back", "वापस"),
        };
        let restore = match replace.ask(app) {
            Answer::Cancel => continue,
            Answer::First => true,
            Answer::Second => false,
        };
        // Other native backends choose the first action by default. Require
        // a separate non-default choice before replacing anything there.
        #[cfg(not(target_os = "macos"))]
        {
            let confirm = Decision {
                title: "Chausar",
                message: t("Replace data in all local workspaces?", "सभी स्थानीय कार्यस्थलों का डेटा बदलें?"),
                first: t("Back", "वापस"),
                second: if restore { replace.first } else { replace.second },
                cancel: locale::cancel(hindi),
            };
            if confirm.ask(app) != Answer::Second {
                continue;
            }
        }
        if !available(engine) || !check::can_replace(&engine.home, failed) {
            continue;
        }
        let recovered = if restore { engine.restore_latest() } else { engine.recover_fresh() };
        if recovered {
            return true;
        }
        let message = t(
            "Recovery failed. Check available disk space and whether you have a usable backup before trying again.",
            "डेटा वापस नहीं मिला। फिर कोशिश करने से पहले डिस्क में खाली जगह और उपयोगी बैकअप की जाँच करें।",
        );
        app.dialog()
            .message(message)
            .title("Chausar")
            .kind(MessageDialogKind::Error)
            .buttons(locale::ok(hindi))
            .blocking_show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_uses_saved_choice_and_offers_a_temporary_fallback() {
        for hindi in [true, false] {
            let dialog = initial(hindi);
            assert_eq!(language(hindi, Answer::Cancel), None);
            assert_eq!(language(hindi, Answer::First), Some(hindi));
            assert_eq!(language(hindi, Answer::Second), Some(!hindi));
            assert_eq!(dialog.second, if hindi { "Check in English" } else { "हिन्दी में जाँचें" });
        }
    }
}
