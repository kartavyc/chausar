use super::Money;
use regex::Regex;
use std::sync::LazyLock;

// These sentences have one unqualified price slot. Keep the existing English forms alongside the
// English and Hindi wording offered by Terms. Never look for a matching substring in prose.
const FRAMES: &[(&str, &str)] = &[
    ("the service costs ", "."),
    ("the service fee is ", "."),
    ("the fee is ", "."),
    ("our fee is ", "."),
    ("it costs ", "."),
    ("our help costs ", "."),
    ("our help costs ", " once."),
    ("our help costs ", " once, for as long as you look."),
    ("सेवा का शुल्क ", " है।"),
    ("सेवा का शुल्क ", " है."),
    ("हमारी सेवा का शुल्क ", " है।"),
    ("हमारी सेवा का शुल्क ", " है."),
];

static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A(?:[0-9]+|[0-9]{1,3}(?:,[0-9]{3})+|[0-9]{1,2}(?:,[0-9]{2})+,[0-9]{3})(?:\.[0-9]+)?\z")
        .expect("price amount pattern")
});

impl Money {
    /// Whether a supported fee sentence states exactly this amount and currency.
    pub fn matches_price_sentence(&self, sentence: &str) -> bool {
        let sentence = sentence.trim().to_ascii_lowercase();
        let code = self.currency.to_ascii_lowercase();
        let (prefixes, suffixes): (&[&str], &[&str]) = match self.currency.as_str() {
            "INR" => (&["₹", "rs.", "rs "], &[" rupees", " rupee", " रुपये", " रुपए", " रुपया"]),
            "GBP" => (&["£"], &[" pounds", " pound"]),
            "USD" => (&["us$", "$"], &[" us dollars", " us dollar"]),
            "EUR" => (&["€"], &[" euros", " euro"]),
            _ => (&[], &[]),
        };
        let code_prefix = format!("{code} ");
        let code_suffix = format!(" {code}");
        FRAMES.iter().any(|&(start, end)| {
            let Some(slot) = sentence.strip_prefix(start).and_then(|s| s.strip_suffix(end)) else {
                return false;
            };
            let Some(number) = prefixes
                .iter()
                .copied()
                .chain([code_prefix.as_str()])
                .find_map(|mark| slot.strip_prefix(mark))
                .or_else(|| {
                    suffixes
                        .iter()
                        .copied()
                        .chain([code_suffix.as_str()])
                        .find_map(|mark| slot.strip_suffix(mark))
                })
            else {
                return false;
            };
            let number: String = number
                .trim()
                .chars()
                .map(|c| match c {
                    '०'..='९' => (b'0' + (c as u32 - '०' as u32) as u8) as char,
                    _ => c,
                })
                .collect();
            NUMBER.is_match(&number) && Money::parse(&number, &self.currency).is_ok_and(|m| m == *self)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fee_sentence_matches_the_whole_wording_and_exact_currency() {
        let fee = Money::new(300_000, "INR").unwrap();
        for words in [
            "It costs ₹3,000.",
            "Our help costs 3,000 rupees once.",
            "Our help costs 3,000 rupees once, for as long as you look.",
            "The service costs Rs. 3000.00.",
            "हमारी सेवा का शुल्क ३,००० रुपये है।",
            "सेवा का शुल्क ₹3000 है।",
        ] {
            assert!(fee.matches_price_sentence(words), "{words}");
        }
        for words in [
            "The service costs ₹2,500.",
            "The service costs ₹3,000.50.",
            "The service costs 3000.",
            "The service costs $3,000.",
            "The service costs ₹3,000 (normally ₹2,500).",
            "The service costs ₹3,000. Pay only twenty-five hundred rupees.",
            "The service costs minus ₹3,000.",
            "सेवा का शुल्क ₹3,000 के बजाय ₹2,500 है।",
        ] {
            assert!(!fee.matches_price_sentence(words), "{words}");
        }
        assert!(Money::new(10_000, "GBP").unwrap().matches_price_sentence("It costs 100 pounds."));
        assert!(Money::new(12_345_650, "INR").unwrap().matches_price_sentence("सेवा का शुल्क ₹१,२३,४५६.५० है।"));
    }
}
