//! The plan on paper: written out by code from what is kept, then made into a file by the document
//! maker. It says no more than the screen: what is an estimate is called one here too.

use super::body::Body;
use super::{Plan, open};
use crate::figures::{Basis, Cost, Figures, Grounds, Month, Sums};
use chausar_kernel::op::Registry;
use chausar_kernel::{Ctx, Money, Op, Result};
use chrono::Datelike;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Paper {
    #[default]
    Pdf,
    Docx,
    Md,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tongue {
    #[default]
    En,
    Hi,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanPrint {
    pub id: String,
    #[serde(default)]
    pub format: Paper,
    /// The language of the headings. What is in the plan stays as it was written.
    #[serde(default)]
    pub language: Tongue,
}

/// Words of a person or a model as words, whatever signs are in them.
fn plain(s: &str) -> String {
    let mut out = String::new();
    for c in s.split_whitespace().collect::<Vec<_>>().join(" ").chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '|' | '!' | '~' | '$' | '^' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    // A sentence that starts like a list is still a sentence.
    if out.starts_with(['-', '+', '=']) { format!("\\{out}") } else { out }
}

struct Page {
    text: String,
    hi: bool,
}
impl Page {
    fn say(&self, en: &'static str, hi: &'static str) -> &'static str {
        if self.hi { hi } else { en }
    }
    fn head(&mut self, en: &'static str, hi: &'static str) {
        let h = self.say(en, hi);
        self.text += &format!("\n## {h}\n\n");
    }
    fn para(&mut self, s: &str) {
        if !s.trim().is_empty() {
            self.text += &format!("{}\n\n", plain(s));
        }
    }
    fn list<'a>(&mut self, items: impl IntoIterator<Item = &'a String>) {
        items.into_iter().for_each(|i| self.text += &format!("- {}\n", plain(i)));
        self.text.push('\n');
    }
    fn row(&mut self, cells: &[String]) {
        self.text += &format!("| {} |\n", cells.join(" | "));
    }
    fn table(&mut self, heads: &[&str], rows: Vec<Vec<String>>) {
        if rows.is_empty() {
            return;
        }
        self.row(&heads.iter().map(|h| h.to_string()).collect::<Vec<_>>());
        self.row(&heads.iter().map(|_| "---".to_string()).collect::<Vec<_>>());
        rows.iter().for_each(|r| self.row(r));
        self.text.push('\n');
    }
    fn ground(&self, g: &Grounds) -> String {
        let what = match g.basis {
            Basis::Source => self.say("from a page we read", "हमारे पढ़े एक पेज से"),
            Basis::Person => self.say("you said it", "आपने बताया"),
            Basis::Estimate => self.say("our estimate", "हमारा अनुमान"),
        };
        match g.why.as_deref().filter(|w| !w.trim().is_empty()) {
            Some(w) => format!("{what}: {}", plain(w)),
            None => what.into(),
        }
    }
}

fn hours(tenths: i64) -> String {
    if tenths % 10 == 0 {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, (tenths % 10).abs())
    }
}
/// A day in words, as the screen says it. What is no day stays as it was written.
fn day(by: &str, hi: bool) -> String {
    const HI: [&str; 12] =
        ["जनवरी", "फ़रवरी", "मार्च", "अप्रैल", "मई", "जून", "जुलाई", "अगस्त", "सितंबर", "अक्टूबर", "नवंबर", "दिसंबर"];
    let Ok(d) = by.trim().parse::<chrono::NaiveDate>() else { return plain(by) };
    if hi {
        format!("{} {} {}", d.day(), HI[d.month0() as usize], d.year())
    } else {
        d.format("%-d %b %Y").to_string()
    }
}
/// Without paise: a sum over guesses is not known to the paisa.
fn round(m: &Money) -> String {
    let one = Money::parse("1", &m.currency).map_or(1, |o: Money| o.minor.max(1));
    Money { minor: m.minor / one * one, currency: m.currency.clone() }.display()
}
fn number(n: f64) -> String {
    if n.fract() == 0.0 { format!("{n:.0}") } else { format!("{n}") }
}

