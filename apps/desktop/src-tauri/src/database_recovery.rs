//! Local owner recovery runs before a window or login is available. Only a
//! failed startup check and the native tray can enter it. No webview command.
pub(crate) mod check;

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
            "Chausar is in safe mode. The local database failed a startup check. Check it without changing your data, or return later from the tray menu.",
            "Chausar सुरक्षित मोड में है। शुरू करते समय स्थानीय डेटाबेस की जाँच सफल नहीं हुई। अपना डेटा बदले बिना जाँचें या बाद में ट्रे मेन्यू से वापस आएँ।",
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

fn report(hindi: bool, finding: Finding) -> &'static str {
    let t = |en, hi| text(hindi, en, hi);
    match finding {
        Finding::Healthy => t(
            "The local database passed the integrity check. Try again to start Chausar with your existing data.",
            "स्थानीय डेटाबेस की जाँच सफल रही। अपने मौजूदा डेटा के साथ Chausar शुरू करने के लिए फिर कोशिश करें।",
        ),
        Finding::Busy => t(
            "The local database is in use. Close other apps using it, then try again to repeat the check.",
            "स्थानीय डेटाबेस अभी इस्तेमाल में है। इसका इस्तेमाल करने वाले दूसरे ऐप बंद करें, फिर जाँच के लिए दोबारा कोशिश करें।",
        ),
        Finding::Unavailable => t(
            "Chausar couldn't check the local database. Check that the drive is connected and you can read the file, then try again.",
            "Chausar स्थानीय डेटाबेस नहीं जाँच सका। देखें कि ड्राइव जुड़ी है और फ़ाइल पढ़ी जा सकती है, फिर कोशिश करें।",
        ),
        Finding::Changed => t(
            "The database has changed. Try again to run the full startup check on the current file.",
            "डेटाबेस बदल गया है। मौजूदा फ़ाइल की पूरी जाँच के लिए Chausar फिर से शुरू करने की कोशिश करें।",
        ),
        Finding::Pending => t(
            "Chausar couldn't check all saved changes without writing to the database. Close other apps using it, then try again to repeat the startup check.",
            "डेटाबेस में लिखे बिना सभी सहेजे गए बदलावों की जाँच नहीं हो सकी। इसका इस्तेमाल करने वाले दूसरे ऐप बंद करें, फिर Chausar शुरू करने की कोशिश करें।",
        ),
        Finding::InvalidHeader => t(
            "The file is incomplete or isn't a recognized database. Try again to repeat the startup check, or review recovery options.",
            "फ़ाइल अधूरी है या डेटाबेस के रूप में पहचानी नहीं गई। शुरू करते समय होने वाली जाँच दोहराएँ या डेटा वापस पाने के विकल्प देखें।",
        ),
        Finding::Damaged => t(
            "The integrity check found damage inside the local database. Try again to repeat the startup check, or review recovery options.",
            "जाँच में स्थानीय डेटाबेस के अंदर खराबी मिली। शुरू करते समय होने वाली जाँच दोहराएँ या डेटा वापस पाने के विकल्प देखें।",
        ),
    }
}

fn failure(hindi: bool, code: Option<i32>) -> &'static str {
    match code {
        Some(3) => report(hindi, Finding::Busy),
        Some(5) => text(
            hindi,
            "Chausar couldn't confirm the same damage. Check the database again before replacing data.",
            "Chausar उसी खराबी की पुष्टि नहीं कर सका। डेटा बदलने से पहले डेटाबेस फिर जाँचें।",
        ),
        Some(8) => text(
            hindi,
            "Chausar couldn't find a local backup. Check that the drive with your backups is connected and try again.",
            "Chausar को स्थानीय बैकअप नहीं मिला। देखें कि बैकअप वाली ड्राइव जुड़ी है, फिर कोशिश करें।",
        ),
        Some(10) => text(
            hindi,
            "Chausar couldn't read the database records needed for a safe restore. Keep the original file and backup and get help recovering the data.",
            "सुरक्षित रूप से बहाल करने के लिए ज़रूरी रिकॉर्ड पढ़े नहीं जा सके। मूल फ़ाइल और बैकअप सँभालकर रखें और डेटा वापस पाने के लिए मदद लें।",
        ),
        _ => text(
            hindi,
            "Recovery failed. Check available disk space and whether you have a usable backup before trying again.",
            "डेटा वापस नहीं मिला। फिर कोशिश करने से पहले डिस्क में खाली जगह और उपयोगी बैकअप की जाँच करें।",
        ),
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
        let finding = inspect(&engine.home, failed, || engine.check_database());
        if !available(engine) {
            return false;
        }
        let message = report(hindi, finding);
        let title = t("Database check", "डेटाबेस जाँच");
        if !finding.offers_recovery() {
            if !app
                .dialog()
                .message(message)
                .title(title)
                .buttons(MessageDialogButtons::OkCancelCustom(retry.into(), later.into()))
                .blocking_show()
            {
                return false;
            }
            if matches!(finding, Finding::Healthy | Finding::Changed | Finding::Pending)
                && Snapshot::read(&engine.home).is_some()
            {
                return available(engine);
            }
            continue;
        }
        let review = Decision {
            title,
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
                "Both options keep the damaged file. Restoring replaces data and any files included in the latest backup across all local workspaces. Start empty only if you have no usable backup.",
                "दोनों विकल्पों में खराब फ़ाइल सुरक्षित रहेगी। सबसे हाल के बैकअप से सभी स्थानीय कार्यस्थलों का डेटा और बैकअप में शामिल फ़ाइलें बदल जाएँगी। कोई उपयोगी बैकअप न हो तभी खाली डेटा से शुरू करें।",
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
        let code = engine.recover_database(restore);
        if code == Some(0) {
            return true;
        }
        let message = failure(hindi, code);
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
    fn safe_mode_explains_the_result_and_next_step_in_both_languages() {
        for hindi in [false, true] {
            assert!(initial(hindi).message.contains(if hindi {
                "सुरक्षित मोड"
            } else {
                "safe mode"
            }));
            for (finding, en, hi) in [
                (Finding::Healthy, "passed", "सफल रही"),
                (Finding::Busy, "in use", "इस्तेमाल में"),
                (Finding::Unavailable, "drive", "ड्राइव"),
                (Finding::Changed, "changed", "बदल गया"),
                (Finding::Pending, "saved changes", "सहेजे गए बदलावों"),
                (Finding::InvalidHeader, "incomplete", "अधूरी"),
                (Finding::Damaged, "damage inside", "अंदर खराबी"),
            ] {
                assert!(report(hindi, finding).contains(if hindi { hi } else { en }));
            }
            assert!(failure(hindi, Some(8)).contains(if hindi {
                "बैकअप नहीं मिला"
            } else {
                "find a local backup"
            }));
            assert!(failure(hindi, Some(10)).contains(if hindi {
                "मूल फ़ाइल"
            } else {
                "original file"
            }));
            assert!(failure(hindi, None).contains(if hindi {
                "खाली जगह"
            } else {
                "disk space"
            }));
        }
    }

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
