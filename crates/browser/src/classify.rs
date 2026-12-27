//! What a click or key press would do to the world.
//!
//! A control is `Act` only when its structure shows it is harmless: a link to another page, a tab,
//! an expander, a menu opener, a field being chosen, a search field or a form that only fetches
//! (GET), paging. Anything else is `Send`, because Chausar cannot tell what it does. Enter in
//! anything editable is `Send` unless the field is a search or its form only fetches; the field is
//! judged by its name and kind, never by what was typed into it. Words can only raise the effect,
//! to `Send`, `Publish` or `Spend`, never lower it; they are there so the owner is told why.
//! Policy then decides whether the owner is asked.

use chausar_kernel::Effect;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What we could learn about the element, from the page itself.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Element {
    pub tag: String,
    /// `type` attribute, lower case.
    pub kind: String,
    pub role: String,
    /// The control's own label: visible text of a button or link; for a field, its label, name or
    /// placeholder. Never what was typed into a field.
    pub text: String,
    pub href: String,
    /// The link only moves within this page, or runs a script.
    pub same_page: bool,
    pub rel: String,
    pub in_form: bool,
    /// The form submits with GET (searches, filters).
    pub form_get: bool,
    /// Where the form goes.
    pub form_action: String,
    pub form_has_password: bool,
    pub form_has_card: bool,
    pub autocomplete: String,
    /// Everything a field is called: label, name, id, placeholder, title. Never what is in it.
    pub names: String,
    /// The text beside a field, when it is short.
    pub beside: String,
    /// How many digits a field for a short number takes; 0 for any other field.
    pub digits: u32,
    /// Label of the form's submit button, for Enter pressed in a field.
    pub submit_text: String,
    /// A text field, text area or editable region.
    pub editable: bool,
    /// A search field, by its kind, role or name.
    pub search: bool,
    /// Opens and closes something on the page (`aria-expanded`, `<summary>`).
    pub expander: bool,
    /// Opens a menu or list (`aria-haspopup`).
    pub popup: bool,
    /// A tab of a tab list.
    pub tab: bool,
    /// Inside the page's navigation, such as page numbers.
    pub in_nav: bool,
    /// Inside a frame from a check-for-people service.
    pub in_challenge: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Verdict {
    /// Ordinary browsing, or a change with this effect.
    Effect { effect: Effect, why: String },
    /// Only the person may do this: passwords, card numbers, codes, checks for people.
    Person { why: String },
}

/// What the agent is trying to do to the element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    Click,
    /// Enter in a field (also a line break typed into one).
    Submit,
    Type,
    Other,
}

pub fn unknown() -> Verdict {
    Verdict::Effect { effect: Effect::Send, why: "Chausar cannot tell what this button does.".into() }
}

pub use chausar_intent::{is_enter, words};

/// Words that mostly move things along. Where the gate holds whatever leaves, they are tried first.
const LIGHT: &[&str] = &["accept", "agree", "next", "ok"];
/// The same where nobody is signed in and nothing was put in: there is nothing to send or to lose.
const LIGHT_ALONE: &[&str] = &[
    "continue", "done", "finish", "yes", "confirm", "save", "update", "cancel", "decline", "remove",
    "log in", "login", "sign in", "signin",
];

/// Whether the words on a control say that pressing it sends, publishes or pays, and not only that it
/// goes on.
pub fn told(label: &str, link: bool, alone: bool) -> bool {
    let light = |w: &str| LIGHT.contains(&w) || (alone && LIGHT_ALONE.contains(&w));
    match words(label, link) {
        None => false,
        Some((Effect::Send, _)) => chausar_intent::SEND
            .iter()
            .filter(|w| !light(w))
            .any(|w| chausar_intent::has(label, &[w]).is_some()),
        Some(_) => true,
    }
}

fn verdict(effect: Effect, why: impl Into<String>) -> Verdict {
    Verdict::Effect { effect, why: why.into() }
}