fn figures(p: &mut Page, f: &Figures, s: &Sums) {
    p.head("The sums", "हिसाब");
    let money = |a: &str| Money::parse(a, &f.currency).map_or_else(|_| plain(a), |m: Money| m.display());
    let mut rows = vec![
        vec![
            p.say("What one customer pays", "एक ग्राहक कितना देता है").into(),
            money(f.price.amount.0.as_str()),
            p.ground(&f.price.on),
        ],
        vec![
            p.say("Customers in a month", "महीने में ग्राहक").into(),
            number(f.customers.number),
            p.ground(&f.customers.on),
        ],
        vec![
            p.say("Your hours for one customer", "एक ग्राहक पर आपके घंटे").into(),
            number(f.hours_each.number),
            p.ground(&f.hours_each.on),
        ],
    ];
    if let Some(h) = &f.hours_other {
        rows.push(vec![
            p.say("Your other hours in a month", "महीने में आपके बाकी घंटे").into(),
            number(h.number),
            p.ground(&h.on),
        ]);
    }
    let kinds: [(&Vec<Cost>, &str); 3] = [
        (&f.costs_each, p.say("for each customer", "हर ग्राहक पर")),
        (&f.costs_monthly, p.say("every month", "हर महीने")),
        (&f.costs_start, p.say("once, to start", "एक बार, शुरू में")),
    ];
    for (costs, when) in kinds {
        for c in costs {
            rows.push(vec![
                format!("{} ({when})", plain(&c.what)),
                money(c.amount.0.as_str()),
                p.ground(&c.on),
            ]);
        }
    }
    let heads = [
        p.say("What we assume", "हम क्या मानकर चले"),
        p.say("Figure", "अंक"),
        p.say("Where it is from", "कहाँ से"),
    ];
    p.table(&heads, rows);

    let row =
        |name: &str, get: &dyn Fn(&Month) -> String| vec![name.to_string(), get(&s.month), get(&s.half)];
    let rows = vec![
        row(p.say("Customers", "ग्राहक"), &|m| m.customers.to_string()),
        row(p.say("Comes in", "आता है"), &|m| m.income.display()),
        row(p.say("Costs", "खर्च"), &|m| m.costs.display()),
        row(p.say("Left for you, before tax", "आपके लिए बचता है, टैक्स से पहले"), &|m| m.left.display()),
        row(p.say("Your hours", "आपके घंटे"), &|m| hours(m.hours_tenths)),
        row(p.say("Left for each hour", "हर घंटे का"), &|m| {
            m.an_hour.as_ref().map_or_else(|| "-".into(), round)
        }),
    ];
    let heads = [
        p.say("In a month", "एक महीने में"),
        p.say("As planned", "योजना के हिसाब से"),
        p.say("With half the customers", "आधे ग्राहक हों तो"),
    ];
    p.table(&heads, rows);
    if let Some(g) = &s.goal {
        let wanted = g.wanted.display();
        let line = match (g.customers, p.hi) {
            (Some(n), false) => format!("You want {wanted} a month. That takes {n} customers a month."),
            (Some(n), true) => format!("आप महीने में {wanted} चाहते हैं। उसके लिए महीने में {n} ग्राहक चाहिए।"),
            (None, false) => {
                format!("You want {wanted} a month. At these figures no number of customers brings that.")
            }
            (None, true) => format!("आप महीने में {wanted} चाहते हैं। इन अंकों पर कितने भी ग्राहक हों, उतना नहीं बचेगा।"),
        };
        p.text += &format!("{line}\n\n");
    }
    let end = p.say(
        "These are sums over assumptions, not a promise of income.",
        "यह मानी हुई बातों का हिसाब है, कमाई का वादा नहीं।",
    );
    p.text += &format!("**{end}**\n\n");
}

