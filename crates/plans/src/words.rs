//! Reading words and numbers in what people, documents and models write. Whether a quote is really
//! there, and whether a number is, is decided here and nowhere else.

use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

/// Thousandths, so that "2.5 hours" and "1.25 lakh" compare exactly.
pub type Num = i128;
const ONE: Num = 1000;

/// One way of writing: small letters, straight quotes, plain dashes, single spaces.
pub fn flat(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfkc().flat_map(char::to_lowercase) {
        let c = match c {
            '\u{2018}' | '\u{2019}' | '\u{201b}' | '`' => '\'',
            '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{ab}' | '\u{bb}' => '"',
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            '\u{200b}'..='\u{200f}' | '\u{feff}' | '\u{ad}' => continue,
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if c == ' ' && out.ends_with(' ') {
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// Where a quote stands in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// In the flattened text, by character.
    pub from: u32,
    pub to: u32,
    /// The page or slide it is on, when the reader marked them.
    pub page: Option<u32>,
}

static PAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"--- (?:page|slide) (\d{1,5}) ---").expect("page mark"));

/// The quote as whole words in the text, or nothing. Two letters are not a quote.
pub fn find(text: &str, quote: &str) -> Option<Place> {
    let (text, quote) = (flat(text), flat(quote));
    let quote = quote.trim_matches(['"', '\'', '.', ',', ';', ' ']);
    if quote.chars().filter(|c| c.is_alphanumeric()).count() < 3 {
        return None;
    }
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let at = text.match_indices(quote).map(|(i, _)| i).find(|i| {
        let (before, after) = (&text[..*i], &text[i + quote.len()..]);
        !(word(before.chars().next_back()) && word(quote.chars().next())
            || word(after.chars().next()) && word(quote.chars().next_back()))
    })?;
    let page = PAGE.captures_iter(&text[..at]).last().and_then(|c| c[1].parse().ok());
    let from = text[..at].chars().count() as u32;
    Some(Place { from, to: from + quote.chars().count() as u32, page })
}

const SMALL: &[(&str, i128)] = &[
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
    ("ten", 10),
    ("eleven", 11),
    ("twelve", 12),
    ("thirteen", 13),
    ("fourteen", 14),
    ("fifteen", 15),
    ("sixteen", 16),
    ("seventeen", 17),
    ("eighteen", 18),
    ("nineteen", 19),
    ("twenty", 20),
    ("thirty", 30),
    ("forty", 40),
    ("fifty", 50),
    ("sixty", 60),
    ("seventy", 70),
    ("eighty", 80),
    ("ninety", 90),
    ("hundred", 100),
    ("thousand", 1000),
    ("एक", 1),
    ("दो", 2),
    ("तीन", 3),
    ("चार", 4),
    ("पांच", 5),
    ("पाँच", 5),
    ("छह", 6),
    ("सात", 7),
    ("आठ", 8),
    ("नौ", 9),
    ("दस", 10),
    ("पंद्रह", 15),
    ("बीस", 20),
    ("तीस", 30),
    ("चालीस", 40),
    ("पचास", 50),
];
fn times(unit: &str) -> i128 {
    match unit {
        "k" | "thousand" | "हज़ार" | "हजार" => 1_000,
        "lakh" | "lakhs" | "lac" | "lacs" | "l" | "लाख" => 100_000,
        "million" | "mn" | "m" => 1_000_000,
        "crore" | "crores" | "cr" | "करोड़" => 10_000_000,
        "billion" | "bn" => 1_000_000_000,
        _ => 1,
    }
}

/// A number as it is written, with its thousands marks and what multiplies it.
const NUMBER: &str = r"(\d[\d,]*(?:\.\d+)?)(?:\s?(k|thousand|lakhs?|lacs?|million|mn|crores?|cr|billion|bn|हज़ार|हजार|लाख|करोड़)\b)?";
static ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(NUMBER).expect("number"));