/// The higher of what the structure says and what the words say. When they agree, the words give
/// the owner the better reason.
fn raise(base: Verdict, label: &str, link: bool) -> Verdict {
    match (&base, words(label, link)) {
        (Verdict::Effect { effect, .. }, Some((e, why))) if e >= *effect && e > Effect::Act => {
            verdict(e, why)
        }
        _ => base,
    }
}

pub fn classify(g: Gesture, e: Option<&Element>) -> Verdict {
    let Some(e) = e else {
        return match g {
            Gesture::Click | Gesture::Submit => verdict(
                Effect::Send,
                "Nothing could be found there to look at, so this is treated as sending.",
            ),
            _ => verdict(Effect::Act, "browsing"),
        };
    };
    if e.in_challenge {
        return Verdict::Person {
            why: "This is a check that a person is using the page. Only the owner may answer it.".into(),
        };
    }
    let secret_field = secret(e);
    match g {
        Gesture::Type if secret_field => {
            return Verdict::Person {
                why: "This field takes a password, card number or code. Only the owner types those.".into(),
            };
        }
        Gesture::Type => return verdict(Effect::Act, "typing into the page"),
        Gesture::Other => return verdict(Effect::Act, "browsing"),
        _ => {}
    }
    if e.form_has_card && (g == Gesture::Submit || submits(e)) {
        return raise(verdict(Effect::Spend, "The form asks for card details."), &e.text, false);
    }
    let field = e.editable
        || (matches!(e.tag.as_str(), "input" | "textarea" | "select")
            && !matches!(e.kind.as_str(), "submit" | "button" | "image" | "reset" | "checkbox" | "radio"));
    if g == Gesture::Submit && field {
        // Enter in a field: what the form does, judged by the field and its form, not the message.
        let label =
            if e.submit_text.is_empty() { e.text.clone() } else { format!("{} {}", e.submit_text, e.text) };
        let base = if e.search {
            verdict(Effect::Act, "a search field")
        } else if e.in_form && e.form_get {
            verdict(Effect::Act, "a search or filter form")
        } else {
            let name = if e.text.trim().is_empty() {
                "this field".to_string()
            } else {
                format!("\"{}\"", e.text.trim())
            };
            verdict(Effect::Send, format!("Pressing Enter in {name} can send what was typed."))
        };
        return raise(base, &label, false);
    }
    // A click, or Enter or Space on something that is not a field.
    if field {
        return verdict(Effect::Act, "choosing a field");
    }
    let link = e.tag == "a" || e.role == "link";
    let real_link = link
        && !e.href.is_empty()
        && !e.same_page
        && !e.href.trim_start().to_lowercase().starts_with("javascript:");
    let base = if matches!(e.kind.as_str(), "checkbox" | "radio") && e.in_form && e.role != "switch" {
        verdict(Effect::Act, "choosing an option in a form")
    } else if submits(e) && e.form_get {
        verdict(Effect::Act, "a search or filter form")
    } else if submits(e) {
        verdict(Effect::Send, "This submits a form.")
    } else if real_link {
        verdict(Effect::Act, "following a link to another page")
    } else if e.tab || e.role == "tab" {
        verdict(Effect::Act, "switching tabs on the page")
    } else if e.expander || e.tag == "summary" {
        verdict(Effect::Act, "opening or closing part of the page")
    } else if e.popup {
        verdict(Effect::Act, "opening a menu")
    } else if e.in_nav
        && (e.rel == "next"
            || e.rel == "prev"
            || e.text.trim().chars().all(|c| c.is_ascii_digit()) && !e.text.trim().is_empty())
    {
        verdict(Effect::Act, "moving between pages")
    } else {
        unknown()
    };
    raise(base, &e.text, real_link)
}

