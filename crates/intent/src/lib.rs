//! What a control's own words say pressing it would do, in the main Indian and European
//! languages. Words only ever raise an effect, to `Send`, `Publish` or `Spend`; whether something
//! is harmless is decided from its structure by the caller, never from its words. The words are
//! there so the owner is told why they are asked.

use chausar_kernel::Effect;

/// Paying, in the main Indian and European languages.
pub const SPEND: &[&str] = &[
    "buy",
    "pay",
    "purchase",
    "checkout",
    "check out",
    "place order",
    "order now",
    "place your order",
    "complete order",
    "subscribe",
    "donate",
    "book now",
    "confirm and pay",
    "confirm payment",
    "upgrade",
    "add funds",
    "top up",
    "recharge",
    "start trial",
    "start free trial",
    "rent",
    "bid",
    "transfer",
    "send money",
    "₹",
    "rs.",
    "inr",
    "€",
    "£",
    "$",
    // Hindi, Marathi, Nepali
    "भुगतान",
    "भुगतान करें",
    "खरीदें",
    "ख़रीदें",
    "अभी खरीदें",
    "ऑर्डर करें",
    "पे करें",
    "पैसे भेजें",
    "रिचार्ज",
    "खरेदी करा",
    "पैसे भरा",
    "पैसे द्या",
    // Bengali, Gujarati, Punjabi, Odia
    "কিনুন",
    "পেমেন্ট",
    "অর্থপ্রদান",
    "ખરીદો",
    "ચૂકવણી",
    "ચૂકવો",
    "ਖਰੀਦੋ",
    "ਭੁਗਤਾਨ",
    "କିଣନ୍ତୁ",
    "ପେମେଣ୍ଟ",
    // Tamil, Telugu, Kannada, Malayalam
    "வாங்கு",
    "வாங்க",
    "பணம் செலுத்து",
    "செலுத்து",
    "కొనండి",
    "చెల్లించు",
    "చెల్లింపు",
    "ಖರೀದಿಸಿ",
    "ಪಾವತಿ",
    "ಪಾವತಿಸಿ",
    "വാങ്ങുക",
    "പണമടയ്ക്കുക",
    "പണം അടയ്ക്കുക",
    // Urdu
    "خریدیں",
    "ادائیگی",
    "ادا کریں",
    // Spanish, Portuguese
    "comprar",
    "pagar",
    "compra",
    "realizar pedido",
    "finalizar compra",
    "suscribirse",
    "assinar",
    "doar",
    "donar",
    // German, Dutch
    "kaufen",
    "jetzt kaufen",
    "bezahlen",
    "zahlen",
    "kostenpflichtig bestellen",
    "zur kasse",
    "kopen",
    "betalen",
    "afrekenen",
    // French, Italian
    "acheter",
    "payer",
    "commander",
    "valider la commande",
    "s'abonner",
    "acquista",
    "paga",
    "pagare",
    "procedi all'acquisto",
    "abbonati",
    // Polish, Russian, Turkish, Swedish
    "kup",
    "zapłać",
    "купить",
    "оплатить",
    "satın al",
    "öde",
    "köp",
    "betala",
];
pub const PUBLISH: &[&str] = &[
    "publish",
    "post",
    "tweet",
    "share",
    "go live",
    "make public",
    "deploy",
    "release",
    "list item",
    "upload video",
    "प्रकाशित",
    "प्रकाशित करें",
    "पोस्ट करें",
    "पोस्ट",
    "शेयर",
    "शेयर करें",
    "साझा करें",
    "প্রকাশ",
    "শেয়ার",
    "પ્રકાશિત",
    "શેર",
    "ਪ੍ਰਕਾਸ਼ਿਤ",
    "ਸਾਂਝਾ",
    "வெளியிடு",
    "பகிர்",
    "ప్రచురించు",
    "షేర్",
    "ಪ್ರಕಟಿಸು",
    "ಹಂಚಿಕೊಳ್ಳಿ",
    "പ്രസിദ്ധീകരിക്കുക",
    "പങ്കിടുക",
    "شائع کریں",
    "publicar",
    "compartir",
    "compartilhar",
    "veröffentlichen",
    "teilen",
    "posten",
    "publiceren",
    "delen",
    "publier",
    "partager",
    "pubblica",
    "pubblicare",
    "condividi",
    "opublikuj",
    "udostępnij",
    "опубликовать",
    "поделиться",
    "yayınla",
    "paylaş",
    "publicera",
    "dela",
];
pub const SEND: &[&str] = &[
    "add to cart",
    "send",
    "reply",
    "submit",
    "apply",
    "sign up",
    "signup",
    "register",
    "create account",
    "confirm",
    "comment",
    "invite",
    "request",
    "enquire",
    "inquire",
    "rsvp",
    "schedule",
    "book",
    "save",
    "update",
    "delete",
    "remove",
    "cancel",
    "unsubscribe",
    "accept",
    "agree",
    "approve",
    "decline",
    "follow",
    "connect",
    "join",
    "vote",
    "rate",
    "review",
    "log in",
    "login",
    "sign in",
    "signin",
    "continue",
    "next",
    "done",
    "finish",
    "ok",
    "yes",
    "भेजें",
    "भेजो",
    "भेजिए",
    "जमा करें",
    "सबमिट",
    "पुष्टि",
    "पुष्टि करें",
    "जवाब दें",
    "उत्तर दें",
    "हटाएं",
    "हटाएँ",
    "रद्द करें",
    "सहेजें",
    "आवेदन करें",
    "पाठवा",
    "জমা দিন",
    "পাঠান",
    "মোকলો",
    "મોકલો",
    "સબમિટ",
    "ਭੇਜੋ",
    "ਜਮ੍ਹਾਂ ਕਰੋ",
    "அனுப்பு",
    "சமர்ப்பி",
    "పంపు",
    "పంపండి",
    "సమర్పించు",
    "ಕಳುಹಿಸು",
    "ಕಳುಹಿಸಿ",
    "ಸಲ್ಲಿಸು",
    "അയയ്ക്കുക",
    "സമർപ്പിക്കുക",
    "بھیجیں",
    "جمع کریں",
    "enviar",
    "responder",
    "confirmar",
    "eliminar",
    "borrar",
    "guardar",
    "aceptar",
    "solicitar",
    "inscribirse",
    "senden",
    "absenden",
    "antworten",
    "bestätigen",
    "löschen",
    "speichern",
    "bewerben",
    "abschicken",
    "envoyer",
    "répondre",
    "confirmer",
    "supprimer",
    "enregistrer",
    "valider",
    "postuler",
    "invia",
    "inviare",
    "rispondi",
    "conferma",
    "elimina",
    "salva",
    "verzenden",
    "versturen",
    "beantwoorden",
    "bevestigen",
    "verwijderen",
    "opslaan",
    "wyślij",
    "potwierdź",
    "usuń",
    "отправить",
    "подтвердить",
    "удалить",
    "gönder",
    "onayla",
    "sil",
    "skicka",
    "bekräfta",
];
/// Words that make a link more than a way to another page.
pub const LINK_ACTIONS: &[&str] = &[
    "delete",
    "remove",
    "unsubscribe",
    "confirm",
    "approve",
    "accept",
    "decline",
    "cancel",
    "verify",
    "activate",
    "deactivate",
    "send",
    "submit",
    "vote",
    "follow",
    "join",
    "invite",
    "हटाएं",
    "पुष्टि",
    "भेजें",
    "eliminar",
    "confirmar",
    "enviar",
    "löschen",
    "bestätigen",
    "senden",
    "supprimer",
    "confirmer",
    "envoyer",
    "elimina",
    "conferma",
    "invia",
];

