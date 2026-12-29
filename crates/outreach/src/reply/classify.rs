//! What kind of message came back, decided in code from its headers and words. Nothing that reads
//! language later may undo a decision made here; it may only add a stop.
//!
//! When in doubt it is a `reply`: that ends the sequence and shows the message to a person, which
//! is the safe way to be wrong.

use regex::Regex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReplyKind {
    /// Our message could not be delivered.
    Bounce,
    /// A machine answered: out of office, a ticket number, a delay notice.
    Auto,
    /// They call it spam, harassment or worse.
    Complaint,
    /// They asked not to be written to.
    Stop,
    /// A person wrote back.
    Reply,
}

#[derive(Debug, Clone, Default)]
pub struct Letter<'a> {
    pub from: &'a str,
    pub subject: &'a str,
    pub text: &'a str,
    pub headers: &'a Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub kind: ReplyKind,
    /// One sentence for a person.
    pub why: String,
    /// A bounce: the address itself does not work. Otherwise the trouble may pass.
    pub dead: bool,
    /// An automatic answer says the person is no longer there.
    pub left: bool,
}
impl Verdict {
    fn new(kind: ReplyKind, why: &str) -> Self {
        Verdict { kind, why: why.into(), dead: false, left: false }
    }
}

macro_rules! re {
    ($name:ident, $p:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($p).expect("built-in pattern"));
    };
}

/// A whole message that means stop, in any case, without its punctuation.
const STOP_WORDS: &[&str] = &[
    "stop",
    "stopall",
    "stop all",
    "stop please",
    "please stop",
    "unsubscribe",
    "cancel",
    "end",
    "quit",
    "optout",
    "opt out",
    "remove",
    "remove me",
    "no more",
    "रुकें",
    "रुको",
    "रोकें",
    "बंद",
    "बंद करो",
    "बंद करें",
    "band karo",
    "mat bhejo",
    "baja",
    "darme de baja",
    "abmelden",
    "stopp",
    "arret",
    "arrêt",
    "désinscrire",
    "désabonner",
    "cancellami",
    "parar",
    "pare",
    "sair",
    "descadastrar",
    "停止",
    "退订",
];

re!(DAEMON, r"(?i)^(?:mailer-daemon|postmaster|mail-daemon|maildelivery|bounces?|bounce[+-].*)(?:@|$)");
re!(
    FAILED_SUBJECT,
    r"(?i)^(?:undeliver(?:able|ed)|delivery (?:status notification|failure|has failed)|mail delivery (?:failed|failure|subsystem)|returned mail|failure notice|message not delivered|mail system error|não entregue|unzustellbar|non remis|no se ha podido entregar)"
);
re!(STATUS, r"\b([45])\.(\d{1,3})\.(\d{1,3})\b");
re!(
    DELAYED,
    r"(?i)\b(?:delivery (?:is |has been )?(?:delayed|delay)|(?:still|will) (?:be )?(?:retry|retried|retrying|keep trying|continue to try|try again)|has not yet been delivered|this is a warning message only|no action is required)"
);
re!(
    DEAD,
    r"(?i)\b(?:user unknown|unknown user|no such (?:user|recipient|mailbox|address|person)|(?:address|user|account|mailbox|recipient|email account)(?: [^\s]+)? (?:was )?(?:not found|does not exist|doesn't exist|no longer exists|is (?:disabled|inactive|unavailable|invalid))|invalid (?:recipient|mailbox|address)|address rejected|domain (?:not found|does not exist)|couldn't be found|could not be found)"
);
re!(
    FULL,
    r"(?i)\b(?:mailbox (?:is )?full|over quota|quota exceeded|exceeded (?:its )?(?:storage|quota)|insufficient storage)"
);
re!(
    REFUSED,
    r"(?i)\b(?:blocked|blacklist(?:ed)?|blocklist(?:ed)?|spam|policy|reputation|not authori[sz]ed|dmarc|spf|dkim|rate limit(?:ed)?)\b"
);