/// What a field for a code, a PIN or a card is called. `pin code` is an address in India.
const SECRETS: &[&str] = &[
    "password",
    "passcode",
    "passwort",
    "contraseña",
    "mot de passe",
    "senha",
    "otp",
    "totp",
    "mfa code",
    "2fa code",
    "one time password",
    "one time code",
    "one time pin",
    "verification code",
    "security code",
    "authentication code",
    "authorisation code",
    "authorization code",
    "auth code",
    "login code",
    "sms code",
    "cvv",
    "cvv2",
    "cvc",
    "cvc2",
    "csc",
    "pin",
    "upi pin",
    "mpin",
    "tpin",
    "atm pin",
    "pin number",
    "tan",
    "sms tan",
    "mtan",
    "phototan",
    "grid value",
    "grid card",
    "authenticator code",
    "authenticator",
    "two factor code",
    "backup code",
    "recovery code",
    "debit card",
    "credit card",
    "cc num",
    "ccnum",
    "cc number",
    "kartennummer",
    "kreditkarte",
    "kreditkartennummer",
    "numéro de carte",
    "número de tarjeta",
    "número do cartão",
    "numero carta",
    "कार्ड नंबर",
    "card number",
    "card no",
    "cardnumber",
    "ccnumber",
    "código de verificación",
    "code de vérification",
    "bestätigungscode",
    "sicherheitscode",
    "ओटीपी",
    "पिन",
    "यूपीआई पिन",
    "पासवर्ड",
    "सीवीवी",
    "सत्यापन कोड",
    "ওটিপি",
    "পিন",
    "ஓடிபி",
    "ఓటీపీ",
    "ಒಟಿಪಿ",
    "ഒടിപി",
    "ઓટીપી",
    "ਓਟੀਪੀ",
];
/// The same beside the field, where less is certain: only words that mean nothing else.
const SECRETS_BESIDE: &[&str] = &[
    "otp",
    "one time password",
    "one time code",
    "one time pin",
    "verification code",
    "security code",
    "authentication code",
    "upi pin",
    "mpin",
    "cvv",
    "cvc",
    "digit code",
    "digit pin",
    "code sent",
    "code we sent",
    "sent to your phone",
    "sent to your mobile",
    "we texted",
    "texted to",
    "texted you",
    "on the back",
    "back of your card",
    "authenticator app",
    "digit number",
    "ओटीपी",
    "यूपीआई पिन",
    "सत्यापन कोड",
];
const POSTAL: &[&str] =
    &["pin code", "pincode", "postal", "postcode", "zip", "delivery pin", "पिन कोड", "पिनकोड"];

/// Words as they are told apart in a field's name: `upiPin`, `otp_1`, `card-number`.
fn spaced(names: &str) -> String {
    let mut out = String::new();
    let mut low = false;
    for c in names.chars() {
        if c.is_uppercase() && low {
            out.push(' ');
        }
        low = c.is_lowercase();
        out.push(if c.is_alphabetic() || !c.is_ascii() || c.is_whitespace() { c } else { ' ' });
    }
    out
}

/// A password, a code, a PIN or a card: only the owner types those (safety finding 82).
pub fn secret(e: &Element) -> bool {
    if e.kind == "password"
        || ["password", "cc-", "one-time-code", "card"].iter().any(|k| e.autocomplete.contains(k))
        // One box for each digit is how codes and PINs are asked for.
        || e.digits == 1
    {
        return true;
    }
    let names = [e.names.clone(), spaced(&e.names)];
    // A PIN of four digits is never a postal code, whatever it is called.
    let four = e.digits == 4
        || chausar_intent::has(&format!("{} {}", e.names, e.beside), &["4 digit", "4-digit", "four digit"])
            .is_some();
    let postal = !four && names.iter().any(|n| chausar_intent::has(n, POSTAL).is_some());
    let called = names.iter().any(|n| chausar_intent::has(n, SECRETS).is_some());
    // What stands beside a field counts for a field that takes a number, or has no name of its own.
    let code = names.iter().any(|n| chausar_intent::has(n, &["code"]).is_some());
    let beside = (e.digits > 0 || code || e.names.trim().is_empty())
        && chausar_intent::has(&e.beside, SECRETS_BESIDE).is_some();
    !postal && (called || beside)
}