fn digits(s: &str) -> Option<Num> {
    let s = s.replace(',', "");
    let (whole, part) = s.split_once('.').unwrap_or((&s, ""));
    let part: String = format!("{part:0<3}").chars().take(3).collect();
    let whole: Num = whole.parse().ok().filter(|n: &Num| *n < 1_000_000_000_000_000)?;
    Some(whole * ONE + part.parse::<Num>().ok()?)
}
/// Devanagari digits as the others, so that one pattern reads both.
fn western(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '०'..='९' => char::from(b'0' + (c as u32 - '०' as u32) as u8),
            c => c,
        })
        .collect()
}

/// Every number in a text, the small ones written as words too.
pub fn numbers(text: &str) -> BTreeSet<Num> {
    let text = western(&flat(text));
    let mut out = BTreeSet::new();
    for c in ANY.captures_iter(&text) {
        let Some(n) = digits(&c[1]) else { continue };
        out.insert(n);
        if let Some(u) = c.get(2) {
            out.insert(n * times(u.as_str()));
        }
    }
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric() && !is_mark(c)).collect();
    let small = |w: &str| SMALL.iter().find(|(s, _)| *s == w).map(|(_, n)| *n);
    for (i, w) in words.iter().enumerate() {
        let Some(n) = small(w) else { continue };
        out.insert(n * ONE);
        // "twenty five", "five hundred", "forty thousand"
        if let Some(next) = words.get(i + 1) {
            match (n, small(next), times(next)) {
                (20..=90, Some(m @ 1..=9), _) => _ = out.insert((n + m) * ONE),
                (1..=99, Some(m @ (100 | 1000)), _) => _ = out.insert(n * m * ONE),
                (_, _, t) if t > 1 => _ = out.insert(n * t * ONE),
                _ => {}
            }
        }
    }
    out
}
/// The numbers a quote gives, and the years between two years in it: "2014 to 2023" says nine.
pub fn said_numbers(quote: &str) -> BTreeSet<Num> {
    let mut all = numbers(quote);
    let years: Vec<Num> = all.iter().copied().filter(|n| (1950 * ONE..=2100 * ONE).contains(n)).collect();
    for a in &years {
        all.extend(years.iter().filter(|b| *b > a).map(|b| b - a));
    }
    all
}
/// Hours a week, when a quote gives them for each day and says nothing else: "two hours a day" is
/// fourteen. "Two hours a day on weekdays" needs a person to say how many that makes.
pub fn daily(quote: &str) -> Option<Num> {
    let text = format!(" {} ", flat(quote));
    let a_day = [
        "a day",
        "per day",
        "every day",
        "each day",
        "daily",
        "दिन में",
        " रोज ",
        " रोज़ ",
        "हर दिन",
        "प्रतिदिन",
    ];
    let not_all = ["weekday", "weekend", "working day", "except", "सप्ताहांत", "छोड़"];
    if !a_day.iter().any(|w| text.contains(w)) || not_all.iter().any(|w| text.contains(w)) {
        return None;
    }
    let all = numbers(quote);
    (all.len() == 1).then(|| all.into_iter().next().map(|n| n * 7)).flatten()
}
/// Vowel signs and the like belong to the word they stand in.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{900}'..='\u{903}' | '\u{93a}'..='\u{94f}' | '\u{951}'..='\u{957}' | '\u{962}'..='\u{963}')
}

static MONEY: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let sign = r"(?:₹|\brs\.?|\binr\b|\busd\b|\beur\b|\bgbp\b|\$|€|£)";
    let name = r"(?:rupees?\b|rs\b|inr\b|dollars?\b|euros?\b|pounds?\b|per ?cent\b|percent\b|%|रुपये|रुपए|रुपया|प्रतिशत|फ़ीसदी|फीसदी)";
    let big = r"(?:lakhs?|lacs?|million|crores?|billion|लाख|करोड़)";
    let to = r"(?:\s?(?:-|to|से)\s?";
    [
        format!(r"{sign}\s?{NUMBER}{to}(?:{sign}\s?)?{NUMBER})?"),
        format!(r"{NUMBER}{to}{NUMBER})?\s?{name}"),
        format!(r"(\d[\d,]*(?:\.\d+)?)\s?({big})\b"),
    ]
    .iter()
    .map(|p| Regex::new(p).expect("amount"))
    .collect()
});