// Some mailboxes omit automatic headers and keep the original subject.
// Only a complete absence notice qualifies. Extra words can be a decision.
re!(
    ABSENCE_ONLY,
    r"(?i)^(?:i am |i['’]m )?out of (?:the )?office (?:until|till|through) (?:next )?(?:monday|tuesday|wednesday|thursday|friday|saturday|sunday|tomorrow)\.?$"
);
re!(
    AUTO_SUBJECT,
    r"(?i)^(?:(?:re|aw|sv): *)?(?:automatic reply|auto(?:matic|mated)?[- ]?(?:reply|response|responder|answer)|(?:i am |i'm )?out of (?:the )?office *(?:$|[:;,.!(\[–-]|re:|until|from|reply|message|notification)|ooo\b|away from (?:my )?(?:email|desk|the office)|on (?:annual |parental |maternity |paternity )?leave\b|abwesenheit|automatische antwort|réponse automatique|absence du bureau|respuesta automática|fuera de la oficina|resposta automática|risposta automatica|स्वचालित)"
);
re!(
    LEFT,
    r"(?i)\b(?:no longer (?:with|works? (?:at|for|here)|employed|part of)|(?:has|have) left (?:the )?(?:company|organi[sz]ation|firm|business|team|role|us)|is not (?:with|at) (?:us|the company) any ?more|moved on from)"
);