/// Separators between words: spaces and punctuation, but never the marks that are part of a letter
/// in Indian scripts.
fn is_separator(c: char) -> bool {
    c.is_whitespace()
        || (c.is_ascii_punctuation() && !matches!(c, '.' | '$' | '\''))
        || matches!(
            c,
            '।' | '॥'
                | '¡'
                | '¿'
                | '«'
                | '»'
                | '“'
                | '”'
                | '‘'
                | '’'
                | '…'
                | '·'
                | '–'
                | '—'
                | '•'
                | '|'
        )
}

pub fn has(text: &str, words: &[&str]) -> Option<String> {
    let t: String = text.to_lowercase().chars().map(|c| if is_separator(c) { ' ' } else { c }).collect();
    let t = format!(" {} ", t.split_whitespace().collect::<Vec<_>>().join(" "));
    words
        .iter()
        .find(|w| {
            let sym = w.chars().count() == 1 && !w.chars().all(char::is_alphanumeric);
            if sym {
                t.contains(*w)
            } else {
                t.contains(&format!(" {w} "))
                    || (w.ends_with('.') && t.contains(&format!(" {w}")))
                    // A word followed by an amount, such as "pay ₹499" or "Pay$5".
                    || t.contains(&format!(" {w}₹"))
            }
        })
        .map(|w| w.to_string())
}

/// What the words on a control say it does, if anything more than browsing.
pub fn words(label: &str, link: bool) -> Option<(Effect, String)> {
    let label = label.trim();
    if let Some(w) = has(label, SPEND) {
        return Some((Effect::Spend, format!("\"{label}\" looks like paying (\"{w}\").")));
    }
    if let Some(w) = has(label, PUBLISH) {
        return Some((Effect::Publish, format!("\"{label}\" looks like publishing (\"{w}\").")));
    }
    let list = if link { LINK_ACTIONS } else { SEND };
    has(label, list).map(|w| (Effect::Send, format!("\"{label}\" looks like sending something (\"{w}\").")))
}

/// Whether a key or combination (`Enter`, `Return`, `Control+Enter`, a line break) is Enter.
pub fn is_enter(key: &str) -> bool {
    let last = if key.len() > 1 { key.rsplit('+').next().unwrap_or(key) } else { key };
    matches!(last.to_lowercase().as_str(), "enter" | "return" | "numpadenter" | "\r" | "\n" | "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_raise_in_many_languages() {
        for (t, want) in [
            ("Place order", Effect::Spend),
            ("Pay ₹499", Effect::Spend),
            ("भुगतान करें", Effect::Spend),
            ("Jetzt kaufen", Effect::Spend),
            ("প্রকাশ", Effect::Publish),
            ("Enviar", Effect::Send),
            ("भेजें", Effect::Send),
        ] {
            assert_eq!(words(t, false).map(|w| w.0), Some(want), "{t}");
        }
        assert_eq!(words("Pricing", false), None);
        assert!(is_enter("Control+Enter") && is_enter("\n") && !is_enter("e"));
    }
}
