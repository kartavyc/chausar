//! The briefing in plain sentences, written by code from the figures, and the check that a model's
//! shorter version keeps to them.

use crate::briefings::Briefing;
use crate::money::reports::PerCurrency;
use chausar_kernel::Money;

fn n(count: usize, one: &str, many: &str) -> String {
    if count == 1 { format!("1 {one}") } else { format!("{count} {many}") }
}

pub fn money(p: &PerCurrency) -> String {
    p.values()
        .filter(|f| f.minor != 0)
        .map(|f| Money::new(f.minor, &f.currency).map(|m| m.display()).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" and ")
}

fn titles(v: &[crate::briefings::Item]) -> String {
    let mut t: Vec<String> = v.iter().take(3).map(|i| i.title.clone()).collect();
    if v.len() > 3 {
        t.push(format!("{} more", v.len() - 3));
    }
    t.join(", ")
}

/// The day itself: what is planned, due and received. The same all day unless the records change.
pub fn day_lines(b: &Briefing) -> Vec<String> {
    let eod = b.kind == "end_of_day";
    let when = if eod { "tomorrow" } else { "today" };
    let mut out = Vec::new();
    if eod && !b.happened.is_empty() {
        let of = |topic: &str| -> i64 {
            b.happened.iter().filter(|(k, _)| k.starts_with(&format!("{topic}:"))).map(|x| x.1).sum()
        };
        let mut parts = Vec::new();
        for (topic, one, many) in [
            ("objects", "change to your records", "changes to your records"),
            ("money", "money entry", "money entries"),
            ("inbox", "message", "messages"),
        ] {
            let k = of(topic) as usize;
            if k > 0 {
                parts.push(n(k, one, many));
            }
        }
        if !parts.is_empty() {
            out.push(format!("Today: {}.", parts.join(", ")));
        }
    }
    let got = money(&b.received);
    if !got.is_empty() {
        out.push(format!("{got} received today."));
    }
    if !b.appointments.is_empty() {
        out.push(format!(
            "{} {when}: {}.",
            n(b.appointments.len(), "appointment", "appointments"),
            titles(&b.appointments)
        ));
    }
    if !b.commitments.is_empty() {
        out.push(format!(
            "{} due by {when}: {}.",
            n(b.commitments.len(), "promise", "promises"),
            titles(&b.commitments)
        ));
    }
    if !b.invoices_due.is_empty() {
        let due = money(&b.due);
        out.push(if due.is_empty() {
            format!("{} due {when}.", n(b.invoices_due.len(), "invoice", "invoices"))
        } else {
            format!("{} due {when}, {due} in all.", n(b.invoices_due.len(), "invoice", "invoices"))
        });
    }
    if !b.drafts_to_issue.is_empty() {
        out.push(format!(
            "{} waiting to be issued.",
            n(b.drafts_to_issue.len(), "draft invoice", "draft invoices")
        ));
    }
    out
}

/// Everything, starting with what happened since the owner last looked.
pub fn lines(b: &Briefing) -> Vec<String> {
    if b.empty {
        return vec![if b.kind == "end_of_day" {
            "A quiet day: nothing came in, and nothing is planned or due tomorrow.".into()
        } else {
            "Nothing is planned, due or waiting today.".into()
        }];
    }
    let mut out = Vec::new();
    if let Some(s) = &b.since {
        let mut parts = Vec::new();
        let got = money(&s.received);
        if !got.is_empty() {
            parts.push(format!("{got} received"));
        }
        if s.messages > 0 {
            parts.push(n(s.messages as usize, "new message", "new messages"));
        }
        if !s.insights.is_empty() {
            parts.push(n(s.insights.len(), "new thing to look at", "new things to look at"));
        }
        if !parts.is_empty() {
            out.push(format!("Since you last looked: {}.", parts.join(", ")));
        }
    }
    out.extend(day_lines(b));
    out
}

/// The notification: counts and money only, never a name, since it can show on a locked screen.
/// The notice in the workspace's language: a native notice has no screen to translate it.
pub fn notice_in(b: &Briefing, language: &str) -> Option<String> {
    if language == "hi" { notice_hi(b) } else { notice(b) }
}

