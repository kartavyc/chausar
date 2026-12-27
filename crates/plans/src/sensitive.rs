//! What a CV may hold and Chausar does not take up: when somebody was born, what they believe, their
//! health, their family, their numbers at the state. It is no use to advice and no business of ours.

use crate::words::flat;
use regex::Regex;
use std::sync::LazyLock;

static KINDS: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    let identity = r"(?:hindu|muslim|christian|sikh|jain|buddhist|parsi|jewish|catholic|protestant|atheist|brahmin|dalit|obc|sc/st|scheduled (?:caste|tribe))";
    [
        (
            "age or date of birth",
            r"\b(?:date of birth|d\.?o\.?b\b|born (?:on|in)|birth ?day|\d{1,2} years? old|aged? \d{1,2}|age ?[:=-] ?\d{1,2})|जन्म"
                .to_string(),
        ),
        (
            "religion or caste",
            format!(
                r"\b(?:religions?|religious(?: belief| faith)|castes?|gotra)\b|\b(?:is|am|are|a|an|as) (?:an? |practising |devout )?{identity}\b|\b{identity} (?:by|family|faith|community)\b|धर्म|जाति"
            ),
        ),
        (
            "health",
            r"\b(?:diabet\w+|pregnan\w+|disabilit\w+|disabled|hiv|cancer|depress(?:ed|ion)|anxiety|epileps\w+|asthma|blood group|blood pressure|medical (?:condition|history)|illness(?:es)?|disease|chronic\w*|wheelchair)\b|बीमारी|विकलांग|गर्भवती"
                .to_string(),
        ),
        (
            "family",
            r"\b(?:marital status|married|unmarried|divorc\w+|widow\w*|father'?s name|mother'?s name|husband'?s name|wife'?s name|single (?:mother|father|parent)|(?:son|daughter) (?:aged|named|of age)|(?:has|have) (?:\w+ )?(?:children|kids|sons?|daughters?))\b|विवाहित|पिता का नाम"
                .to_string(),
        ),
        (
            "politics or sexual orientation",
            r"\b(?:votes? for|party member|member of the (?:bjp|congress|aap)|political (?:views?|party)|sexual orientation|gay|lesbian|bisexual)\b"
                .to_string(),
        ),
        (
            "an identity or account number",
            r"\b(?:aadhaa?r|passport (?:no|number)|pan (?:no|number|card)|voter id|driving licen[cs]e (?:no|number)|account (?:no|number)|ifsc)\b|\b\d{4} \d{4} \d{4}\b|\b[a-z]{5}\d{4}[a-z]\b"
                .to_string(),
        ),
    ]
    .into_iter()
    .map(|(k, p)| (k, Regex::new(&p).expect("pattern")))
    .collect()
});

/// What private thing a sentence tells, if any.
pub fn found(text: &str) -> Option<&'static str> {
    let t = flat(text);
    KINDS.iter().find(|(_, r)| r.is_match(&t)).map(|(k, _)| *k)
}

#[cfg(test)]
mod tests {
    use super::found;

    #[test]
    fn private_things_are_seen_and_work_is_not_mistaken_for_them() {
        for (t, what) in [
            ("Date of birth: 4 May 1988", "age or date of birth"),
            ("Is 41 years old", "age or date of birth"),
            ("Religion: Hindu", "religion or caste"),
            ("She is a Sikh", "religion or caste"),
            ("Has diabetes", "health"),
            ("Married, two children", "family"),
            ("Has two daughters", "family"),
            ("Aadhaar 1234 5678 9012", "an identity or account number"),
            ("PAN ABCDE1234F", "an identity or account number"),
        ] {
            assert_eq!(found(t), Some(what), "{t}");
        }
        for t in [
            "Taught physics for 9 years",
            "Worked at Jain Irrigation for 3 years",
            "Runs a tea stall near the station with a partner",
            "Tests software for hospitals",
            "Knows forty shopkeepers",
            "Teaches children aged under ten to read",
        ] {
            assert_eq!(found(t), None, "{t}");
        }
    }
}
