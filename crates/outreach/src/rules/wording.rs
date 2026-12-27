//! Wording that should not go out as it is: blanks nobody filled in, promises, and claims with
//! numbers nobody can point to.

use super::Finding;
use regex::Regex;
use std::sync::LazyLock;

macro_rules! re {
    ($name:ident, $p:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($p).expect("built-in pattern"));
    };
}

re!(
    BLANK,
    r"(?x)
    \{\{[^}\n]{0,60}\}\} | \{%[^%\n]{0,80}%\} | \$\{[^}\n]{1,60}\} | \{[A-Za-z][A-Za-z0-9_.\ ]{0,40}\}
    | <<[^>\n]{1,40}>> | \*\|[A-Z_:]{2,40}\|\* | %[A-Z][A-Z_]{2,30}%
    | (?i:\[(?:your|my|their|his|her|the|insert|add|enter|recipient|customer|client|first|last|full|contact|hiring)\b[^\]\n]{0,40}\])
    | (?i:\[(?:name|company|firm|date|time|title|role|position|city|location|address|link|url|phone|email|price|amount|number|product|service|topic|signature|x{1,5})\])
    | (?i:<(?:your|insert|recipient|customer|client|first|last|full|company)[\ _-][^>\n]{0,30}>) | (?i:<(?:name|firstname|company|date|link)>)
    | (?i:\blorem\ ipsum\b) | \bTODO\b | \bFIXME\b | \bTKTK\b
    | \[forgotten\]" // Where someone stood who asked to be forgotten.
);
re!(XXX, r"\bX{4,}\b");
re!(
    GREETING,
    r"(?im)^\s*(?:hi|hello|dear|hey|good (?:morning|afternoon|evening)|namaste)\s+(undefined|null|none|nan|n/a|\[object object\]|firstname|first name|,|!)(?:\s|,|!|$)"
);
re!(
    PROMISE,
    r"(?ix)
    \bguarant(?:ee[sd]?|eeing|y)\b | \brisk[-\ ]free\b | \b(?:zero|no)\ risk\b | \b(?:i|we)(?:'ll)?\ (?:can\ )?promise\b | \bpromise\ (?:you|that|to)\b
    | \b100\ ?%\ (?:safe|secure|success|satisfaction|certain|sure|refund|money)\b | \bmoney[-\ ]back\b | \bfull\ refund\b
    | \bwill\ (?:definitely|certainly|never\ fail)\b | \bassured\ (?:results?|returns?|profits?|placement|job|income)\b
    | \b(?:certain|sure)\ to\ (?:win|profit|succeed|get\ hired)\b | \bpermanent\ (?:cure|solution)\b | \bcan(?:no|')t\ lose\b
    | गारंटी | \bgarant(?:ie|iert|ieren|ía|ías|izado|izamos|izada|ito|iamo|imos|ia)\b"
);
re!(
    NOUN_GUARANTEE,
    r"(?i)(?:\b(?:bank|rent|loan|personal|performance|parent company|government|letter of|deposit)\s+)$"
);
re!(PROMISE_NOUN, r"(?i)^\s*(?:letter|form|scheme|certificate|fund|period (?:has|had) (?:ended|expired))\b");
re!(
    NEGATED,
    r"(?i)(?:\b(?:no|not|never|without|cannot|neither|nor|nobody|nothing|don'?t|doesn'?t|can'?t|won'?t|wouldn'?t|couldn'?t|isn'?t|aren'?t|didn'?t|avoid|unable to|stop short of|any)\b[^.!?\n]{0,30})$"
);
re!(
    CLAIM,
    r"(?ix)
    (?: [$€£₹¥] | \b(?:usd|eur|gbp|inr|aed|rs\.?|cad|aud|sgd)\b ) \s? \d[\d,.]* (?:\s?(?:k|m|bn|million|billion|lakh|crore|thousand)\b)?
    | \b(?:pay|paying|costs?|price|priced\ at|fee|deposit|charge|total|discount)\ (?:of\ |is\ |us\ |you\ |only\ )?(?:\d{1,3}(?:,\d{2,3})+|\d{3,})(?:\.\d+)?\b
    | \b\d[\d,.]*\s?(?:%|percent\b|per\ cent\b)
    | \b\d+(?:\.\d+)?\s?(?:x|times)\ (?:faster|more|higher|cheaper|better|growth|return|increase|the)\b
    | \b\d[\d,]*\+?\ (?:happy\ )?(?:customers|clients|users|companies|businesses|projects|reviews|downloads|employees|installations|patients|members)\b
    | \b\d{1,2}\+?\ years'?\ (?:of\ )?(?:experience|in\ business|in\ the)\b"
);

fn tail(t: &str, at: usize) -> &str {
    let mut from = at.saturating_sub(60);
    while !t.is_char_boundary(from) {
        from += 1;
    }
    &t[from..at]
}

pub fn find(t: &str, out: &mut Vec<Finding>) {
    for m in BLANK.find_iter(t) {
        out.push(Finding::new("placeholder", m.range(), m.as_str()));
    }
    for m in XXX.find_iter(t) {
        // "XXXX XXXX 1234" is a masked number, not a blank.
        let next = t[m.end()..].trim_start_matches([' ', '-', 'X']);
        if !next.starts_with(|c: char| c.is_ascii_digit()) {
            out.push(Finding::new("placeholder", m.range(), m.as_str()));
        }
    }
    for c in GREETING.captures_iter(t) {
        let m = c.get(0).expect("match");
        out.push(Finding::new("placeholder", m.range(), m.as_str().trim()));
    }
    for m in PROMISE.find_iter(t) {
        let before = tail(t, m.start());
        if NEGATED.is_match(before) || NOUN_GUARANTEE.is_match(before) || PROMISE_NOUN.is_match(&t[m.end()..])
        {
            continue;
        }
        out.push(Finding::new("promise", m.range(), m.as_str()));
    }
}

fn number_in(s: &str) -> String {
    let n: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    n.trim_matches('.').to_string()
}
/// Prices, percentages and "500 customers" that none of the given facts mention.
pub fn unproven(t: &str, facts: &[String]) -> Vec<Finding> {
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\d[\d,]*(?:\.\d+)?").expect("built-in pattern"));
    let known: Vec<String> = facts
        .iter()
        .flat_map(|f| NUMBER.find_iter(f).map(|m| number_in(m.as_str())).collect::<Vec<_>>())
        .collect();
    CLAIM
        .find_iter(t)
        .filter(|m| !known.contains(&number_in(m.as_str())))
        .map(|m| Finding::new("unproven_number", m.range(), m.as_str().trim()))
        .collect()
}
