//! Wording that must not reach a candidate or an employer. These are rules, not opinions: a block
//! goes back to the author, a warning travels with the text.

use crate::terms::{self, Term};
use crate::text::{self, pat, squash};
use chausar_kernel::Result;
use chausar_kernel::rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Finding {
    /// Such as `promise`, `terms_not_set`, `personal_number`, `other_candidate`, `unconfirmed_number`.
    pub code: String,
    pub message: String,
    /// True means it cannot be used as it is.
    pub blocks: bool,
}
impl Finding {
    pub fn block(code: &str, message: impl Into<String>) -> Self {
        Finding { code: code.into(), message: message.into(), blocks: true }
    }
    pub fn warn(code: &str, message: impl Into<String>) -> Self {
        Finding { code: code.into(), message: message.into(), blocks: false }
    }
}

pat!(
    PROMISE,
    r"(?i)\bguarantee(?:d|s|ing)?\b|\bassur(?:e|ed|es)\b[^.\n]{0,30}\b(?:job|interview|offer|result|you|selection)|\b100\s?%|\bwill (?:definitely |surely |certainly )?(?:get|land|find|secure) (?:you|u) |\bwe(?:'ll| will) (?:find|land|get|secure) (?:you|u)\b|\byou will (?:definitely |surely )?(?:get|land|receive) (?:a |an |the )?(?:job|offer|interview)|\b(?:job|offer|interview)s? (?:in|within) \d+ (?:day|week|month)s?\b|\b(?:गारंटी|गारन्टी|गारंटीशुदा|पक्की नौकरी|नौकरी पक्की|नौकरी मिलेगी|इंटरव्यू पक्का)\b|\bno risk\b|\brisk[- ]free\b"
);
pat!(AADHAAR, r"\b[2-9]\d{3}[ -]?\d{4}[ -]?\d{4}\b");
pat!(PAN, r"\b[A-Z]{5}\d{4}[A-Z]\b");
pat!(IFSC, r"\b[A-Z]{4}0[A-Z0-9]{6}\b");
pat!(OTP, r"(?i)\b(?:otp|one[- ]time (?:password|code)|verification code)\b[^.\n]{0,25}\b\d{4,8}\b");
pat!(ACCOUNT, r"(?i)\b(?:a/?c|account)(?: (?:no|number))?\.?\s*:?\s*\d{9,18}\b");
pat!(PHONE, r"(?:\+?91[ -]?)?\b[6-9]\d{4}[ -]?\d{5}\b");
pat!(
    MONEY,
    r"(?i)(?:₹|\brs\.?|\binr\b|\brupees?\b)\s*\d|\b\d[\d,]*\s*(?:rupees|rs\b|inr\b|/-)|\b(?:free|discount|trial)\b"
);
pat!(
    FEE,
    r"(?i)\b(?:fees?|price|pricing|charges?|costs?|pay(?:ment)?|subscription|renew(?:al|s)?|plan|फ़?ीस|शुल्क|कीमत|क़ीमत|भुगतान)\b"
);
pat!(
    TARGET,
    r"(?i)\b(?:\d+|two|three|four|five|ten|एक|दो|तीन|चार|पाँच|पांच|दस)\s+(?:interviews?|offers?|इंटरव्यू|साक्षात्कार|ऑफर|ऑफ़र)\b"
);
pat!(
    DEADLINE,
    r"(?i)\b(?:within|in|by)\s+(?:the next\s+)?(?:\d+|two|three|four|six|eight|ninety|sixty|thirty)\s+(?:days?|weeks?|months?)\b|\b(?:\d+|एक|दो|तीन|चार|तीस|साठ|नब्बे)\s*(?:दिनों?|दिन|हफ़?्ते|महीने|सप्ताह)\s+(?:के अंदर|के भीतर|में|तक)\b"
);
pat!(SERVICE, r"(?i)\b(?:interviews?|offers?|jobs?|placed|placement|नौकरी|इंटरव्यू|साक्षात्कार|ऑफ़?र)\b");
pat!(
    REFUND,
    r"(?i)\b(?:refund(?:s|ed|able)?|money back|reimburse|रिफ़?ंड|(?:पैस[ाे]|रकम|फ़?ीस|भुगतान)\s+(?:वापस|लौटा\w*))\b"
);
pat!(RENEWAL, r"(?i)\brenew(?:al|s|ed|ing)?\b");

/// What the text is for. Employers may be told a salary or a notice period; candidates must not be
/// told terms nobody has decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    Candidate,
    Employer,
}

