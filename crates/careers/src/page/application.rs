//! Build the application part of the page from the reviewed records, never from a notice.
use super::{PageItem, item};
use crate::applications::{self, Application};
use crate::documents::DocKind;
use crate::machines::ApplicationState;
use chausar_kernel::Result;
use chausar_kernel::rusqlite::Connection;

pub(super) fn entry(db: &Connection, a: &Application, hi: bool) -> Result<Option<PageItem>> {
    let id = format!("application:{}", a.id);
    let name = if hi {
        format!("{} में {}", a.pack.company, a.pack.title)
    } else {
        format!("{} at {}", a.pack.title, a.pack.company)
    };
    let say = |en: &'static str, hindi: &'static str| if hi { hindi } else { en };
    // Rechecking a new employer retires the handoff. Explain that decision
    // without reviving its files, link or actions on the private page.
    let retired = a.state == ApplicationState::Withdrawn;
    if retired && a.vacancy_problem != Some(applications::VacancyProblem::Preferences) {
        return Ok(None);
    }
    if (retired || matches!(a.state, ApplicationState::Ready | ApplicationState::HandedOver))
        && let Some(block) = applications::current_employer(db, a)?
    {
        let reason = if hi {
            "यह आपका मौजूदा नियोक्ता है, इसलिए आवेदन रोक दिया गया है।".into()
        } else {
            block.message
        };
        return Ok(Some(item(id, name, vec![reason], None, &[])));
    }
    if retired {
        return Ok(None);
    }
    let applied = ("applied", say("I applied", "मैंने आवेदन कर दिया"), false);
    let withdraw = ("withdraw", say("I will not apply", "मुझे आवेदन नहीं करना है"), true);
    // The same choices must match the English record when a Hindi form is posted.
    // Different stages cannot share an answer, even if the pack is unchanged.
    if let Some(problem) = a.vacancy_problem {
        let mut choices = vec![withdraw];
        if a.state == ApplicationState::HandedOver {
            choices.insert(0, applied);
        }
        let why = if hi && problem == applications::VacancyProblem::Preferences {
            "यह नौकरी अब आपकी पसंद से मेल नहीं खाती। अपनी मौजूदा पसंद के अनुसार नई नौकरी चुनें।".into()
        } else if hi {
            "यह नौकरी बदल गई है या अब उपलब्ध नहीं है। पहले इसकी दोबारा जाँच ज़रूरी है।".into()
        } else {
            problem.error().message
        };
        let mut held = item(id, name, vec![why], None, &choices);
        held.version = format!("held:{problem:?}:{}", a.fingerprint);
        return Ok(Some(held));
    }
    if a.state == ApplicationState::Reported {
        let title = say("You applied", "आपने आवेदन किया");
        let mut reported = item(
            id,
            format!("{title}: {name}"),
            vec![
                say(
                    "As you told us. We have not checked with the employer.",
                    "आपने हमें यह बताया है। नियोक्ता से इसकी पुष्टि अभी नहीं हुई है।",
                )
                .into(),
            ],
            None,
            &[("not_applied", say("I have not applied", "मैंने आवेदन नहीं किया है"), false)],
        );
        reported.version = format!("reported:{}:{}", a.fingerprint, a.reported_at.unwrap_or_default());
        return Ok(Some(reported));
    }
    let review = a.state == ApplicationState::Ready;
    if !review && a.state != ApplicationState::HandedOver {
        return Ok(None);
    }
    let Some(docs) = applications::member_documents(db, a)? else {
        let reason = say(
            "This application needs another review before you can use it.",
            "इस आवेदन का इस्तेमाल करने से पहले इसे फिर से जाँचना होगा।",
        )
        .into();
        return Ok(Some(item(id, name, vec![reason], None, &[])));
    };
    let mut detail = Vec::new();
    if !review {
        detail.push(
            say(
                "Apply on the employer's site, then tell us here.",
                "नियोक्ता की वेबसाइट पर आवेदन करें, फिर हमें यहाँ बताएँ।",
            )
            .into(),
        );
    }
    for doc in docs {
        if !review && doc.kind == DocKind::Cv {
            continue;
        }
        let heading = match doc.kind {
            DocKind::Cv => say("Your CV for this role", "इस नौकरी के लिए आपका सीवी"),
            DocKind::CoverLetter => say("Your cover letter", "आपका कवर लेटर"),
        };
        detail.push(heading.into());
        detail.extend(doc.lines.into_iter().map(|line| line.text));
    }
    detail.extend(a.pack.answers.iter().map(|x| format!("{} {}", x.question, x.answer)));
    if !a.pack.checklist.is_empty() {
        detail.push(say("What to have ready", "क्या तैयार रखें").into());
        detail.extend(a.pack.checklist.iter().cloned());
    }
    let (title, choices) = if review {
        let approve = if a.route == "bridge" {
            say("Approve sending this application", "यह आवेदन भेजने की मंज़ूरी दें")
        } else {
            say("Approve exactly this", "इसी संस्करण को मंज़ूरी दें")
        };
        (
            say("Check your application", "अपना आवेदन जाँचें"),
            [("approve", approve, false), ("change", say("Ask for a change", "बदलाव के लिए कहें"), true)],
        )
    } else {
        (say("Apply", "आवेदन करें"), [applied, withdraw])
    };
    let mut entry = item(id, format!("{title}: {name}"), detail, a.pack.link.clone(), &choices);
    entry.version = if review {
        a.fingerprint.clone()
    } else {
        // A CV-only revision can leave every visible line of the handoff unchanged.
        format!("apply:{}", a.fingerprint)
    };
    Ok(Some(entry))
}
