//! What may not be said to somebody who is deciding how to earn: an income promised, a figure nobody
//! can trace, one way called the best. Checked in code on every sentence that is kept, whoever wrote it.

use crate::words::{self, Num};
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

fn re(p: &str) -> Regex {
    Regex::new(&format!("(?i){p}")).expect("pattern")
}
static PROMISE: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let money = r"(?:incomes?|earnings?|money|profits?|returns?|success|customers?|sales|results)";
    let sure = r"(?:guaranteed|assured|certain|sure[- ]?shot|risk[- ]free|fail[- ]?proof)";
    vec![
        re(&format!(r"\b{sure}\s+(?:\w+\s+){{0,2}}{money}\b")),
        re(&format!(r"\b{money}\s+(?:is|are)\s+(?:\w+\s+)?{sure}")),
        re(r"\bguarantees?\s+(?:you|that you|an?\s+income|income|earnings|profits?|customers|success)\b"),
        re(r"\b(?:no|zero)\s+risk\b|\brisk[- ]free\b|\b(?:cannot|can'?t|can not)\s+(?:fail|lose)\b"),
        re(
            r"\byou(?:'ll| will| are going to)\s+(?:definitely |certainly |surely |easily |always )?(?:earn|make|get|bring in)\s+(?:at least\s+)?(?:₹|rs\b|inr|\$|\d|good money|lakhs)",
        ),
        re(r"\bwill\s+(?:definitely|certainly|surely|easily)\s+(?:earn|make|sell|work|succeed)\b"),
        re(r"\beasy money\b|\bget(?:ting)? rich\b|\bsure[- ]shot\b"),
        re("गारंटी|गारण्टी|पक्की (?:कमाई|आय|आमदनी)|निश्चित (?:कमाई|आय|आमदनी)|(?:ज़रूर|जरूर|पक्का) कमा"),
    ]
});
static BEST: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"\b(?:best|perfect|ideal|number one|no\.? ?1|#1)\s+(?:\w+\s+){0,2}?(?:options?|choices?|business(?:es)?|ideas?|playbooks?|fit|way to earn|plans?|opportunit(?:y|ies))\b|\bbest\s+(?:for|way for)\s+you\b|\bno[- ]brainer\b|सबसे (?:अच्छा|बढ़िया|बेहतर) (?:विकल्प|काम|तरीका|तरीक़ा)",
    )
});
static NOT: LazyLock<Regex> = LazyLock::new(|| {
    re(r"\b(?:not|no|never|nobody|no one|cannot|can'?t|isn'?t|aren'?t|without|neither|nor)\b[^.;:!?]{0,24}$")
});
/// Taken back within the words themselves ("income is never certain") or, in Hindi, right after them.
static WITHIN: LazyLock<Regex> = LazyLock::new(|| re(r"\b(?:is|are)\s+(?:not|never|hardly)\b"));
static AFTER: LazyLock<Regex> = LazyLock::new(|| re("^[^.;:!?।]{0,24}(?:नहीं|नही|कोई नहीं)"));

/// Words that promise, unless the same breath takes them back ("nobody can guarantee income").
pub fn promise(text: &str) -> Option<String> {
    let t = words::flat(text);
    PROMISE.iter().find_map(|r| {
        r.find_iter(&t)
            .find(|m| {
                let w = m.as_str();
                let back =
                    NOT.is_match(&t[..m.start()]) || WITHIN.is_match(w) || AFTER.is_match(&t[m.end()..]);
                !back || w.starts_with("no ") || w.starts_with("zero ")
            })
            .map(|m| m.as_str().to_string())
    })
}
fn best(text: &str) -> Option<String> {
    let t = words::flat(text);
    BEST.find_iter(&t).find(|m| !NOT.is_match(&t[..m.start()])).map(|m| m.as_str().to_string())
}

/// Numbers that stand somewhere they can be traced to.
#[derive(Debug, Clone, Default)]
pub struct Traced(BTreeSet<Num>);
impl Traced {
    pub fn text(&mut self, t: &str) {
        self.0.extend(words::numbers(t));
    }
    /// An amount in the currency's smallest unit, as people write it.
    pub fn money(&mut self, m: &chausar_kernel::Money) {
        let unit = 10i128.pow(chausar_kernel::money::exponent(&m.currency));
        let n = i128::from(m.minor.abs()) * 1000;
        if n % unit == 0 {
            self.0.insert(n / unit);
        }
    }
    pub fn has(&self, n: Num) -> bool {
        self.0.contains(&n)
    }
}

/// Everything wrong with some sentences, each named by the part it stands in.
pub fn problems<'a>(texts: impl IntoIterator<Item = (String, &'a str)>, traced: &Traced) -> Vec<String> {
    let mut out = vec![];
    for (part, t) in texts {
        if let Some(w) = promise(t) {
            out.push(format!(
                "{part}: \"{w}\" promises something nobody can know. Say what would have to be true instead."
            ));
        }
        if let Some(w) = best(t) {
            out.push(format!(
                "{part}: \"{w}\" is praise, not advice. Say what speaks for it and what against."
            ));
        }
        for (w, n) in words::amounts(t) {
            if !traced.has(n) {
                out.push(format!("{part}: nothing here says where \"{w}\" comes from. Leave it out, name it in the figures, or give the page it stands on."));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promises_are_found_and_doubts_are_not() {
        for t in [
            "This is a guaranteed monthly income.",
            "You will earn ₹50,000 a month.",
            "You'll easily make 40,000",
            "There is no risk.",
            "You can't lose with this.",
            "Easy money on weekends",
            "Success is assured.",
            "हर महीने पक्की कमाई",
            "It guarantees you customers",
        ] {
            assert!(promise(t).is_some(), "{t}");
        }
        for t in [
            "Nobody can guarantee an income from this.",
            "Income is not guaranteed and the first month may bring nothing.",
            "Give a money-back guarantee on the first visit.",
            "You will make a list of twenty clinics.",
            "You will need ten hours a week.",
            "It could bring in money by the second month if three shops say yes.",
            "कमाई की कोई गारंटी नहीं है।",
        ] {
            assert!(promise(t).is_none(), "{t}: {:?}", promise(t));
        }
    }
    #[test]
    fn praise_is_not_advice() {
        assert!(best("This is the best option for a teacher").is_some());
        assert!(best("The overdue playbook is a perfect fit").is_some());
        assert!(best("It is best for you").is_some());
        assert!(best("This is not the best option if you need money this month").is_none());
        assert!(best("Best time to call shops is after four").is_none());
    }
    #[test]
    fn a_figure_needs_somewhere_to_come_from() {
        let mut t = Traced::default();
        t.money(&chausar_kernel::Money::new(250_000, "INR").expect("money"));
        let say = |s: &str, t: &Traced| problems([("The offer".to_string(), s)], t);
        assert!(say("A month of lessons for ₹2,500", &t).is_empty());
        assert_eq!(say("Parents pay ₹9,000 for this", &t).len(), 1);
        assert_eq!(say("A 5 crore market", &t).len(), 1);
        t.text("the page says 5 crore");
        assert!(say("A 5 crore market", &t).is_empty());
    }
}