re!(
    COMPLAINT,
    r"(?ix)
    \b(?:this|it|that|which)\ (?:is|was|looks\ like)\ (?:just\ |pure\ |obvious\ |clearly\ )?(?:spam|harassment|a\ scam)\b
    | \b(?:stop|quit)\ (?:the\ )?(?:spam(?:ming)?|harass(?:ing|ment))\b | \byou(?:'re|\ are)\ (?:a\ )?(?:spam(?:mer|ming)?|harassing)\b
    | \b(?:report(?:ed|ing)?|mark(?:ed|ing)?|flag(?:ged|ging)?)\ (?:you|this|it|your\ (?:e-?mails?|messages?|account|number))\ (?:as\ spam|for\ spam|to\ (?:the\ )?(?:police|authorit\w+|ico|ftc|trai|regulator|your\ provider|google|whatsapp))
    | \bcease\ and\ desist\b | \b(?:gdpr|data\ protection|privacy)\ (?:complaint|violation|breach)\b | \bcomplain(?:t|ing)?\ (?:to|with)\ (?:the\ )?(?:ico|ftc|police|regulator|data\ protection|consumer)
    | \b(?:legal\ action|sue)\ (?:against\ )?you\b.{0,40}\b(?:e-?mail|messag|contact|text|call|writ)
    | ^feedback-type:\ *abuse"
);

// Asking for the source alone can be an ordinary question. With an explicit
// stop it is also a privacy complaint and must count against sending limits.
re!(
    CONTACT_SOURCE,
    r"(?i)\b(?:how did you|where did you|how did (?:your team|you all))\s+(?:get|find|obtain)\s+(?:my|our)\s+(?:e-?mail(?: address)?|number|contact details)\b"
);

re!(
    STOP_PHRASE,
    r"(?ix)
    \bunsubscribe\b | \bopt(?:\ me)?[\ -]out\b | \bleave\ (?:me|us)\ alone\b | \blose\ my\ (?:number|e-?mail|address)\b
    | \b(?:stop|quit|cease)\ (?:contacting|messag(?:e|ing)|e-?mail(?:ing)?|text(?:ing)?|call(?:ing)?|writing|bothering|pestering|chasing)\b
    | \bstop\ (?:sending|with)(?:\ (?:me|us))?\ ?(?:$|[.,!]|\b(?:these|this|those|any|your|more|such|e-?mails?|messages?|texts?|reminders?|stuff|things)\b)
    | \bstop\ (?:these|this|the|all|your)\ (?:e-?mails?|messages?|texts?|calls?|reminders?|mailings?)\b
    | \b(?:don'?t|do\ not|never)\ (?:ever\ )?(?:contact|e-?mail|message|text|call|write\ to|bother|approach)\ (?:me|us|this\ (?:number|address))\b
    | \b(?:remove|take|delete|drop)\ (?:me|us|my\ (?:e-?mail|number|address|name|details|data|contact))\b.{0,20}\b(?:from|off)\b
    | \btake\ (?:me|us)\ off\b | \bno\ more\ (?:e-?mails?|messages?|texts?|calls?|reminders?)\b
    | \b(?:don'?t|do\ not|no\ longer)\ (?:want|wish)\ to\ (?:receive|get|hear|be\ contacted)\b
    | \b(?:message|msg|mail|call|phone)\ mat\ (?:karo|kar|karna|bhejo|kijiye)\b | मैसेज\ (?:मत|न|ना) | संपर्क\ (?:मत|न|ना) | मत\ भेज
    | \bno\ me\ (?:contact|escrib|env[ií]|llam|mand)\w* | \bd(?:ar|e)me\ de\ baja\b | \bdejen?\ de\ (?:escribir|enviar|llamar|contactar)
    | \bne\ (?:me|nous|m')\ ?(?:contactez|écrivez|envoyez|appelez)\ (?:plus|pas) | \bdésinscri | \bdésabonn
    | \bkeine\ (?:weiteren\ )?(?:e-?mails?|nachrichten|anrufe)\b | \bbitte\ abmelden\b | \bnicht\ mehr\ (?:kontaktieren|anschreiben)\b
    | \bn[ãa]o\ me\ (?:contat|envi|mand|lig)\w* | \bpare\ de\ (?:enviar|mandar|ligar|escrever)"
);
// Words before a phrase that turn it round: "please don't stop emailing me".
re!(TURNED, r"(?i)(?:\b(?:don'?t|do not|never|won'?t|will not|didn'?t|not to|not)\s+)$");
// "Do not call me before ten" is about when, not whether.
re!(
    WHEN,
    r"(?i)^\s*(?:\w+\s+)?(?:before|until|till|while|during|between|after|at|on|this (?:week|morning|afternoon|evening)|today|tomorrow|tonight)\b"
);

re!(
    WROTE,
    r"(?im)^\s*(?:on\b.{5,200}\bwrote:|am\b.{5,200}\bschrieb.{0,80}:|le\b.{5,200}\ba écrit\s*:|el\b.{5,200}\bescribió:|em\b.{5,200}\bescreveu:|il\b.{5,200}\bha scritto:|.{3,120}\bने लिखा:)\s*$"
);
re!(WROTE_TWO_LINES, r"(?im)^\s*on\b[^\n]{5,160}\n[^\n]{0,120}\bwrote:\s*$");
re!(
    DIVIDER,
    r"(?im)^\s*(?:-{2,}\s*(?:original|forwarded|ursprüngliche)[^\n]{0,40}-{2,}|_{10,}|begin forwarded message:|from:[^\n]+\n(?:[^\n]*\n)?\s*(?:sent|to|date|subject):[^\n]*|von:[^\n]+\n\s*gesendet:[^\n]*)\s*$"
);

/// What they wrote themselves, without our message quoted under it. Our own footer says
/// "unsubscribe", and that must not be taken for their wish.
pub fn own_words(text: &str) -> String {
    let unquoted: String = text
        .replace("\r\n", "\n")
        .lines()
        .filter(|l| !l.trim_start().starts_with('>'))
        .map(|l| format!("{l}\n"))
        .collect();
    let cut = [WROTE.find(&unquoted), WROTE_TWO_LINES.find(&unquoted), DIVIDER.find(&unquoted)]
        .into_iter()
        .flatten()
        .map(|m| (m.start(), m.end()))
        .min();
    let own = match cut {
        // Answered underneath: what follows the quote is theirs.
        Some((at, end)) if unquoted[..at].trim().is_empty() && text.contains("\n>") => {
            unquoted[end..].to_string()
        }
        Some((at, _)) => unquoted[..at].to_string(),
        None => unquoted,
    };
    own.trim().to_string()
}

fn head(t: &str, n: usize) -> String {
    t.chars().take(n).collect()
}
fn bare(t: &str) -> String {
    let kept: String = t
        .to_lowercase()
        .chars()
        // Indic vowel signs are marks, not letters, and dropping them would change the word.
        .filter(|c| {
            c.is_alphanumeric()
                || c.is_whitespace()
                || ('\u{900}'..='\u{97f}').contains(c) && !matches!(c, '।' | '॥')
        })
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn says(headers: &Value, key: &str) -> Option<String> {
    headers[key].as_str().map(|v| v.trim().to_lowercase()).filter(|v| !v.is_empty())
}

fn asks_to_stop(own: &str) -> Option<String> {
    let head = head(own, 400).replace('\u{2019}', "'");
    STOP_PHRASE
        .find_iter(&head)
        .find(|m| {
            let negated = m.as_str().to_lowercase().starts_with(['s', 'q', 'c', 'u'])
                && TURNED.is_match(&head[..m.start()]);
            let timed = m.as_str().to_lowercase().contains("call") && WHEN.is_match(&head[m.end()..]);
            !negated && !timed
        })
        .map(|m| m.as_str().trim().to_string())
}

pub fn classify(l: &Letter) -> Verdict {
    use ReplyKind::{Auto, Bounce, Complaint, Reply, Stop};
    let mailbox = l.from.trim();
    let automatic = says(l.headers, "auto_submitted").is_some_and(|v| v != "no")
        || says(l.headers, "x_autoreply").is_some_and(|v| v != "no" && v != "false")
        || says(l.headers, "precedence")
            .is_some_and(|v| matches!(v.as_str(), "bulk" | "junk" | "auto_reply" | "list"));
    let daemon = DAEMON.is_match(mailbox);
    let told = l.headers["delivery_failure"] == true;

    if told || daemon || (automatic && FAILED_SUBJECT.is_match(l.subject.trim())) {
        let all = format!("{}\n{}", l.subject, head(l.text, 8_000));
        let status = STATUS.captures(&all).map(|c| (c[1].to_string(), c[2].to_string(), c[3].to_string()));
        let temporary = status.as_ref().is_some_and(|s| s.0 == "4");
        if (DELAYED.is_match(&all) || temporary) && !DEAD.is_match(&all) {
            return Verdict::new(Auto, "The mail server says delivery is delayed. It is still trying.");
        }
        // The inbox flags everything a postmaster writes, and some of it is about something else.
        let evidence = status.is_some()
            || DEAD.is_match(&all)
            || FULL.is_match(&all)
            || FAILED_SUBJECT.is_match(l.subject.trim())
            || (told && !daemon);
        if !evidence {
            return Verdict::new(Auto, "A mail server wrote, but not about a failed message.");
        }
        let full = FULL.is_match(&all) || status.as_ref().is_some_and(|s| s.1 == "2" && s.2 == "2");
        let refused =
            status.as_ref().is_some_and(|s| s.1 == "7") || (REFUSED.is_match(&all) && !DEAD.is_match(&all));
        let dead = !full && !refused && (DEAD.is_match(&all) || status.as_ref().is_some_and(|s| s.1 == "1"));
        let why = if full {
            "Their mailbox is full."
        } else if refused {
            "Their mail server refused the message."
        } else if dead {
            "That address does not work."
        } else {
            "The message could not be delivered."
        };
        return Verdict { dead, ..Verdict::new(Bounce, why) };
    }

    let own = own_words(l.text);
    if STOP_WORDS.contains(&bare(&own).as_str()) {
        return Verdict::new(Stop, &format!("They wrote \"{}\".", head(own.trim(), 40)));
    }
    if automatic || AUTO_SUBJECT.is_match(l.subject.trim()) || ABSENCE_ONLY.is_match(own.trim()) {
        let left = LEFT.is_match(&head(&own, 1_000));
        let why = if left {
            "An automatic answer says they are no longer there."
        } else {
            "An automatic answer, such as an out-of-office note."
        };
        return Verdict { left, ..Verdict::new(Auto, why) };
    }
    if let Some(m) = COMPLAINT.find(&head(&own, 600).replace('\u{2019}', "'")) {
        return Verdict::new(Complaint, &format!("They complained: \"{}\".", head(m.as_str().trim(), 80)));
    }
    if let Some(m) = asks_to_stop(&own) {
        if let Some(source) = CONTACT_SOURCE.find(&own) {
            return Verdict::new(Complaint, &format!("They complained: \"{}\".", head(source.as_str(), 80)));
        }
        return Verdict::new(Stop, &format!("They asked to stop: \"{}\".", head(&m, 80)));
    }
    Verdict::new(
        Reply,
        if own.is_empty() { "They answered without words of their own." } else { "They wrote back." },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn kind(text: &str) -> ReplyKind {
        classify(&Letter { from: "asha@example.com", text, headers: &json!({}), ..Default::default() }).kind
    }

    #[test]
    fn stops_in_many_words() {
        for t in [
            "STOP",
            " stop. ",
            "Unsubscribe!",
            "बंद करो",
            "please stop",
            "Please remove me from your list.",
            "take me off this",
            "Do not contact me again",
            "Don’t email me anymore",
            "stop sending me these",
            "Stop messaging",
            "I don't want to receive this",
            "no more emails please",
            "Leave me alone",
            "opt-out",
            "message mat karo",
            "कृपया मुझे मैसेज मत भेजिए",
            "No me escriban más",
            "Ne me contactez plus",
            "Bitte keine weiteren E-Mails",
            "Pare de enviar isso",
            "Thanks, but I'm not looking. Please unsubscribe me.",
            "Remove my number from your database",
        ] {
            assert_eq!(kind(t), ReplyKind::Stop, "{t}");
        }
    }
    #[test]
    fn ordinary_answers_are_not_stops() {
        for t in [
            "Don't stop now, this is great",
            "The meeting will end at 5",
            "Please cancel my order 123",
            "We will stop by your office on Monday",
            "Please don't stop emailing me",
            "Don't call me before ten, I am in class",
            "Do not call me today, I am travelling. Tomorrow works.",
            "Stop sending invoices to my old address, use this one instead",
            "Remove the second item from the order",
            "Interested! Tell me more.",
            "Not now, maybe in spring.",
            "The bus stop is opposite",
            "Your mail landed in my spam folder, sorry for the delay",
            "My lawyer will look at the contract",
            "How did you get my number?",
            "How did you get my email?",
            "We may take legal action against the supplier",
            "",
        ] {
            assert_eq!(kind(t), ReplyKind::Reply, "{t}");
        }
    }
    #[test]
    fn complaints() {
        for t in [
            "How did you get my email? Stop contacting me",
            "Please unsubscribe me. Where did you find my email address?",
            "This is spam.",
            "I have reported you for spam",
            "I am reporting this to the police",
            "Stop harassing me",
            "You're spamming me",
            "GDPR violation, expect a letter",
            "I marked this as spam",
            "We will take legal action against you if you email us again",
        ] {
            assert_eq!(kind(t), ReplyKind::Complaint, "{t}");
        }
    }
    #[test]
    fn our_own_footer_quoted_back_is_not_their_wish() {
        for t in [
            "Sounds good, Tuesday works.\n\nOn Mon, 5 Jan 2026 at 10:00, Desk <desk@studio.example> wrote:\n> Hello\n> To stop, reply unsubscribe.",
            "Sounds good.\n\nOn Mon, 5 Jan 2026 at 10:00, Desk\n<desk@studio.example> wrote:\nReply unsubscribe to stop.",
            "Yes please\n\n-----Original Message-----\nFrom: Desk\nunsubscribe here",
            "Yes please\n\n________________________________\nFrom: Desk <desk@studio.example>\nSent: Monday\nunsubscribe here",
            "Gern.\n\nAm 05.01.2026 um 10:00 schrieb Desk <desk@studio.example>:\nunsubscribe",
            "> Reply unsubscribe to stop.\nYes, count me in",
        ] {
            assert_eq!(kind(t), ReplyKind::Reply, "{t}");
        }
        let under = "On Mon, 5 Jan 2026 at 10:00, Desk wrote:\n> Hello\n\nPlease stop emailing me";
        assert_eq!(kind(under), ReplyKind::Stop, "answered under the quote");
    }
    #[test]
    fn machines_are_told_from_people() {
        let c = |from: &str, subject: &str, text: &str, h: Value| {
            classify(&Letter { from, subject, text, headers: &h })
        };
        assert_eq!(
            c("asha@example.com", "Automatic reply: Your plans", "I am away.", json!({})).kind,
            ReplyKind::Auto
        );
        assert_eq!(
            c("asha@example.com", "Re: plans", "Back Monday", json!({ "auto_submitted": "auto-replied" }))
                .kind,
            ReplyKind::Auto
        );
        assert_eq!(
            c("asha@example.com", "Re: plans", "Yes", json!({ "auto_submitted": "no" })).kind,
            ReplyKind::Reply
        );
        assert_eq!(kind("I am out of office until Monday"), ReplyKind::Auto);
        assert_eq!(kind("I'm out of the office until next Tuesday."), ReplyKind::Auto);
        assert_eq!(kind("I am out of office until Monday. Please stop emailing me."), ReplyKind::Stop);
        // No header says so, and a person may well write this. Wrong as a reply only stops the sequence.
        assert_eq!(
            c(
                "asha@example.com",
                "Re: plans",
                "I'm out of the office until Monday, but yes, go ahead.",
                json!({})
            )
            .kind,
            ReplyKind::Reply
        );
        assert_eq!(
            c("asha@example.com", "Out of office furniture", "Do you sell desks?", json!({})).kind,
            ReplyKind::Reply
        );
        let gone = c(
            "asha@example.com",
            "Re: plans",
            "Asha is no longer with the company.",
            json!({ "auto_submitted": "auto-replied" }),
        );
        assert!(gone.kind == ReplyKind::Auto && gone.left);
        let stop = c("asha@example.com", "", "STOP", json!({ "auto_submitted": "auto-replied" }));
        assert_eq!(stop.kind, ReplyKind::Stop, "a bare stop counts whatever sent it");
    }
    #[test]
    fn bounces_and_whether_the_address_is_dead() {
        let c = |subject: &str, text: &str| {
            classify(&Letter { from: "MAILER-DAEMON@mx.example", subject, text, headers: &json!({}) })
        };
        let v = c("Undeliverable: plans", "550 5.1.1 <asha@example.com>: user unknown");
        assert!(v.kind == ReplyKind::Bounce && v.dead);
        let v = c(
            "Delivery Status Notification (Failure)",
            "Address not found. Your message wasn't delivered to asha@example.com",
        );
        assert!(v.kind == ReplyKind::Bounce && v.dead);
        let v = c("Undeliverable: plans", "552 5.2.2 The mailbox is full");
        assert!(v.kind == ReplyKind::Bounce && !v.dead);
        let v = c("Undeliverable: plans", "550 5.7.1 Message blocked due to spam policy");
        assert!(v.kind == ReplyKind::Bounce && !v.dead, "our message was refused; the address is fine");
        let v = c(
            "Delivery Status Notification (Delay)",
            "Delivery is delayed. We will keep trying for 46 hours. 4.4.1",
        );
        assert_eq!(v.kind, ReplyKind::Auto);
        let weekly = classify(&Letter {
            from: "postmaster@mx.example",
            subject: "Your weekly quarantine digest",
            text: "Three messages are held.",
            headers: &json!({ "delivery_failure": true }),
        });
        assert_eq!(weekly.kind, ReplyKind::Auto);
        let person = classify(&Letter {
            from: "asha@example.com",
            subject: "Undeliverable parcels",
            text: "The courier could not find the house.",
            headers: &json!({}),
        });
        assert_eq!(person.kind, ReplyKind::Reply);
    }
    proptest! {
        #[test]
        fn never_panics(from in ".{0,20}", subject in ".{0,60}", text in "(?s).{0,400}") {
            let _ = classify(&Letter { from: &from, subject: &subject, text: &text, headers: &json!({ "auto_submitted": subject }) });
        }
        /// Whatever we quoted under it, a plain stop stays a stop.
        #[test]
        fn a_stop_survives_any_quote(quote in "[a-z \n]{0,200}") {
            let t = format!("Please stop emailing me.\n\nOn Mon, 5 Jan 2026 at 10:00, Desk wrote:\n{quote}");
            prop_assert_eq!(kind(&t), ReplyKind::Stop);
        }
    }
}
