//! Candidate-facing wording. Keep the version of the canonical card for the transactional
//! recheck, even if the browser changes language between opening and answering the page.
use super::{PageItem, item};
use crate::applications::Application;
use crate::interviews::Interview;
use crate::machines::{ApplicationState, InterviewState, OpportunityState, RoleState};
use crate::opportunities::Opportunity;
use crate::{applications, roles, time};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Ms, Result};

fn localized(hi: bool, build: impl Fn(bool) -> PageItem) -> PageItem {
    let en = build(false);
    if !hi {
        return en;
    }
    let mut translated = build(true);
    translated.version = en.version;
    translated
}

pub(super) fn invitation(
    i: &Interview,
    start: Ms,
    zone: &str,
    applications: &[Application],
    hi: bool,
) -> PageItem {
    // Only the employer's application reference belongs here. The invitation evidence
    // can be a private mailbox id or link, and the calendar belongs to the owner.
    let reference = applications
        .iter()
        .find(|a| a.opportunity_id == i.opportunity_id && a.state == ApplicationState::Submitted)
        .and_then(|a| a.reference.as_deref())
        // Manual settlement can hold free text. Do not publish a note, address or link.
        .filter(|r| {
            (1..=128).contains(&r.len())
                && !r.contains("://")
                && r.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/' | b':'))
        });
    let confirmed = i.state == InterviewState::Confirmed;
    localized(hi, |hi| {
        let title = match (hi, confirmed) {
            (true, true) => format!("{} के साथ इंटरव्यू की पुष्टि हो गई है", i.company),
            (true, false) => format!("{} के साथ इंटरव्यू", i.company),
            (false, true) => format!("Confirmed interview with {}", i.company),
            (false, false) => format!("Interview with {}", i.company),
        };
        let mut detail = vec![i.title.clone(), time::appointment(start, zone, hi)];
        detail.extend(i.place.clone());
        if let Some(reference) = reference {
            detail.push(if hi {
                format!("आवेदन का संदर्भ नंबर: {reference}")
            } else {
                format!("Application reference: {reference}")
            });
        }
        let choices = [
            ("confirm", if hi { "यह समय मेरे लिए ठीक है" } else { "I can make it" }, false),
            (
                "cannot",
                if hi {
                    "यह समय मेरे लिए ठीक नहीं है"
                } else {
                    "I cannot make it"
                },
                true,
            ),
        ];
        item(format!("interview:{}", i.id), title, detail, None, if confirmed { &[] } else { &choices })
    })
}

fn warning(text: &str, hi: bool) -> &str {
    match (hi, text) {
        (true, "Check where you can work from and which hours are required.") => {
            "जाँचें कि आप कहाँ से और किन घंटों में काम कर सकते हैं।"
        }
        (true, "Check the pay and currency with the employer.") => "नियोक्ता से वेतन और मुद्रा की पुष्टि करें।",
        (true, "We could not tie this role to anything you have confirmed.") => {
            "आपने जिस जानकारी की पुष्टि की है, उससे हम इस नौकरी का मेल नहीं ढूँढ पाए।"
        }
        _ => text,
    }
}

fn job(o: &Opportunity, hi: bool) -> String {
    if hi { format!("{} में {}", o.company, o.title) } else { format!("{} at {}", o.title, o.company) }
}

pub(super) fn role(o: &Opportunity, zone: &str, hi: bool) -> PageItem {
    localized(hi, |hi| {
        let say = |en: &'static str, hindi: &'static str| if hi { hindi } else { en };
        let mut detail: Vec<String> = [
            o.city.clone(),
            o.posted_at.map(|t| format!("{} {}", say("Posted", "विज्ञापन की तारीख़:"), time::day(t, zone))),
            o.summary.as_deref().map(|s| warning(s, hi).to_string()),
        ]
        .into_iter()
        .flatten()
        .collect();
        detail.extend(o.reasons.iter().map(|r| r.says.clone()));
        detail.extend(o.gaps.iter().map(|g| format!("{} {}", say("To check:", "जाँचें:"), warning(g, hi))));
        item(
            format!("role:{}", o.id),
            job(o, hi),
            detail,
            o.url.clone(),
            &[
                ("accept", say("Go ahead", "आगे बढ़ें"), false),
                ("ask", say("Ask about it", "सवाल पूछें"), true),
                ("decline_wrong_level", say("Wrong level", "पद का स्तर सही नहीं है"), false),
                ("decline_wrong_work", say("Not my kind of work", "काम मेरी पसंद का नहीं है"), false),
                ("decline_wrong_city", say("Wrong city", "शहर सही नहीं है"), false),
                ("decline_pay_too_low", say("Pay too low", "वेतन बहुत कम है"), false),
                ("decline_not_this_company", say("Not this employer", "इस कंपनी में काम नहीं करना है"), false),
                ("decline_already_applied", say("I already applied", "मैंने पहले ही आवेदन कर दिया है"), false),
                ("decline_other", say("Not for me", "यह नौकरी मेरे लिए नहीं है"), true),
            ],
        )
    })
}