pub fn promises(t: &str) -> Option<Finding> {
    PROMISE.find(t).map(|m| {
        Finding::block(
            "promise",
            format!("\"{}\" promises a result. Say what will be done instead.", m.as_str().trim()),
        )
    })
}
pub fn personal_numbers(t: &str) -> Vec<Finding> {
    let mut out = vec![];
    for (p, what) in [
        (&PAN, "a PAN"),
        (&IFSC, "a bank code"),
        (&OTP, "a one-time code"),
        (&ACCOUNT, "a bank account number"),
    ] {
        if p.is_match(t) {
            out.push(Finding::block("personal_number", format!("This contains {what}. Take it out.")));
        }
    }
    // A phone number is ten digits, an Aadhaar number twelve: match the longer one first.
    if AADHAAR.find_iter(t).any(|m| {
        m.as_str().chars().filter(char::is_ascii_digit).count() == 12 && !m.as_str().starts_with("91")
    }) {
        out.push(Finding::block("personal_number", "This contains an Aadhaar number. Take it out."));
    }
    out
}
pub fn phone_in(t: &str) -> Option<Finding> {
    PHONE.find(t).map(|_| {
        Finding::block("phone", "This contains a phone number. Employers get one only from the candidate.")
    })
}

/// Statements of price, promise, deadline, guarantee, refund or renewal while the owner has not set
/// that term.
pub fn unset_terms(c: &Connection, ws: &str, candidate: Option<&str>, t: &str) -> Result<Vec<Finding>> {
    let mut out = vec![];
    let mut check = |term: Term, hit: bool| -> Result<()> {
        if hit {
            match terms::current(c, ws, candidate, term)? {
                Some(s) if s.sentence.as_deref().is_some_and(|s| squash(t).contains(&squash(s))) => {}
                Some(_) => out.push(Finding::block(
                    "terms_wording",
                    format!("Use the approved sentence for {} exactly.", term.words()),
                )),
                None => out.push(Finding::block(
                    "terms_not_set",
                    format!(
                        "{} has not been decided, so nothing may state it.",
                        terms::capital(term.words())
                    ),
                )),
            }
        }
        Ok(())
    };
    // Judged sentence by sentence so a salary in one line and "fee" in another do not combine.
    for s in t.split(['.', '!', '?', '।', '\n']).filter(|s| !s.trim().is_empty()) {
        check(Term::Price, MONEY.is_match(s) && FEE.is_match(s) || s.to_lowercase().contains("free trial"))?;
        check(Term::Renewal, RENEWAL.is_match(s))?;
        check(Term::Refund, REFUND.is_match(s))?;
        check(
            Term::InterviewPromise,
            TARGET.is_match(s)
                && (DEADLINE.is_match(s)
                    || PROMISE.is_match(s)
                    || s.to_lowercase().contains("you will")
                    || s.to_lowercase().contains("we ")
                    || s.contains("हम ")
                    || s.contains("मिलेंगे")),
        )?;
        check(Term::Deadline, DEADLINE.is_match(s) && SERVICE.is_match(s) && !TARGET.is_match(s))?;
        check(
            Term::Guarantee,
            s.to_lowercase().contains("guarantee") || s.contains("गारंटी") || s.contains("गारन्टी"),
        )?;
    }
    out.dedup();
    Ok(out)
}

/// Everything that applies to one text.
pub fn review(
    c: &Connection,
    ws: &str,
    candidate: &str,
    t: &str,
    audience: Audience,
) -> Result<Vec<Finding>> {
    let mut out: Vec<Finding> = promises(t).into_iter().collect();
    // An exact sentence the owner approved may contain the word "guarantee".
    if let Some(s) = terms::current(c, ws, Some(candidate), Term::Guarantee)?.and_then(|s| s.sentence)
        && squash(t).contains(&squash(&s))
        && promises(&squash(t).replace(&squash(&s), " ")).is_none()
    {
        out.clear();
    }
    out.extend(personal_numbers(t));
    match audience {
        Audience::Candidate => out.extend(unset_terms(c, ws, Some(candidate), t)?),
        Audience::Employer => out.extend(phone_in(t)),
    }
    out.extend(other_candidates(c, ws, candidate, t)?);
    out.extend(evidence_findings(c, candidate, t, audience)?);
    Ok(out)
}