/// Amounts of money and shares in a sentence: what must be real when it is written. Each with the
/// words it was written in. "20 clinics" and "3 weeks" are not among them.
pub fn amounts(text: &str) -> Vec<(String, Num)> {
    let text = western(&flat(text));
    let mut out: Vec<(String, Num)> = vec![];
    for r in MONEY.iter() {
        for c in r.captures_iter(&text) {
            let group = |i| c.get(i).map(|m| m.as_str());
            let units = [group(2), group(4)];
            for (i, unit) in [(1, units[0].or(units[1])), (3, units[1])] {
                let Some(n) = group(i).and_then(digits) else { continue };
                let n = n * unit.map_or(1, times);
                if !out.iter().any(|(_, x)| *x == n) {
                    out.push((c[0].trim().to_string(), n));
                }
            }
        }
    }
    out
}
/// A whole number as `numbers` writes it.
pub fn whole(n: i64) -> Num {
    n as Num * ONE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_is_found_however_it_is_typed_and_only_as_whole_words() {
        let cv = "--- Page 1 ---\nAsha  Verma\n--- Page 2 ---\nTaught physics for “nine years” at a school";
        assert_eq!(find(cv, "taught physics for \"nine years\"").expect("there").page, Some(2));
        assert_eq!(find(cv, "Asha Verma").expect("there").page, Some(1));
        assert!(find(cv, "physic").is_none(), "half a word is not a quote");
        assert!(find(cv, "taught chemistry").is_none());
        assert!(find(cv, "at").is_none(), "two letters stand in every text");
        assert!(find(cv, "").is_none());
    }
    #[test]
    fn numbers_are_read_as_people_write_them() {
        let has = |t: &str, n: i64| assert!(numbers(t).contains(&whole(n)), "{t} has {n}: {:?}", numbers(t));
        has("about 40,000 a month", 40_000);
        has("40k", 40_000);
        has("1.5 lakh", 150_000);
        has("ten hours", 10);
        has("twenty five hours", 25);
        has("two evenings", 2);
        has("दस घंटे", 10);
        has("₹२५,०००", 25_000);
        has("forty thousand", 40_000);
        assert!(!numbers("physics").contains(&whole(1)));
    }
    #[test]
    fn hours_for_each_day_make_a_week() {
        for q in ["I can spend two hours a day", "2 hours daily", "दिन में दो घंटे"] {
            assert_eq!(daily(q), Some(whole(14)), "{q}");
        }
        for q in ["two hours", "two hours a day on weekdays", "two or three hours a day", "a day off"] {
            assert_eq!(daily(q), None, "{q}");
        }
    }
    #[test]
    fn amounts_are_the_figures_that_need_a_source() {
        let found = |t: &str| amounts(t).into_iter().map(|(_, n)| n / ONE).collect::<Vec<_>>();
        assert_eq!(found("They lose ₹12,000 every month"), [12_000]);
        assert_eq!(found("a ₹40,000 crore market"), [400_000_000_000]);
        assert_eq!(found("₹500-800 for each"), [500, 800]);
        assert_eq!(found("35% of shops"), [35]);
        assert_eq!(found("2 lakh shops"), [200_000]);
        assert_eq!(found("5000 rupees"), [5000]);
        assert_eq!(found("20 clinics in 3 weeks, 2 hours each"), [0i128; 0]);
        assert_eq!(found("30 प्रतिशत"), [30]);
    }
}