pub(super) fn decision(
    db: &Connection,
    o: &Opportunity,
    applications: &[Application],
    hi: bool,
) -> Result<PageItem> {
    let role = o.role_id.as_deref().map(|id| roles::get(db, id)).transpose()?;
    let closed = role.as_ref().is_some_and(|r| r.state != RoleState::Open);
    let accepted = o.state == OpportunityState::Accepted;
    // The same limit as opportunities::answer. Once a pack is ready the choice is locked.
    let locked = accepted
        && applications.iter().any(|a| {
            a.opportunity_id == o.id
                && !matches!(
                    a.state,
                    ApplicationState::Withdrawn | ApplicationState::Closed | ApplicationState::Preparing
                )
        });
    Ok(localized(hi, |hi| {
        let say = |en: &'static str, hindi: &'static str| if hi { hindi } else { en };
        let what = if accepted {
            say("You said go ahead.", "आपने आगे बढ़ने के लिए कहा था।")
        } else {
            say("You said no.", "आपने मना किया था।")
        };
        let mut detail = vec![what.into()];
        let link = if closed {
            detail.push(if hi {
                "इस नौकरी के लिए अब आवेदन नहीं कर सकते।".into()
            } else {
                applications::VacancyProblem::Unavailable.error().message
            });
            None
        } else {
            role.as_ref().map(|r| r.url.clone()).or_else(|| o.url.clone())
        };
        let explanation = if locked {
            say(
                "An application is already under way. You can no longer undo this choice.",
                "आवेदन की प्रक्रिया शुरू हो गई है। अब आप अपना जवाब वापस नहीं ले सकते।",
            )
        } else if o.decline_reason.as_deref() == Some("not_this_company") {
            say(
                "Undo takes back your answer and lets us suggest this employer again.",
                "जवाब वापस लेने पर हम इस कंपनी की नौकरियाँ फिर से सुझा सकेंगे।",
            )
        } else {
            say(
                "Undo takes back your answer about this job. It does not withdraw an application.",
                "इससे सिर्फ़ इस नौकरी के लिए आपका जवाब वापस होगा। कोई आवेदन वापस नहीं होगा।",
            )
        };
        detail.push(explanation.into());
        let undo = [("undo", say("Undo", "जवाब वापस लें"), false)];
        item(format!("role:{}", o.id), job(o, hi), detail, link, if locked { &[] } else { &undo })
    }))
}

// Keep stored options and the question's deduplication key intact. Show the dated slots
// in the current zone on both new pages and questions saved before zone labels were added.
pub(super) fn question(q: &crate::flags::Question, detail: &[String], zone: &str, hi: bool) -> PageItem {
    localized(hi, |hi| {
        let mut title = q.text.clone();
        let mut options = q.options.clone();
        match q.kind.as_str() {
            "profile" if hi && q.text == "Is this right?" && q.options == ["Looks right", "Edit"] => {
                title = "क्या यह जानकारी सही है?".into();
                options = vec!["हाँ, सही है".into(), "बदलाव करें".into()];
            }
            "availability" => {
                if let Some((company, role)) = q
                    .text
                    .strip_suffix(". Can you do any of these?")
                    .and_then(|text| text.split_once(" suggested a time to talk about "))
                    && let Some(slots) = q.data["slots"].as_array()
                    && slots.len() == options.len()
                {
                    if hi {
                        title = format!(
                            "{company} ने {role} के बारे में बात करने के लिए समय सुझाया है। इनमें से कौन सा समय आपके लिए ठीक है?"
                        );
                    }
                    for (choice, slot) in options.iter_mut().zip(slots) {
                        if let Some(start) = slot["starts_at"].as_i64() {
                            *choice = time::appointment(start, zone, hi);
                        }
                    }
                }
            }
            _ => {}
        }
        let actions: Vec<_> = (0..options.len()).map(|n| format!("option_{n}")).collect();
        let mut choices: Vec<_> =
            actions.iter().zip(&options).map(|(a, t)| (a.as_str(), t.as_str(), false)).collect();
        choices.push(("answer", if hi { "भेजें" } else { "Send" }, true));
        item(format!("question:{}", q.id), title, detail.to_vec(), None, &choices)
    })
}