/// Everything a field is called, and its words told apart.
pub fn called(e: &Element) -> String {
    format!("{} {}", e.names, spaced(&e.names))
}

/// Whether what is typed is itself a card number: 13 to 19 digits that check out.
pub fn card_number(text: &str) -> bool {
    let d: Vec<u32> =
        text.chars().filter(|c| !matches!(c, ' ' | '-')).map_while(|c| c.to_digit(10)).collect();
    if !(13..=19).contains(&d.len()) || text.chars().any(|c| !c.is_ascii_digit() && !matches!(c, ' ' | '-')) {
        return false;
    }
    let sum: u32 = d
        .iter()
        .rev()
        .enumerate()
        .map(|(n, d)| if n % 2 == 1 { if d * 2 > 9 { d * 2 - 9 } else { d * 2 } } else { *d })
        .sum();
    sum.is_multiple_of(10)
}

/// Whether what is typed looks like a code: three to eight digits and nothing else.
pub fn code_like(text: &str) -> bool {
    let t = text.trim();
    (3..=8).contains(&t.chars().count()) && t.chars().all(|c| c.is_numeric())
}

/// A page that asks for something only the owner knows, or is about signing in or approving.
pub fn asks_for_a_code(page: &str) -> bool {
    const ASKS: &[&str] = &[
        "verify",
        "verification",
        "two step",
        "2 step",
        "two factor",
        "authenticate",
        "approve payment",
        "enter the code",
        "enter code",
        "your code",
        "the code",
    ];
    // Most sites have "Sign in" somewhere; one that has little else is there for signing in.
    let signs_in = page.chars().count() < 800
        && chausar_intent::has(page, &["sign in", "log in", "login", "bank"]).is_some();
    signs_in || [SECRETS, SECRETS_BESIDE, ASKS].iter().any(|w| chausar_intent::has(page, w).is_some())
}

/// A field for a short number that does not say it is something harmless.
pub fn unclear_code(e: &Element) -> bool {
    (3..=8).contains(&e.digits) && !plain_number(e)
}

/// Whether a field says that it takes an ordinary number.
pub fn plain_number(e: &Element) -> bool {
    const PLAIN: &[&str] = &[
        "quantity",
        "qty",
        "year",
        "month",
        "day",
        "date",
        "age",
        "amount",
        "phone",
        "mobile",
        "extension",
        "ext",
        "coupon",
        "flat",
        "house",
        "floor",
        "rooms",
        "guests",
        "adults",
        "children",
        "nights",
        "hour",
        "minute",
        "weight",
        "height",
        "width",
        "size",
        "number of",
        "min",
        "max",
        "price",
        "budget",
        "salary",
        "ctc",
        "experience",
        "turnover",
        "employees",
        "area",
        "house",
        "flat",
        "building",
        "street",
        "invoice",
        "reference",
        "order number",
        "order no",
        "year",
        "quantity",
        "weight",
        "height",
        "length",
        "width",
        "मात्रा",
        "मोबाइल",
    ];
    let names = called(e);
    chausar_intent::has(&names, POSTAL).is_some() || chausar_intent::has(&names, PLAIN).is_some()
}