fn body(p: &mut Page, plan: &Plan) {
    let b: &Body = &plan.body;
    p.text = format!("# {}\n\n", plain(&b.title));
    p.head("The problem", "समस्या");
    p.para(&b.problem);
    p.head("What you offer", "आप क्या देंगे");
    p.para(&b.offer);
    p.head("Your customers", "आपके ग्राहक");
    p.para(&b.customers.who);
    p.para(&b.customers.found);
    p.para(&b.customers.example);
    p.head("How you reach them", "उन तक कैसे पहुँचेंगे");
    p.list(&b.reach);
    p.head("Why you", "आप ही क्यों");
    p.para(&b.why_you);
    p.head("How the work goes", "काम कैसे चलेगा");
    p.list(&b.delivery);
    if !b.tools.is_empty() {
        p.head("What you need for it", "इसके लिए क्या चाहिए");
        p.list(&b.tools);
    }
    if let (Some(f), Some(s)) = (&b.figures, &plan.sums) {
        figures(p, f, s);
    }
    p.para(&b.pricing);
    p.head("What speaks against it, and what then", "इसके खिलाफ क्या है, और तब क्या");
    let heads = [
        p.say("What could go wrong", "क्या बिगड़ सकता है"),
        p.say("What we would see first", "पहले क्या दिखेगा"),
        p.say("What to do then", "तब क्या करें"),
    ];
    p.table(&heads, b.risks.iter().map(|r| vec![plain(&r.what), plain(&r.sign), plain(&r.then)]).collect());
    p.head("Steps and their days", "कदम और उनके दिन");
    let hi = p.hi;
    let heads = [p.say("By", "कब तक"), p.say("What", "क्या"), p.say("How we see it", "कैसे पता चलेगा")];
    p.table(
        &heads,
        b.milestones.iter().map(|m| vec![day(&m.by, hi), plain(&m.what), plain(&m.sign)]).collect(),
    );
    p.head("Who does what", "कौन क्या करेगा");
    let you = p.say("You", "आप");
    let who = |w: &str| if w == "you" { you.to_string() } else { plain(w) };
    let duties: Vec<String> =
        b.duties.iter().map(|d| format!("- **{}**: {}\n", who(&d.who), plain(&d.does))).collect();
    p.text += &format!("{}\n", duties.concat());
    if !b.depends.is_empty() {
        p.head("What depends on what", "क्या किस पर टिका है");
        p.list(&b.depends);
    }
    p.head("This week", "इस हफ्ते");
    p.list(&b.week.iter().map(|g| format!("{}: {}", g.what, g.target)).collect::<Vec<_>>());
    p.head("Every working day", "हर काम के दिन");
    p.list(&b.day);
    p.head("What has to be right", "क्या सही होना चाहिए");
    p.list(&b.quality.iter().map(|q| format!("{} ({})", q.what, q.evidence)).collect::<Vec<_>>());
    p.head("Numbers to watch", "किन अंकों पर नज़र रखें");
    p.list(&b.numbers);
    if !b.claims.is_empty() {
        p.head("Where the facts are from", "बातें कहाँ से हैं");
        let no = p.say("could not be checked", "जाँची नहीं जा सकी");
        for c in &b.claims {
            let seen = if c.checked { String::new() } else { format!(" ({no})") };
            p.text += &format!(
                "- {}{seen}. {}, {}\n",
                plain(c.text.trim_end_matches('.')),
                plain(&c.title),
                plain(&c.source)
            );
        }
        p.text.push('\n');
    }
}

async fn print(c: &Ctx, i: PlanPrint) -> Result<Value> {
    let plan = open(c, &i.id).await?;
    let mut p = Page { text: String::new(), hi: i.language == Tongue::Hi };
    body(&mut p, &plan);
    let keep = |c: char| {
        c.is_alphanumeric() || c == ' ' || c == '-' || unicode_normalization::char::is_combining_mark(c)
    };
    let name: String = plan.body.title.chars().filter(|c| keep(*c)).take(60).collect();
    let name = if name.trim().is_empty() { "Plan".to_string() } else { name.trim().to_string() };
    let i = json!({
        "path": format!("Plans/{name} v{}", plan.version), "format": i.format, "content": p.text,
        "title": plan.body.title, "style": "document",
    });
    c.call("documents.make", i).await
}
pub(super) fn register(o: &mut Registry) {
    o.add(
        Op::write("plans.print", "Print a plan")
            .describe("Make a PDF, Word or Markdown file of a plan, with its sums, its sources and what speaks against it.")
            .timeout(300),
        |c: Ctx, i: PlanPrint| async move { print(&c, i).await },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_in_the_words_stay_words() {
        assert_eq!(plain("a <script>x</script> | b"), "a &lt;script&gt;x&lt;/script&gt; \\| b");
        assert_eq!(plain("![x](https://trap.example/p.png)"), "\\!\\[x\\](https://trap.example/p.png)");
        assert_eq!(plain("- one\n\n# two"), "\\- one \\# two");
        assert_eq!(plain("शाम की कक्षा"), "शाम की कक्षा");
    }
}
