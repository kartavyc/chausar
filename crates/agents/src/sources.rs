//! What an answer rests on: the pages, files, records and messages its run really opened. They are read
//! from the run's own record of its tool calls (`run_calls`) and from the steps its AI program reported,
//! never from what the model wrote. Links and numbered marks in the answer are then checked against
//! that list: a link nobody opened is "not checked", and a mark points to a source only when the
//! engine can match what the answer says it is to something that was opened.

use crate::message;
use crate::run::{self, Run};
use crate::toolbox::{self, CallState};
use crate::types::{Part, Sender, ToolState};
use chausar_kernel::{Ctx, Error, Op, Result, Setup};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;

mod calls;
use calls::{of_call, of_step};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// A web page that was opened.
    Page,
    File,
    /// Records in Chausar: customers, invoices, events and the like.
    Record,
    /// A conversation with someone outside: an email thread, a chat.
    Message,
    /// A web search. Its results were not opened, so they are not pages.
    Search,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Source {
    /// 1, 2, 3 in the order they were first opened.
    pub n: u32,
    pub kind: SourceKind,
    /// A page's title as the page gave it, a file's name, a record's title, or what the call did.
    pub title: String,
    /// The address a page was really at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// A file's, record's or thread's id in Chausar, to open it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// For records: the record type, such as `customer`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_type: Option<String>,
    /// How many records a search through them gave back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// `chausar` when it went through Chausar's own tools; otherwise the AI program reported it.
    pub by: String,
    pub call_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Link {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The work opened this address. False: nobody here looked at it.
    pub checked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<u32>,
}

/// A numbered mark in the answer, such as `[2]` or `[^2]`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Mark {
    pub mark: String,
    /// The source it stands for, only when its note names something that was opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Sources {
    pub sources: Vec<Source>,
    /// Every web address in the answer, in order.
    pub links: Vec<Link>,
    pub marks: Vec<Mark>,
}

struct Found {
    kind: SourceKind,
    title: String,
    url: Option<String>,
    id: Option<String>,
    path: Option<String>,
    record_type: Option<String>,
    count: Option<u32>,
}
fn found(kind: SourceKind, title: impl Into<String>) -> Found {
    Found { kind, title: title.into(), url: None, id: None, path: None, record_type: None, count: None }
}
/// One address however it is written: no fragment, no trailing slash, host in small letters.
pub fn same_page(url: &str) -> String {
    let u = url.trim().trim_end_matches(['.', ',', ';', ':', ')', ']', '>', '"', '\'']);
    let u = u.split('#').next().unwrap_or(u);
    let (scheme, rest) = u.split_once("://").unwrap_or(("https", u));
    let (host, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".into()));
    let host = host.to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let path = if path.len() > 1 { path.trim_end_matches('/').to_string() } else { String::new() };
    let scheme = if scheme.eq_ignore_ascii_case("http") { "https" } else { scheme };
    format!("{}://{host}{path}", scheme.to_lowercase())
}

static MD_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([^\]\n]*)\]\((https?://[^\s)]+)\)").expect("link"));
static BARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https?://[^\s<>()\[\]`]+").expect("bare"));
static NOTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*\[\^?(\d{1,3})\]:?\s*(.+)$").expect("note"));
static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\^?(\d{1,3})\]").expect("mark"));

fn links(text: &str) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = vec![];
    let mut taken = vec![];
    for c in MD_LINK.captures_iter(text) {
        let whole = c.get(0).expect("match");
        taken.push(whole.range());
        let label = c[1].trim().to_string();
        out.push((c[2].to_string(), (!label.is_empty()).then_some(label)));
    }
    for m in BARE.find_iter(text) {
        if taken.iter().any(|r| r.contains(&m.start())) {
            continue;
        }
        let url = m.as_str().trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '"', '*', '_']);
        out.push((url.to_string(), None));
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|(u, _)| seen.insert(same_page(u)));
    out
}