/// Names, references and phone numbers of anyone else on the books.
fn other_candidates(c: &Connection, ws: &str, candidate: &str, t: &str) -> Result<Vec<Finding>> {
    let low = format!(" {} ", squash(t).replace(|c: char| !c.is_alphanumeric() && c != '+', " "));
    let low = low.split_whitespace().collect::<Vec<_>>().join(" ");
    let digits: String = t.chars().filter(char::is_ascii_digit).collect();
    let mine: String =
        crate::db::opt(c, "SELECT name FROM careers_candidates WHERE id=?", [candidate], |r| r.get(0))?
            .unwrap_or_default();
    let others = crate::db::all(
        c,
        "SELECT name, ref, phone FROM careers_candidates WHERE workspace_id=? AND id!=?",
        [ws, candidate],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)),
    )?;
    for (name, reference, phone) in others {
        let n = squash(&name);
        let named = n.contains(' ') && n != squash(&mine) && format!(" {low} ").contains(&format!(" {n} "));
        let by_ref = format!(" {low} ").contains(&format!(" {} ", reference.to_lowercase()));
        let by_phone = phone.is_some_and(|p| p.len() > 10 && digits.contains(&p[p.len() - 10..]));
        if named || by_ref || by_phone {
            return Ok(vec![Finding::block(
                "other_candidate",
                "This mentions another candidate. Take it out.",
            )]);
        }
    }
    Ok(vec![])
}

/// A retraction is evidence against a claim. A different achievement with the same
/// number cannot authorize repeating the rejected words to an employer.
pub(crate) fn evidence_findings(
    c: &Connection,
    candidate: &str,
    t: &str,
    audience: Audience,
) -> Result<Vec<Finding>> {
    let employer = audience == Audience::Employer;
    let found: Vec<String> = text::numbers(t)
        .into_iter()
        .filter(|n| n.len() > 1 && !(n.len() == 4 && (n.starts_with("19") || n.starts_with("20"))))
        .collect();
    if found.is_empty() && !employer {
        return Ok(vec![]);
    }
    let rows = crate::db::all(
        c,
        "SELECT text, state FROM careers_evidence WHERE candidate_id=? AND (state!='rejected' OR ?)",
        chausar_kernel::rusqlite::params![candidate, employer],
        |r| Ok((squash(&r.get::<_, String>(0)?), r.get::<_, String>(1)?)),
    )?;
    let mut out = vec![];
    if employer {
        let body = squash(t);
        for (words, state) in &rows {
            let claim = words.trim_end_matches(['.', '!', '?', '।']);
            if state == "rejected"
                && !claim.is_empty()
                && crate::filter::has(&body, claim)
                && !rows.iter().any(|(other, s)| s == "confirmed" && crate::filter::has(other, claim))
            {
                out.push(if text::numbers(claim).is_empty() {
                    Finding::block(
                        "rejected_claim",
                        "The candidate corrected this claim. Remove it or confirm the new wording with them.",
                    )
                } else {
                    Finding::block(
                        "unconfirmed_number",
                        "The candidate corrected this figure. Remove it or confirm the new figure with them.",
                    )
                });
                return Ok(out);
            }
        }
    }
    let has = |n: &String, confirmed: bool| {
        rows.iter().any(|(x, s)| (s == "confirmed") == confirmed && text::numbers(x).contains(n))
    };
    for n in found.into_iter().filter(|n| !has(n, true)) {
        out.push(if has(&n, false) {
            Finding::block(
                "unconfirmed_number",
                format!("The candidate has not confirmed the figure {n}. Ask them first or leave it out."),
            )
        } else {
            Finding::warn("unknown_number", format!("Nothing confirmed contains the figure {n}. Check it."))
        });
    }
    Ok(out)
}

pub fn blocked(f: &[Finding]) -> bool {
    f.iter().any(|x| x.blocks)
}
pub fn say(f: &[Finding]) -> String {
    f.iter().filter(|x| x.blocks).map(|x| x.message.as_str()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn promises_are_caught_and_ordinary_text_is_not() {
        for bad in [
            "I guarantee I will deliver 100% results",
            "We will find you a job",
            "You will get an offer",
            "हम ३० दिन में नौकरी की गारंटी देते हैं।",
            "Interviews within 14 days",
            "We assure you selection",
        ] {
            assert!(promises(bad).is_some(), "{bad}");
        }
        for good in [
            "I led a team of 12 and cut costs",
            "We will send your application today",
            "Can you do Tuesday at 4?",
        ] {
            assert!(promises(good).is_none(), "{good}");
        }
    }
    #[test]
    fn identity_and_bank_numbers() {
        assert_eq!(personal_numbers("My Aadhaar is 2345 6789 0123").len(), 1);
        assert_eq!(personal_numbers("PAN ABCDE1234F").len(), 1);
        assert_eq!(personal_numbers("Call me, OTP is 482913").len(), 1);
        assert!(personal_numbers("Revenue grew to 120000 in 2024").is_empty());
        assert!(phone_in("Reach me on +91 98765 43210").is_some());
    }
}
