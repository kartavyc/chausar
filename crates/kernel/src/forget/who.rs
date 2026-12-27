//! Finds one person in text, however they were typed: by record id, email, phone number or full
//! name. People and agents write freely, so the number on record as `+919800000001` may be
//! `+91 98000 00001` in a chat, a title may stop in the middle of a name, and capitals outside
//! ASCII are still capitals. Links and file names join words in their own ways: `/people/riya-sen`,
//! `?q=riya%20sen`, `Riya_Sen_CV.pdf`. Only whole words match: forgetting "Mark" never touches "market".
//! This is the only matcher; `scrub`, `scrub_json` and `scrub_table` use it.

use super::{Forget, GONE};
use crate::{Error, Result};
use regex::{Captures, Match, Regex};
use serde_json::{Value, json};

/// Fewer letters than this could be anybody.
const ENOUGH: usize = 4;
/// Written as one word, as in `RiyaQuartermaine.pdf`, a shorter name could be another word.
const ENOUGH_JOINED: usize = 10;
/// Between two words of a name: spaces, or one of the signs that links and file names use.
const BETWEEN: &str = r"(?:\s+|[-_+.]|%(?:25)?20|%2[Bb])";

pub struct Who {
    ids: Vec<String>,
    all: Option<Regex>,
    /// One of their names alone, as names are written.
    part: Option<Regex>,
}

impl Who {
    /// Any of these values (addresses, numbers, full names), with no record ids.
    pub fn of(values: &[String]) -> Result<Who> {
        Self::new(&Forget {
            record_id: String::new(),
            names: vec![],
            addresses: values.to_vec(),
            ..Default::default()
        })
    }
    pub fn new(f: &Forget) -> Result<Who> {
        let values = f.values();
        let any: Vec<String> = values.iter().flat_map(|v| patterns(v)).collect();
        let build =
            |p: String| Regex::new(&p).map_err(|e| Error::internal("a name could not be read").detail(e));
        let mut parts: Vec<&str> = f.names.iter().flat_map(|n| n.split_whitespace()).collect();
        parts.retain(|p| p.chars().count() > 2 && p.chars().next().is_some_and(|c| !c.is_lowercase()));
        parts.sort_unstable();
        parts.dedup();
        let parts: Vec<String> = parts.into_iter().map(|p| edged(p, &regex::escape(p))).collect();
        Ok(Who {
            ids: f.ids().into_iter().filter(|i| !i.is_empty()).map(str::to_string).collect(),
            all: if any.is_empty() { None } else { Some(build(format!("(?i){}", any.join("|")))?) },
            part: if parts.is_empty() { None } else { Some(build(parts.join("|"))?) },
        })
    }
    pub fn is(&self, id: &str) -> bool {
        self.ids.iter().any(|i| i == id)
    }
    /// Whether a text speaks of them. Works on JSON as it is stored.
    pub fn is_in(&self, text: &str) -> bool {
        self.ids.iter().any(|i| text.contains(i.as_str()))
            || self.all.as_ref().is_some_and(|r| r.find_iter(text).any(|m| !of_another(text, m)))
    }
    /// Whether one of their names stands there alone. It may be someone else's.
    pub fn may_be_in(&self, text: &str) -> bool {
        self.part.as_ref().is_some_and(|r| r.is_match(text))
    }
    /// The text without them. `None` when they were not in it.
    pub fn text(&self, t: &str) -> Option<String> {
        if !self.is_in(t) {
            return None;
        }
        let mut out = t.to_string();
        for id in &self.ids {
            out = out.replace(id.as_str(), GONE);
        }
        if let Some(r) = &self.all {
            let with = |c: &Captures| {
                let m = c.get(0).expect("the whole match");
                let (before, after) = around(m.as_str());
                if of_another(&out, m) { m.as_str().to_string() } else { format!("{before}{GONE}{after}") }
            };
            out = r.replace_all(&out, with).into_owned();
        }
        Some(out)
    }
    /// For a record already linked to them: a first or last name alone goes too. Elsewhere a lone
    /// "Mark" or "Asha" could be anybody, so `text` leaves it.
    pub fn text_linked(&self, t: &str) -> Option<String> {
        let out = self.text(t);
        let base = out.as_deref().unwrap_or(t);
        match &self.part {
            Some(r) if r.is_match(base) => Some(r.replace_all(base, GONE).into_owned()),
            _ => out,
        }
    }
    /// Data of any shape: their record wherever it appears whole, then every string and key.
    pub fn data(&self, v: &mut Value) -> bool {
        match v {
            Value::String(s) => self.string(s),
            Value::Array(a) => a.iter_mut().fold(false, |hit, x| self.data(x) | hit),
            Value::Object(o) => {
                if o.get("id").and_then(Value::as_str).is_some_and(|i| self.is(i)) {
                    *v = gone();
                    return true;
                }
                let named: Vec<String> = o.keys().filter(|k| self.is_in(k)).cloned().collect();
                for k in &named {
                    if let Some(x) = o.remove(k) {
                        o.insert(self.text(k).unwrap_or_else(|| GONE.into()), x);
                    }
                }
                o.values_mut().fold(!named.is_empty(), |hit, x| self.data(x) | hit)
            }
            _ => false,
        }
    }
    /// Data Chausar reads back as a type of its own: its shape stays.
    pub fn shaped(&self, v: &mut Value) -> bool {
        const FIXED: &[&str] = &["type", "kind", "state", "id", "code", "call", "file_id", "mime", "source"];
        match v {
            Value::String(s) => self.string(s),
            Value::Array(a) => a.iter_mut().fold(false, |hit, x| self.shaped(x) | hit),
            Value::Object(o) => o
                .iter_mut()
                .filter(|(k, _)| !FIXED.contains(&k.as_str()))
                .fold(false, |hit, (_, x)| self.shaped(x) | hit),
            _ => false,
        }
    }
    fn string(&self, s: &mut String) -> bool {
        let new = self.text(s);
        let hit = new.is_some();
        if let Some(n) = new {
            *s = n;
        }
        hit
    }
}
/// `riya.sen@another.test` is an address. It may be someone else's with the same name, so only the
/// addresses on record count as theirs.
fn of_another(text: &str, m: Match) -> bool {
    let after = &text[m.end()..];
    (after.starts_with('@') || after.starts_with("%40"))
        && !m.as_str().contains(char::is_whitespace)
        && !m.as_str().contains('@')
}
/// What belongs to the text around a name and stays: `_` in a file name, `%20` in a link, `…`.
fn around(m: &str) -> (&str, &str) {
    let before = match m.as_bytes() {
        [b'_', ..] => 1,
        // From `%80` on it is part of a letter, and that letter is part of the name.
        [b'%', b'2'..=b'7', b, ..] if b.is_ascii_hexdigit() => 3,
        _ => 0,
    };
    let after = ['_', '…'].into_iter().find(|c| m.ends_with(*c)).map_or(0, char::len_utf8);
    (&m[..before], &m[m.len() - after..])
}
/// What is left of data that was about them.
pub fn gone() -> Value {
    json!({ "forgotten": true })
}