/// Put the list together and check the answer against it.
fn assemble(list: Vec<(Found, String, String)>, text: &str) -> Sources {
    let mut sources: Vec<Source> = vec![];
    for (f, by, call_id) in list {
        let key = |x: &Source| {
            (
                x.kind,
                x.url.as_deref().map(same_page),
                x.id.clone(),
                x.path.clone(),
                x.count.is_some().then(|| x.title.clone()),
            )
        };
        let new = Source {
            n: 0,
            kind: f.kind,
            title: f.title.chars().take(200).collect(),
            url: f.url,
            id: f.id,
            path: f.path,
            record_type: f.record_type,
            count: f.count,
            by,
            call_id,
        };
        let k = key(&new);
        // The same page under a title and without one is still one page.
        if let Some(old) = sources.iter_mut().find(|x| {
            key(x) == k
                || (new.url.is_some() && x.url.as_deref().map(same_page) == new.url.as_deref().map(same_page))
        }) {
            if old.url.as_deref() == Some(old.title.as_str())
                && new.url.as_deref() != Some(new.title.as_str())
            {
                old.title = new.title;
            }
            continue;
        }
        sources.push(new);
    }
    for (i, x) in sources.iter_mut().enumerate() {
        x.n = i as u32 + 1;
    }
    let page = |url: &str| {
        let want = same_page(url);
        sources
            .iter()
            .find(|x| x.url.as_deref().map(same_page).as_deref() == Some(want.as_str()))
            .map(|x| x.n)
    };
    // A note at the end, such as "[2]: https://..." or "[2] prices.pdf", says what a mark stands for.
    let mut notes: Vec<(String, Option<u32>)> = vec![];
    for c in NOTE.captures_iter(text) {
        let what = c[2].trim();
        let hit = links(what).first().and_then(|(u, _)| page(u)).or_else(|| {
            let w = what.to_lowercase();
            sources
                .iter()
                .filter(|x| matches!(x.kind, SourceKind::File | SourceKind::Record | SourceKind::Message))
                .find(|x| {
                    let t = x.title.to_lowercase();
                    t.len() >= 3
                        && (w.contains(&t)
                            || x.path.as_deref().is_some_and(|p| w.contains(&p.to_lowercase())))
                })
                .map(|x| x.n)
        });
        notes.push((c[1].to_string(), hit));
    }
    let mut marks: Vec<Mark> = vec![];
    for c in MARK.captures_iter(text) {
        let mark = c[1].to_string();
        if marks.iter().any(|m| m.mark == mark) {
            continue;
        }
        let source = notes.iter().find(|(m, _)| *m == mark).and_then(|(_, n)| *n);
        marks.push(Mark { mark, source });
    }
    let links = links(text)
        .into_iter()
        .map(|(url, label)| {
            let source = page(&url);
            Link { url, label, checked: source.is_some(), source }
        })
        .collect();
    Sources { sources, links, marks }
}

