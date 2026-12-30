use super::{
    Answer, Decision, Engine, Finding, Snapshot, available, check, failure, initial, inspect, language,
    locale, report, text,
};
use crate::engine::database::{Backup, Reviewed};
use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

pub(super) enum Prompt {
    Choose(Decision),
    Copy(Decision, String),
    Retry(bool, &'static str),
    Error(bool, &'static str),
}

impl Prompt {
    pub(super) fn ask(self, app: &AppHandle) -> Answer {
        match self {
            Self::Choose(d) => d.ask(app),
            Self::Copy(d, message) => d.ask_with(app, message),
            Self::Retry(hindi, message) => {
                let retry = text(hindi, "Try again", "फिर कोशिश करें");
                let later = text(hindi, "Decide later", "बाद में");
                if app
                    .dialog()
                    .message(message)
                    .title(text(hindi, "Database check", "डेटाबेस जाँच"))
                    .buttons(MessageDialogButtons::OkCancelCustom(retry.into(), later.into()))
                    .blocking_show()
                {
                    Answer::First
                } else {
                    Answer::Cancel
                }
            }
            Self::Error(hindi, message) => {
                app.dialog()
                    .message(message)
                    .title("Chausar")
                    .kind(MessageDialogKind::Error)
                    .buttons(locale::ok(hindi))
                    .blocking_show();
                Answer::Cancel
            }
        }
    }
}

fn details(hindi: bool, backup: &Backup) -> String {
    let when = &backup.when;
    let mut message = if hindi {
        format!("जाँचा गया बैकअप · {when} (स्थानीय समय)")
    } else {
        format!("Verified backup · {when} (local time)")
    };
    match backup.files {
        Some(count) if hindi => message.push_str(&format!("\nडेटाबेस और फ़ाइलें ({count})")),
        Some(count) => message.push_str(&format!("\nDatabase and files ({count})")),
        None => message.push_str(text(
            hindi,
            "\nDatabase only. Files stay as they are.",
            "\nसिर्फ़ डेटाबेस। फ़ाइलें जैसी हैं वैसी रहेंगी।",
        )),
    }
    if backup.skipped {
        message.push_str(text(
            hindi,
            "\nSome newer copies could not be verified for this profile.",
            "\nइस प्रोफ़ाइल के कुछ नए बैकअप की पुष्टि नहीं हो सकी।",
        ));
    }
    message
}

fn choose(
    engine: &Engine,
    hindi: bool,
    fresh: bool,
    ask: &mut impl FnMut(Prompt) -> Answer,
) -> Result<Option<Reviewed>, Option<i32>> {
    let t = |en, hi| text(hindi, en, hi);
    let mut before = None;
    loop {
        if !available(engine) {
            return Ok(None);
        }
        let choice = match engine.review_database(fresh, before) {
            Err(Some(8)) if before.is_some() => {
                ask(Prompt::Error(
                    hindi,
                    t(
                        "There is no older backup here. Check the available copies again or decide later.",
                        "यहाँ इससे पुराना बैकअप नहीं है। उपलब्ध बैकअप फिर जाँचें या बाद में तय करें।",
                    ),
                ));
                return Ok(None);
            }
            other => other?,
        };
        if !available(engine) {
            return Ok(None);
        }
        let confirm = Decision {
            title: "Chausar",
            first: t("Back", "वापस"),
            second: if fresh {
                t("Start empty", "खाली शुरू करें")
            } else {
                t("Restore now", "अब बहाल करें")
            },
            cancel: locale::cancel(hindi),
            message: if fresh {
                t(
                    "Start all local workspaces with empty data? Chausar will move the current database to the damaged folder. Backups stay in place.",
                    "सभी स्थानीय कार्यस्थल खाली डेटा से शुरू करें? Chausar मौजूदा डेटाबेस को damaged फ़ोल्डर में रखेगा। बैकअप वहीं रहेंगे।",
                )
            } else {
                t(
                    "Replace all local workspaces with this copy? Later changes will be set aside in the replaced folder with the original data. The backup stays in place. You may need to sign in again.",
                    "इस बैकअप से सभी स्थानीय कार्यस्थल बदलें? बाद के बदलाव और मूल डेटा replaced फ़ोल्डर में अलग रखे जाएँगे। बैकअप वहीं रहेगा। फिर से साइन इन करना पड़ सकता है।",
                )
            },
        };
        let answer = match &choice {
            Reviewed::Fresh { .. } => ask(Prompt::Choose(confirm)),
            Reviewed::Backup(backup) => {
                let browse = Decision {
                    title: t("Choose a backup", "बैकअप चुनें"),
                    message: t("Review this copy or check an older backup.", "यह बैकअप देखें या पुराना बैकअप जाँचें।"),
                    first: t("Review this copy", "यह बैकअप देखें"),
                    second: t("Check older", "पुराना जाँचें"),
                    cancel: t("Back", "वापस"),
                };
                let info = details(hindi, backup);
                match ask(Prompt::Copy(browse, format!("{info}\n\n{}", browse.message))) {
                    Answer::Cancel => return Ok(None),
                    Answer::Second => {
                        before = Some(backup.at);
                        continue;
                    }
                    Answer::First => {}
                }
                ask(Prompt::Copy(confirm, format!("{info}\n\n{}", confirm.message)))
            }
        };
        return Ok((answer == Answer::Second).then_some(choice));
    }
}

// Only the supervisor starts the engine. Return the language for another
// failed start without changing the owner's saved language or stop choice.
pub(super) fn review(
    engine: &Engine,
    failed: Option<Snapshot>,
    preferred: bool,
    retry: bool,
    mut ask: impl FnMut(Prompt) -> Answer,
) -> Option<bool> {
    if !available(engine) {
        return None;
    }
    let mut start = initial(preferred);
    if retry {
        start.message = text(
            preferred,
            "Chausar still couldn't open your workspace. The local server is unavailable. Check the database again or return later from the menu bar.",
            "Chausar अभी भी आपका कार्यस्थल नहीं खोल सका। स्थानीय सर्वर उपलब्ध नहीं है। डेटाबेस फिर जाँचें या बाद में मेन्यू बार से वापस आएँ।",
        );
    }
    let hindi = language(preferred, ask(Prompt::Choose(start)))?;
    let t = |en, hi| text(hindi, en, hi);
    while available(engine) {
        let finding = inspect(&engine.home, failed, || engine.check_database());
        if !available(engine) {
            return None;
        }
        let message = if check::interrupted(&engine.home) {
            t(
                "A restore stopped partway. Keep the data folder intact. Check disk space and access, then try again to finish or undo the restore.",
                "बैकअप बहाल करते समय काम रुक गया। डेटा फ़ोल्डर को न बदलें। डिस्क में खाली जगह और अनुमति जाँचें। बहाली पूरी करने या पुराने डेटा पर लौटने के लिए फिर कोशिश करें।",
            )
        } else {
            report(hindi, finding)
        };
        if !finding.offers_recovery() {
            if ask(Prompt::Retry(hindi, message)) != Answer::First {
                return None;
            }
            if check::interrupted(&engine.home)
                || (matches!(finding, Finding::Healthy | Finding::Changed | Finding::Pending)
                    && Snapshot::read(&engine.home).is_some())
            {
                return available(engine).then_some(hindi);
            }
            continue;
        }
        let review = Decision {
            title: t("Database check", "डेटाबेस जाँच"),
            message,
            first: t("Try again", "फिर कोशिश करें"),
            second: t("Recovery options", "डेटा वापस पाएँ"),
            cancel: t("Decide later", "बाद में"),
        };
        match ask(Prompt::Choose(review)) {
            Answer::Cancel => return None,
            Answer::First if Snapshot::read(&engine.home).is_some() => {
                return available(engine).then_some(hindi);
            }
            Answer::First => continue,
            Answer::Second => {}
        }
        let options = Decision {
            title: "Chausar",
            message: t(
                "Check local backups before choosing one. Both options keep the damaged database. Start empty only if you have no usable backup.",
                "चुनने से पहले स्थानीय बैकअप जाँचें। दोनों विकल्पों में खराब डेटाबेस सुरक्षित रहेगा। उपयोगी बैकअप न हो तभी खाली डेटा से शुरू करें।",
            ),
            first: t("Check backups", "बैकअप जाँचें"),
            second: t("Start empty", "खाली शुरू करें"),
            cancel: t("Back", "वापस"),
        };
        let fresh = match ask(Prompt::Choose(options)) {
            Answer::Cancel => continue,
            Answer::First => false,
            Answer::Second => true,
        };
        let code = match choose(engine, hindi, fresh, &mut ask) {
            Ok(None) => continue,
            Ok(Some(choice)) => {
                if !available(engine) || !check::can_replace(&engine.home, failed) {
                    continue;
                }
                engine.replace_database(choice)
            }
            Err(code) => code,
        };
        if code == Some(0) {
            return available(engine).then_some(hindi);
        }
        if available(engine) {
            ask(Prompt::Error(hindi, failure(hindi, code)));
        }
    }
    None
}