/// The notice's title in the workspace's language.
pub fn notice_title(kind: &str, language: &str) -> &'static str {
    match (kind == "end_of_day", language == "hi") {
        (false, false) => "Your briefing for today",
        (true, false) => "Your end of the day",
        (false, true) => "आज की आपकी ब्रीफ़िंग",
        (true, true) => "आपके दिन का अंत",
    }
}

/// The same figures as `notice`, said in Hindi.
fn notice_hi(b: &Briefing) -> Option<String> {
    if b.empty {
        return None;
    }
    let when = if b.kind == "end_of_day" { "कल" } else { "आज" };
    let mut parts = Vec::new();
    let got = money(&b.received);
    if !got.is_empty() {
        parts.push(format!("आज {got} मिले"));
    }
    if !b.appointments.is_empty() {
        parts.push(format!("{when} {} मुलाक़ात", b.appointments.len()));
    }
    if !b.commitments.is_empty() {
        parts.push(format!("{} वादे पूरे करने हैं", b.commitments.len()));
    }
    if !b.invoices_due.is_empty() {
        let due = money(&b.due);
        parts.push(if due.is_empty() {
            format!("{when} {} इनवॉइस देय", b.invoices_due.len())
        } else {
            format!("{when} {due} देय")
        });
    }
    if !b.drafts_to_issue.is_empty() {
        parts.push(format!("{} ड्राफ़्ट इनवॉइस जारी करने हैं", b.drafts_to_issue.len()));
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!("{}।", parts.join(", ")))
}

pub fn notice(b: &Briefing) -> Option<String> {
    if b.empty {
        return None;
    }
    let eod = b.kind == "end_of_day";
    let when = if eod { "tomorrow" } else { "today" };
    let mut parts = Vec::new();
    let got = money(&b.received);
    if !got.is_empty() {
        parts.push(format!("{got} received today"));
    }
    if !b.appointments.is_empty() {
        parts.push(format!("{} {when}", n(b.appointments.len(), "appointment", "appointments")));
    }
    if !b.commitments.is_empty() {
        parts.push(format!("{} due", n(b.commitments.len(), "promise", "promises")));
    }
    if !b.invoices_due.is_empty() {
        let due = money(&b.due);
        parts.push(if due.is_empty() {
            format!("{} due {when}", n(b.invoices_due.len(), "invoice", "invoices"))
        } else {
            format!("{due} due {when}")
        });
    }
    if !b.drafts_to_issue.is_empty() {
        parts.push(n(b.drafts_to_issue.len(), "draft invoice to issue", "draft invoices to issue"));
    }
    if parts.is_empty() {
        return None;
    }
    let mut s = parts.join(", ");
    if let Some(c) = s.get(0..1) {
        s = c.to_uppercase() + &s[1..];
    }
    Some(format!("{s}."))
}

/// Every run of digits, with the separators inside a figure dropped: "₹2,950.50" gives "295050".
fn figures(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if c.is_ascii_digit() {
            cur.push(*c);
        } else if (*c == ',' || *c == '.')
            && !cur.is_empty()
            && chars.get(i + 1).is_some_and(char::is_ascii_digit)
        {
            continue;
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A model's version is kept only when it is shorter than ours and every figure in it is one of
/// ours. Words it may change; numbers it may not invent, round or move.
pub fn keeps_to(text: &str, source: &str) -> bool {
    if text.is_empty() || text.chars().count() >= source.chars().count() {
        return false;
    }
    let ours = figures(source);
    figures(text).iter().all(|f| ours.contains(f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shorter_text_keeps_every_figure() {
        let src = "₹2,950 received today. 2 invoices due today, ₹12,500 in all. 1 draft invoice waiting to be issued.";
        assert!(keeps_to("₹2,950 in; 2 invoices worth ₹12,500 due; 1 draft to issue.", src));
        assert!(!keeps_to("₹3,000 in; 2 invoices due.", src), "a rounded figure is not ours");
        assert!(!keeps_to("₹2,950 in; 3 invoices due.", src), "a changed count is not ours");
        assert!(!keeps_to(&format!("{src} More."), src), "longer is not shorter");
        assert!(!keeps_to("", src));
    }
}