fn patterns(v: &str) -> Vec<String> {
    let digits: String = v.chars().filter(char::is_ascii_digit).collect();
    if digits.len() >= 7
        && v.chars().all(|c| c.is_ascii_digit() || "+-(). /".contains(c) || c.is_whitespace())
    {
        return vec![format!(
            r"(?:\+?\(?\b|%2[Bb]){}\b",
            digits.chars().map(String::from).collect::<Vec<_>>().join(r"[\s().\-/]*")
        )];
    }
    let words: Vec<&str> = v.split_whitespace().collect();
    let mut out = vec![cut_off(&words)];
    if let [first @ .., last] = words.as_slice()
        && !first.is_empty()
        && !v.contains('@')
    {
        // As lists have it: "Quartermaine, Riya".
        let first: Vec<String> = first.iter().map(|w| regex::escape(w)).collect();
        out.push(edged(v, &format!(r"{},?\s+{}", regex::escape(last), first.join(r"\s+"))));
        if words.iter().map(|w| w.chars().count()).sum::<usize>() >= ENOUGH_JOINED {
            out.push(edged_joined(v, &words.concat().chars().map(letter).collect::<String>()));
        }
    }
    out
}
/// The whole of it, or a beginning that was cut short with "…".
fn cut_off(words: &[&str]) -> String {
    let mut steps: Vec<String> = vec![];
    for (n, w) in words.iter().enumerate() {
        if n > 0 {
            steps.push(BETWEEN.into());
        }
        steps.extend(w.chars().map(letter));
    }
    let v = words.join(" ");
    // A short single word stays strict: `water_mark` is not about Mark.
    let joined = words.len() > 1 || v.contains('@');
    let whole = if joined { edged_joined(&v, &steps.concat()) } else { edged(&v, &steps.concat()) };
    if steps.len() <= ENOUGH {
        return whole;
    }
    let (start, rest) = steps.split_at(ENOUGH);
    let tail = rest.iter().rev().fold(String::new(), |t, s| format!("(?:{s}{t})?"));
    format!("{whole}|{}", edged_before(&v, &format!("{}{tail}…", start.concat())))
}
/// One letter as it is, or as a link has it: `é` is also `%C3%A9`, and `@` is `%40`.
fn letter(c: char) -> String {
    let coded = coded(c);
    let plain = regex::escape(&c.to_string());
    if coded.is_empty() { plain } else { format!("(?:{plain}|{})", coded.join("|")) }
}
/// How a link spells it, small and capital. Nothing for what links leave as it is.
fn coded(c: char) -> Vec<String> {
    if c.is_ascii_alphanumeric() {
        return vec![];
    }
    let code = |s: String| s.bytes().map(|b| format!("%{b:02X}")).collect::<String>();
    let mut ways = vec![code(c.to_lowercase().to_string()), code(c.to_uppercase().to_string())];
    ways.dedup();
    ways
}
/// As `edged`, where `_` and a coded sign such as `%20` also end a word. `p` is made of `letter`s.
fn edged_joined(v: &str, p: &str) -> String {
    let after = if v.chars().next_back().is_some_and(spaced) { r"(?:\b|_)" } else { "" };
    let Some(first) = v.chars().next().filter(|c| spaced(*c)) else {
        return format!("{p}{after}");
    };
    let rest = &p[letter(first).len()..];
    // A letter that is coded itself starts with `%`, which ends any word before it.
    let coded: String = coded(first).iter().map(|c| format!("|{c}")).collect();
    let plain = regex::escape(&first.to_string());
    format!(r"(?:(?:\b|_|%[2-7][0-9A-Fa-f]){plain}{coded}){rest}{after}")
}
/// "Anna Lee" is not in "Joanna Leeds". Only for scripts that put spaces between words.
fn edged(v: &str, p: &str) -> String {
    let end = v.chars().next_back().is_some_and(spaced);
    format!("{}{}", edged_before(v, p), if end { r"\b" } else { "" })
}
fn edged_before(v: &str, p: &str) -> String {
    format!("{}{p}", if v.chars().next().is_some_and(spaced) { r"\b" } else { "" })
}
fn spaced(c: char) -> bool {
    c.is_uppercase() || c.is_lowercase() || c.is_ascii_digit()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(names: &[&str], addresses: &[&str]) -> Who {
        let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
        let f = Forget {
            record_id: "per_1".into(),
            names: own(names),
            addresses: own(addresses),
            ..Default::default()
        };
        Who::new(&f).expect("builds")
    }
    fn after(w: &Who, t: &str) -> String {
        w.text(t).unwrap_or_else(|| t.into())
    }

    #[test]
    fn finds_them_however_they_were_typed() {
        let w = who(&["Riya Quartermaine"], &["riya.q@example.test", "+919800000001", "9800000001"]);
        for t in [
            "RIYA quartermaine",
            "riya\nQuartermaine",
            "Quartermaine, Riya",
            "Riya.Q@Example.test",
            "+91 98000 00001",
            "+91-98000-00001",
            "(98000) 00001",
            "per_1",
        ] {
            assert_eq!(after(&w, &format!("Call {t}.")), "Call [forgotten].", "{t}");
        }
        assert_eq!(after(&w, "Riya Quartermaine's plan"), "[forgotten]'s plan");
        assert_eq!(after(&w, "Write to Riya Quarterm…"), "Write to [forgotten]…");
        assert_eq!(after(&w, "Write to riya.q@exam… now"), "Write to [forgotten]… now");
        for t in ["Riya Sen", "Invoice 19800000001", "98000000012", "The quartermaine", "Riy…"] {
            assert_eq!(w.text(t), None, "{t}");
        }
        assert!(w.may_be_in("Ask Riya") && !w.may_be_in("Ask Priya"));
    }
    #[test]
    fn capitals_outside_ascii_and_scripts_without_spaces_are_found() {
        assert_eq!(
            after(&who(&["Élodie Åkesson"], &[]), "ÉLODIE ÅKESSON, élodie åkesson"),
            "[forgotten], [forgotten]"
        );
        assert_eq!(after(&who(&["Иван Петров"], &[]), "Позвони: Иван Петров"), "Позвони: [forgotten]");
        assert_eq!(after(&who(&["रिया शर्मा"], &[]), "रिया शर्मा को लिखो"), "[forgotten] को लिखो");
        assert_eq!(after(&who(&["佐藤健太郎"], &[]), "佐藤健太郎さんへ"), "[forgotten]さんへ");
    }
    #[test]
    fn links_and_file_names_join_words_in_their_own_ways() {
        let w = who(&["Riya Quartermaine"], &["riya.q@example.test", "+919800000001"]);
        for (t, left) in [
            ("https://a.test/people/riya-quartermaine/edit", "https://a.test/people/[forgotten]/edit"),
            ("https://a.test/s?q=riya+quartermaine&p=2", "https://a.test/s?q=[forgotten]&p=2"),
            ("https://a.test/s?q=Ms%20Riya%20Quartermaine%2C", "https://a.test/s?q=Ms%20[forgotten]%2C"),
            (
                "https://a.test/?next=%2Fp%3Fq%3DRiya%2520Quartermaine",
                "https://a.test/?next=%2Fp%3Fq%3D[forgotten]",
            ),
            ("https://a.test/?to=riya.q%40example.test", "https://a.test/?to=[forgotten]"),
            ("https://wa.test/?phone=%2B919800000001", "https://wa.test/?phone=%2B[forgotten]"),
            ("2026_Riya_Quartermaine_CV.pdf", "2026_[forgotten]_CV.pdf"),
            ("riya.quartermaine.docx", "[forgotten].docx"),
            ("CV RiyaQuartermaine.pdf", "CV [forgotten].pdf"),
        ] {
            assert_eq!(after(&w, t), left, "{t}");
        }
        for t in
            ["Meet Riya. Quartermaine Hall is open.", "riya-quartermaines", "to riya.quartermaine@other.test"]
        {
            assert_eq!(w.text(t), None, "{t}");
        }
        let w = who(&["Élodie Åkesson"], &[]);
        assert_eq!(after(&w, "/p/%C3%A9lodie-%C3%85kesson/"), "/p/[forgotten]/");
        assert_eq!(after(&w, "?q=Mme%20%C3%89lodie%20%C3%A5kesson"), "?q=Mme%20[forgotten]");
        assert_eq!(after(&w, "cv_Élodie_Åkesson.pdf"), "cv_[forgotten].pdf");
        assert_eq!(
            after(
                &who(&["रिया शर्मा"], &[]),
                "/p/%E0%A4%B0%E0%A4%BF%E0%A4%AF%E0%A4%BE-%e0%a4%b6%e0%a4%b0%e0%a5%8d%e0%a4%ae%e0%a4%be"
            ),
            "/p/[forgotten]"
        );
    }
    #[test]
    fn another_word_is_not_a_name() {
        let w = who(&["Mark", "Anna Lee"], &[]);
        for t in ["Marketing and markets", "Joanna Leeds", "water_mark", "mark_done", "Annalee"] {
            assert_eq!(w.text(t), None, "{t}");
        }
    }
    #[test]
    fn a_record_goes_whole_and_keys_too() {
        let w = who(&["Riya Quartermaine"], &["riya.q@example.test"]);
        let mut v = json!({ "rows": [{ "id": "per_1", "city": "Pune" }, { "id": "per_2", "city": "Goa" }],
            "by_address": { "riya.q@example.test": 3 } });
        assert!(w.data(&mut v));
        assert_eq!(v["rows"], json!([{ "forgotten": true }, { "id": "per_2", "city": "Goa" }]));
        assert_eq!(v["by_address"], json!({ "[forgotten]": 3 }));
        let mut t = json!({ "type": "card", "id": "per_1", "text": "Riya Quartermaine" });
        assert!(w.shaped(&mut t));
        assert_eq!(t, json!({ "type": "card", "id": "per_1", "text": "[forgotten]" }));
    }
}