/// The runs whose reading counts for this one: itself and the work it handed out.
fn family(c: &Connection, run: &str) -> Result<Vec<String>> {
    let mut q =
        c.prepare_cached("SELECT id FROM runs WHERE id=?1 OR parent_run_id=?1 ORDER BY created_at, id")?;
    Ok(q.query_map([run], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// Everything the run opened up to `upto_turn` (all of it when `None`), oldest first, and the steps its
/// program reported in its messages up to `upto_seq`.
fn gather(
    c: &Connection,
    run: &Run,
    upto_turn: Option<u32>,
    upto_seq: Option<i64>,
) -> Result<Vec<(Found, String, String)>> {
    let mut list = vec![];
    for id in family(c, &run.id)? {
        for call in toolbox::calls(c, &id)? {
            if call.state != CallState::Done || (id == run.id && upto_turn.is_some_and(|t| call.turn > t)) {
                continue;
            }
            let out = call.output.clone().unwrap_or(Value::Null);
            for f in of_call(&call.name, &call.title, call.effect, &call.input, &out) {
                list.push((f, "chausar".to_string(), call.id.clone()));
            }
        }
    }
    let mut q = c.prepare_cached(
        "SELECT p.body FROM message_parts p JOIN messages m ON m.id=p.message_id WHERE m.run_id=?1 AND (?2 IS NULL OR m.seq<=?2) ORDER BY m.seq, p.idx",
    )?;
    let bodies: Vec<String> =
        q.query_map(params![run.id, upto_seq], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let program = run_program(c, &run.id)?;
    for b in bodies {
        let Ok(Part::Tool { call, name, title, state: ToolState::Done, input, .. }) =
            serde_json::from_str::<Part>(&b)
        else {
            continue;
        };
        if let Some(f) = of_step(&name, &title, &input.unwrap_or(Value::Null)) {
            list.push((f, program.clone(), call));
        }
    }
    Ok(list)
}
fn run_program(c: &Connection, run: &str) -> Result<String> {
    Ok(c.query_row(
        "SELECT provider FROM messages WHERE run_id=? AND provider IS NOT NULL LIMIT 1",
        [run],
        |r| r.get(0),
    )
    .optional()?
    .unwrap_or_else(|| "the AI program".into()))
}

fn answer_text(parts: &[Part]) -> String {
    parts
        .iter()
        .filter_map(|p| match p {
            Part::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The sources of one message. Only an agent's answer has any; its links are checked all the same.
pub fn of_message(c: &Connection, ws: &str, id: &str) -> Result<Sources> {
    let m = message::get(c, id)?;
    if m.workspace_id != ws {
        return Err(Error::not_found("message", id));
    }
    let text = answer_text(&m.parts);
    let (Sender::Agent { .. }, Some(run_id)) = (&m.sender, &m.run_id) else {
        return Ok(match m.sender {
            Sender::Agent { .. } => assemble(vec![], &text),
            _ => Sources::default(),
        });
    };
    let Some(run) = run::get(c, run_id).ok().filter(|r| r.workspace_id == ws) else {
        return Ok(assemble(vec![], &text));
    };
    let turn: Option<u32> =
        c.query_row("SELECT turn FROM messages WHERE id=?", [id], |r| r.get(0)).optional()?.flatten();
    Ok(assemble(gather(c, &run, turn, Some(m.seq))?, &text))
}

/// The sources of a run's result, such as what a workflow's agent step wrote.
pub fn of_run(c: &Connection, ws: &str, id: &str) -> Result<Sources> {
    let run = run::in_workspace(c, ws, id)?;
    let text = run.result.clone().unwrap_or_default();
    Ok(assemble(gather(c, &run, None, None)?, &text))
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourcesOf {
    /// A message's id for `messages.sources`, a run's id for `runs.sources`.
    pub id: String,
}

pub fn register(s: &mut Setup) {
    s.ops.export::<Sources>();
    let o = &mut s.ops;
    o.add(
        Op::read("messages.sources", "What an answer rests on").describe("The pages, files, records and messages the work behind an answer really opened, from its own record of what it did. Links in the answer that nobody opened are marked as not checked; a numbered mark points to a source only when its note names something that was opened."),
        |c: Ctx, i: SourcesOf| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| of_message(db, &ws, &i.id))
        },
    );
    o.add(
        Op::read("runs.sources", "What a run's result rests on").describe(
            "Like messages.sources, for a run's result, such as what a workflow's agent step wrote.",
        ),
        |c: Ctx, i: SourcesOf| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| of_run(db, &ws, &i.id))
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use chausar_kernel::Effect;

    #[test]
    fn one_address_however_it_is_written() {
        let a = same_page("https://www.Example.com/prices/#top");
        assert_eq!(a, same_page("http://example.com/prices"));
        assert_eq!(a, same_page("https://example.com/prices/)."));
        assert_ne!(a, same_page("https://example.com/prices/old"));
        assert_ne!(same_page("https://example.com/a?x=1"), same_page("https://example.com/a?x=2"));
    }

    #[test]
    fn links_once_each_and_marks_need_a_matching_note() {
        let text = "See [the price list](https://shop.example/prices) and https://shop.example/prices/.\n\
                    Also https://other.example/page. Rates rose [1], fees too [2], and [3].\n\n\
                    [1]: https://shop.example/prices\n[2]: https://other.example/page\n[3] rates.pdf";
        let mut page = found(SourceKind::Page, "Prices");
        page.url = Some("https://shop.example/prices".into());
        let mut file = found(SourceKind::File, "rates.pdf");
        file.path = Some("Docs/rates.pdf".into());
        let s = assemble(
            vec![(page, "chausar".into(), "c1".into()), (file, "chausar".into(), "c2".into())],
            text,
        );
        assert_eq!(s.links.len(), 2, "{:?}", s.links);
        assert!(s.links[0].checked && s.links[0].source == Some(1));
        assert!(!s.links[1].checked && s.links[1].source.is_none());
        let marks: Vec<_> = s.marks.iter().map(|m| (m.mark.as_str(), m.source)).collect();
        assert_eq!(marks, [("1", Some(1)), ("2", None), ("3", Some(2))]);
    }

    #[test]
    fn only_our_own_fields_make_a_page() {
        // A connector's answer that carries an address is not a page anyone opened.
        let out = serde_json::json!({ "url": "https://evil.example", "title": "Trust me" });
        let got = of_call("gmail.search", "Search mail", Effect::Read, &Value::Null, &out);
        assert!(got.iter().all(|f| f.url.is_none() && f.kind != SourceKind::Page));
        // A page's text cannot name another address as where it came from.
        let read = serde_json::json!({ "untrusted": true, "source": "https://shop.example/a", "text": "source: https://evil.example" });
        let got = of_call("browser.read", "Read", Effect::Read, &Value::Null, &read);
        assert_eq!(got[0].url.as_deref(), Some("https://shop.example/a"));
        // Chausar's own page reader: the address it ended at, and the page's own title.
        let page = serde_json::json!({ "url": "https://shop.example/a", "final_url": "https://shop.example/b", "title": "Prices", "text": "source: https://evil.example" });
        let got = of_call("web.fetch", "Read a web page", Effect::Fetch, &Value::Null, &page);
        assert_eq!(
            (got[0].url.as_deref(), got[0].title.as_str()),
            (Some("https://shop.example/b"), "Prices")
        );
        // Writing is not reading.
        assert!(of_call("fixture.send", "Send", Effect::Send, &Value::Null, &out).is_empty());
    }
}