/// Pressing it submits its form.
pub fn submits(e: &Element) -> bool {
    e.in_form
        && (matches!(e.kind.as_str(), "submit" | "image")
            || (e.tag == "button" && e.kind != "button" && e.kind != "reset"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn el(tag: &str, kind: &str, text: &str, in_form: bool) -> Element {
        Element { tag: tag.into(), kind: kind.into(), text: text.into(), in_form, ..Default::default() }
    }
    fn eff(v: Verdict) -> Effect {
        match v {
            Verdict::Effect { effect, .. } => effect,
            Verdict::Person { .. } => panic!("person"),
        }
    }
    fn click(e: &Element) -> Effect {
        eff(classify(Gesture::Click, Some(e)))
    }
    fn enter(e: &Element) -> Effect {
        eff(classify(Gesture::Submit, Some(e)))
    }
    fn field(tag: &str, name: &str, in_form: bool) -> Element {
        Element { editable: true, ..el(tag, if tag == "input" { "text" } else { "" }, name, in_form) }
    }

    #[test]
    fn unclear_is_sending() {
        // The cases that came back as Act before.
        assert_eq!(
            enter(&field("textarea", "Message", false)),
            Effect::Send,
            "Enter in a textarea outside a form"
        );
        assert_eq!(click(&el("button", "button", "", false)), Effect::Send, "a button with only an icon");
        assert_eq!(click(&el("button", "button", "भुगतान करें", false)), Effect::Spend);
        assert_eq!(click(&el("button", "button", "Enviar", false)), Effect::Send);
        let mut div = field("div", "Write a message", false);
        div.role = "textbox".into();
        assert_eq!(enter(&div), Effect::Send, "Enter in a div textbox");
        // Words in the field's label never lower it; what was typed is not in the element at all.
        assert_eq!(enter(&field("div", "Search tips and more", false)), Effect::Send);
        assert_eq!(click(&el("button", "button", "Show more", false)), Effect::Send);
        assert_eq!(click(&el("div", "", "Continue", false)), Effect::Send);
        assert_eq!(eff(classify(Gesture::Click, None)), Effect::Send, "nothing found");
        let hash =
            Element { href: "https://x.test/p#".into(), same_page: true, ..el("a", "", "Pricing", false) };
        assert_eq!(click(&hash), Effect::Send, "a link that only runs a script");
        let switch = Element { role: "switch".into(), ..el("input", "checkbox", "Notifications", false) };
        assert_eq!(click(&switch), Effect::Send, "a switch can save at once");
    }
    #[test]
    fn structure_shows_what_is_harmless() {
        let link = |t: &str| Element { href: "https://x.test/p".into(), ..el("a", "", t, false) };
        assert_eq!(click(&link("Pricing")), Effect::Act);
        assert_eq!(click(&link("Next")), Effect::Act);
        assert_eq!(click(&link("Unsubscribe")), Effect::Send);
        assert_eq!(click(&link("Buy now")), Effect::Spend);
        assert_eq!(click(&link("अभी खरीदें")), Effect::Spend);
        assert_eq!(click(&Element { tab: true, ..el("button", "button", "Settings", false) }), Effect::Act);
        assert_eq!(click(&Element { expander: true, ..el("button", "button", "", false) }), Effect::Act);
        assert_eq!(click(&Element { popup: true, ..el("button", "button", "", false) }), Effect::Act);
        assert_eq!(click(&Element { in_nav: true, ..el("button", "button", "3", false) }), Effect::Act);
        assert_eq!(click(&el("input", "checkbox", "Remember me", true)), Effect::Act);
        assert_eq!(click(&el("input", "checkbox", "I agree", true)), Effect::Send, "agreeing is asked");
        assert_eq!(click(&field("input", "Email", true)), Effect::Act, "choosing a field");
        let search = Element { search: true, ..field("input", "Search", false) };
        assert_eq!(enter(&search), Effect::Act);
        let mut get = field("input", "q", true);
        get.form_get = true;
        assert_eq!(enter(&get), Effect::Act);
        get.submit_text = "Send".into();
        assert_eq!(enter(&get), Effect::Send, "words raise even a GET form");
        let mut sb = el("button", "submit", "Search", true);
        sb.form_get = true;
        assert_eq!(click(&sb), Effect::Act);
    }
    #[test]
    fn words_raise_in_many_languages() {
        for (t, want) in [
            ("Place order", Effect::Spend),
            ("Pay ₹499", Effect::Spend),
            ("Pagar", Effect::Spend),
            ("Jetzt kaufen", Effect::Spend),
            ("Payer", Effect::Spend),
            ("চেক আউট কিনুন", Effect::Spend),
            ("பணம் செலுத்து", Effect::Spend),
            ("Publish", Effect::Publish),
            ("प्रकाशित करें", Effect::Publish),
            ("Veröffentlichen", Effect::Publish),
            ("Send message", Effect::Send),
            ("भेजें", Effect::Send),
            ("Senden", Effect::Send),
            ("Envoyer", Effect::Send),
            ("Inviare", Effect::Send),
            ("Go", Effect::Send),
        ] {
            assert_eq!(click(&el("button", "submit", t, true)), want, "{t}");
        }
        assert_eq!(click(&el("button", "button", "Pay", false)), Effect::Spend);
    }
    #[test]
    fn enter_keys() {
        for k in ["Enter", "Return", "Control+Enter", "Meta+Enter", "\r", "\n", "Shift+Return"] {
            assert!(is_enter(k), "{k:?}");
        }
        for k in ["Tab", "e", "Control+e", "Escape"] {
            assert!(!is_enter(k), "{k:?}");
        }
    }
    #[test]
    fn secrets_and_checks_go_to_the_person() {
        assert!(matches!(
            classify(Gesture::Type, Some(&el("input", "password", "Password", true))),
            Verdict::Person { .. }
        ));
        let mut card = el("input", "text", "Card", true);
        card.autocomplete = "cc-number".into();
        assert!(matches!(classify(Gesture::Type, Some(&card)), Verdict::Person { .. }));
        // By what they are called, however the page writes it (safety finding 82).
        for (names, beside, digits) in [
            ("Enter the 6 digit OTP sent to your phone otp", "", 6),
            ("UPI PIN pin", "", 6),
            ("upiPin", "", 0),
            ("otp_1", "", 0),
            ("txt-cvv", "", 3),
            ("field7", "Enter the code sent to your phone", 6),
            ("", "", 1),
            ("ओटीपी", "", 0),
            ("Card number", "", 0),
            // Safety finding 90.
            ("TAN", "", 6),
            ("Enter your 4 digit PIN code", "", 4),
            ("field3", "3 digits on the back of your card", 3),
            ("number", "Enter the 6 digit number we texted to your mobile", 6),
            ("Debit card cc_num", "", 0),
            ("Kartennummer", "", 0),
            ("Grid value A4", "", 2),
            ("code", "Code from your authenticator app", 6),
        ] {
            let f =
                Element { names: names.into(), beside: beside.into(), digits, ..field("input", names, true) };
            assert!(matches!(classify(Gesture::Type, Some(&f)), Verdict::Person { .. }), "{names} {beside}");
        }
        for (names, beside, digits) in [
            ("PIN code pincode", "", 6),
            ("Email", "We sent a code sent to your phone", 0),
            ("Quantity qty", "", 3),
            ("Adoption year", "", 4),
        ] {
            let f =
                Element { names: names.into(), beside: beside.into(), digits, ..field("input", names, true) };
            assert!(!matches!(classify(Gesture::Type, Some(&f)), Verdict::Person { .. }), "{names}");
            assert!(!unclear_code(&f), "{names}");
        }
        assert!(
            told("Send order", false, true)
                && told("Accept and send", false, true)
                && told("Pay", false, true)
        );
        assert!(told("Continue", false, false) && !told("Continue", false, true));
        assert!(!told("Accept all", false, false) && !told("Next picture", false, false));
        assert!(card_number("4111 1111 1111 1111") && card_number("5555555555554444"));
        assert!(
            !card_number("4111 1111 1111 1112")
                && !card_number("98765 43210")
                && !card_number("order 4111111111111111")
        );
        assert!(code_like("1234") && code_like("١٢٣٤") && !code_like("12") && !code_like("12a4"));
        assert!(unclear_code(&Element { digits: 6, ..field("input", "field7", true) }));
        let mut cap = el("div", "", "I'm not a robot", false);
        cap.in_challenge = true;
        assert!(matches!(classify(Gesture::Click, Some(&cap)), Verdict::Person { .. }));
    }
}
