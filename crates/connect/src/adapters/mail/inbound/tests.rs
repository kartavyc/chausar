//! The reader against an invented server that speaks the wire format in memory. It holds no file
//! contents: asking for a part that is a file, or for a large message whole, fails the test.

use super::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Letter {
    size: Option<u64>,
    whole: Option<Vec<u8>>,
    head: Option<Vec<u8>>,
    structure: Vec<u8>,
    parts: HashMap<&'static str, Vec<u8>>,
    /// Sections the server refuses, or answers with NIL.
    refuses: Vec<&'static str>,
    nil: Vec<&'static str>,
}

const HEAD: &str = "From: Meera <meera@example.test>\r\nTo: shop@example.test\r\nSubject: Plans\r\nMessage-ID: <plans@example.test>\r\nDate: Mon, 05 Jan 2026 04:00:00 +0000\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n";
const PDF: &str = "(\"application\" \"pdf\" (\"name\" \"plan.pdf\") NIL NIL \"base64\" 9000000 NIL (\"attachment\" (\"filename\" \"plan.pdf\")) NIL)";

fn large(structure: &str, parts: &[(&'static str, &str)]) -> Letter {
    Letter {
        size: Some(12_000_000),
        head: Some(HEAD.into()),
        structure: structure.into(),
        parts: parts.iter().map(|(k, v)| (*k, v.as_bytes().to_vec())).collect(),
        ..Default::default()
    }
}

fn text(kind: &str, body: &str) -> String {
    format!("(\"text\" \"{kind}\" (\"charset\" \"utf-8\") NIL NIL \"8bit\" {} 1 NIL NIL NIL)", body.len())
}

fn reply(letters: &[Letter], tag: &str, uids: &str, items: &str) -> Vec<u8> {
    let wanted: Vec<usize> = match uids.split_once(':') {
        Some((a, b)) => (a.parse().unwrap()..=b.parse().unwrap()).collect(),
        None => uids.split(',').map(|u| u.parse().unwrap()).collect(),
    };
    let item = items.trim_matches(['(', ')']).strip_prefix("UID ").unwrap();
    let mut out = b"* 3 EXISTS\r\n".to_vec();
    for uid in wanted {
        let Some(l) = letters.get(uid - 1) else { continue };
        let mut row = format!("* {uid} FETCH (").into_bytes();
        if item == "RFC822.SIZE" {
            if let Some(size) = l.size {
                row.extend(format!("RFC822.SIZE {size} ").bytes());
            }
        } else if item == "BODYSTRUCTURE" {
            row.extend(b"BODYSTRUCTURE ");
            row.extend(&l.structure);
            row.push(b' ');
        } else {
            let (section, range) = item
                .strip_prefix("INTERNALDATE ")
                .unwrap_or(item)
                .strip_prefix("BODY.PEEK[")
                .unwrap()
                .split_once("]<0.")
                .unwrap();
            let most: usize = range.trim_end_matches('>').parse().unwrap();
            if l.refuses.contains(&section) {
                return format!("{tag} NO not this one\r\n").into_bytes();
            }
            let bytes = match section {
                "" => l.whole.clone().unwrap_or_else(|| panic!("a large message was asked for whole")),
                "HEADER" => match &l.head {
                    Some(h) => h.clone(),
                    None => continue,
                },
                _ if l.nil.contains(&section) => {
                    out.extend(format!("* {uid} FETCH (UID {uid} BODY[{section}]<0> NIL)\r\n").bytes());
                    continue;
                }
                _ => l.parts.get(section).unwrap_or_else(|| panic!("part {section} was asked for")).clone(),
            };
            let bytes = &bytes[..bytes.len().min(most)];
            row.extend(format!("BODY[{section}]<0> {{{}}}\r\n", bytes.len()).bytes());
            row.extend(bytes);
            row.push(b' ');
        }
        // The UID may stand after the literal.
        row.extend(format!("UID {uid})\r\n").bytes());
        out.extend(row);
    }
    out.extend(format!("{tag} OK done\r\n").bytes());
    out
}

fn client(io: tokio::io::DuplexStream) -> Imap {
    Imap { l: Line { s: BufReader::new(Box::new(io)) }, n: 0 }
}

async fn poll(letters: Vec<Letter>) -> (Result<Vec<Inbound>>, Vec<String>) {
    let (near, far) = tokio::io::duplex(8192);
    let heard = Arc::new(Mutex::new(vec![]));
    let (log, count) = (heard.clone(), letters.len() as u64);
    let server = tokio::spawn(async move {
        let mut far = BufReader::new(far);
        let mut line = String::new();
        while far.read_line(&mut line).await.unwrap() > 0 {
            let (tag, cmd) = line.trim_end().split_once(' ').unwrap();
            log.lock().unwrap().push(cmd.to_string());
            let (uids, items) = cmd.strip_prefix("UID FETCH ").unwrap().split_once(' ').unwrap();
            let out = reply(&letters, tag, uids, items);
            far.get_mut().write_all(&out).await.unwrap();
            line.clear();
        }
    });
    let mut m = client(near);
    let got = read(&mut m, 7, 1, count, "shop@example.test").await;
    drop(m);
    server.await.expect("the server was only asked for what it may be asked for");
    let heard = heard.lock().unwrap().clone();
    (got, heard)
}

async fn one(letter: Letter) -> Inbound {
    let (got, _) = poll(vec![letter]).await;
    got.unwrap().pop().expect("the message is filed")
}

fn incomplete(m: &Inbound) -> bool {
    m.meta["body_incomplete"] == true
}

#[tokio::test]
async fn text_on_both_sides_of_a_file_is_read_and_the_file_stays() {
    let (a, b, html) = ("Before the plan.\r\n", "After the plan: नमस्ते.\r\n", "<p>And <b>this</b>.</p>");
    let s = format!(
        "({}{PDF}{}{} \"mixed\" (\"boundary\" \"b\") NIL NIL)",
        text("plain", a),
        text("plain", b),
        text("html", html)
    );
    let (got, heard) = poll(vec![large(&s, &[("1", a), ("3", b), ("4", html)])]).await;
    let m = got.unwrap().pop().unwrap();
    assert_eq!(m.text, "Before the plan.\n\nAfter the plan: नमस्ते.\n\nAnd this.");
    assert_eq!((m.from.as_str(), m.subject.as_deref()), ("meera@example.test", Some("Plans")));
    assert_eq!((m.external_id.as_str(), m.thread.as_str()), ("7:1", "<plans@example.test>"));
    assert_eq!(m.attachments.len(), 1);
    let f = &m.attachments[0];
    assert_eq!((f.name.as_str(), f.mime.as_str(), f.size), ("plan.pdf", "application/pdf", 9_000_000));
    assert!(!incomplete(&m) && m.meta["automatic"] == false, "{}", m.meta);
    assert!(heard.iter().all(|c| !c.contains("[2]") && !c.contains("PEEK[]")), "{heard:?}");
    assert!(
        heard.iter().filter(|c| c.contains("BODY")).all(|c| c.contains("PEEK") || c.contains("STRUCTURE"))
    );
}

#[tokio::test]
async fn nested_parts_use_one_version_and_keep_their_numbers() {
    let plain = "The plain version.";
    let page = "<p>The page <img src=\"https://tracker.example.test/x.png\"></p>";
    let logo =
        "(\"image\" \"png\" (\"name\" \"logo.png\") \"<l>\" NIL \"base64\" 400 NIL (\"inline\" NIL) NIL)";
    let forwarded = format!(
        "(\"message\" \"rfc822\" (\"name\" \"old.eml\") NIL NIL \"7bit\" 500 (NIL \"Old\" NIL NIL NIL NIL NIL NIL NIL NIL) {} 9 NIL NIL NIL)",
        text("plain", "inner")
    );
    let notes = "(\"text\" \"plain\" (\"name\" \"notes.txt\") NIL NIL \"7bit\" 800 9 NIL (\"attachment\" (\"filename\" \"notes.txt\")) NIL)";
    let tail = "The end.";
    let related = format!("({}{logo} \"related\" NIL NIL NIL)", text("html", page));
    let both = format!(
        "(({}{related} \"alternative\" NIL NIL NIL){forwarded}{notes}{} \"mixed\" NIL NIL NIL)",
        text("plain", plain),
        text("plain", tail)
    );
    let m = one(large(&both, &[("1.1", plain), ("4", tail)])).await;
    assert_eq!(m.text, "The plain version.\n\nThe end.");
    let names: Vec<_> = m.attachments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["logo.png", "old.eml", "notes.txt"]);
    assert!(!incomplete(&m));

    // Only a page, or an empty plain version beside it: the page as words, nothing opened.
    for first in ["", "(\"text\" \"plain\" NIL NIL NIL \"7bit\" 2 1 NIL NIL NIL)"] {
        let s = format!("({first}{related} \"alternative\" NIL NIL NIL)");
        let path = if first.is_empty() { "1.1" } else { "2.1" };
        let mut l = large(&s, &[(path, page)]);
        if !first.is_empty() {
            l.parts.insert("1", b"\r\n".to_vec());
        }
        let m = one(l).await;
        assert_eq!(m.text.trim(), "The page");
        assert!(!incomplete(&m), "{first}");
    }
}

#[tokio::test]
async fn encodings_charsets_and_file_names_are_decoded() {
    let latin =
        "(\"TEXT\" \"PLAIN\" (\"CHARSET\" \"iso-8859-1\") NIL NIL \"QUOTED-PRINTABLE\" 7 1 NIL NIL NIL)";
    let hindi = "(\"text\" \"plain\" (\"charset\" \"utf-8\") NIL NIL \"base64\" 24 1 NIL NIL NIL)";
    let mut s = format!("({latin}{hindi}").into_bytes();
    for params in [
        "(\"filename*\" \"utf-8''%E0%A4%AF%E0%A5%8B%E0%A4%9C%E0%A4%A8%E0%A4%BE.pdf\")",
        "(\"filename*0\" \"a long \" \"filename*1\" \"name.pdf\")",
        "(\"filename\" \"=?utf-8?B?4KSv4KWL4KSc4KSo4KS+LnBkZg==?=\")",
        "(\"filename\" {12}\r\na \"b\"(c).pdf)",
        "(\"filename\" \"bill\u{202e}fdp.exe\")",
        "NIL",
    ] {
        s.extend(
            format!("(\"application\" \"pdf\" NIL NIL NIL \"base64\" 90 NIL (\"attachment\" {params}) NIL)")
                .bytes(),
        );
    }
    s.extend(b" \"mixed\" NIL NIL NIL)");
    let mut l = large("", &[("1", "Caf=E9."), ("2", "4KSo4KSu4KS44KWN4KSk4KWH")]);
    l.structure = s;
    let m = one(l).await;
    assert_eq!(m.text, "Café.\n\nनमस्ते");
    let names: Vec<_> = m.attachments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(
        names,
        ["योजना.pdf", "a long name.pdf", "योजना.pdf", "a \"b\"(c).pdf", "billfdp.exe", "attachment"]
    );
    assert!(!incomplete(&m));
}

#[tokio::test]
async fn long_text_is_cut_and_said_to_be_cut() {
    let long = "word ".repeat(TEXT / 5 + 100);
    let s = format!("({}{PDF}{} \"mixed\" NIL NIL NIL)", text("plain", &long), text("plain", "last"));
    let (got, heard) = poll(vec![large(&s, &[("1", &long)])]).await;
    let m = got.unwrap().pop().unwrap();
    assert!(incomplete(&m) && m.text.len() <= TEXT && m.text.len() > TEXT - 10);
    assert_eq!(m.attachments.len(), 1);
    assert!(!heard.iter().any(|c| c.contains("[3]")), "nothing is left to spend on it");

    // Cut inside a tag and inside a letter.
    let page = format!(
        "<p>{}</p><a href=\"https://x.example.test/{}\">z</a>",
        "ब".repeat(TEXT / 3 - 20),
        "y".repeat(200)
    );
    let m = one(large(&text("html", &page), &[("1", &page)])).await;
    assert!(incomplete(&m) && m.text.ends_with('ब') && !m.text.contains("href"));

    // More text parts than are read.
    let s = format!(
        "({} \"mixed\" NIL NIL NIL)",
        text("plain", "").replace(" 0 1", " 4 1").repeat(TEXT_PARTS + 1)
    );
    let paths: Vec<&'static str> = (1..=TEXT_PARTS).map(|n| &*n.to_string().leak()).collect();
    let m = one(large(&s, &paths.iter().map(|p| (*p, "same")).collect::<Vec<_>>())).await;
    assert!(incomplete(&m));
    assert_eq!(m.text.matches("same").count(), TEXT_PARTS);

    // More files than are listed.
    let s = format!("({}{} \"mixed\" NIL NIL NIL)", text("plain", "hi"), PDF.repeat(FILES + 1));
    let m = one(large(&s, &[("1", "hi")])).await;
    assert!(incomplete(&m) && m.attachments.len() == FILES && m.text == "hi");
}

#[tokio::test]
async fn missing_and_malformed_parts_are_said_and_never_hold_up_the_mailbox() {
    let s = format!("({}{PDF}{} \"mixed\" NIL NIL NIL)", text("plain", "one"), text("plain", "three"));
    let parts = [("1", "one"), ("3", "three")];
    let base = large(&s, &parts);
    let with = |f: &dyn Fn(&mut Letter)| {
        let mut l = base.clone();
        f(&mut l);
        l
    };
    let structure = |s: &str| with(&|l| l.structure = s.into());
    let deep = "(".repeat(5000);
    let cases = [
        ("nil", with(&|l| l.nil = vec!["3"]), "one", 1),
        ("refused", with(&|l| l.refuses = vec!["1"]), "three", 1),
        (
            "shorter than promised",
            with(&|l| {
                l.parts.insert("3", b"th".to_vec());
            }),
            "one\n\nth",
            1,
        ),
        ("unknown encoding", structure(&s.replacen("8bit", "x-uuencode", 1)), "three", 1),
        ("a part that is no part", structure(&s.replacen(PDF, "NIL", 1)), "one\n\nthree", 0),
        ("a part without fields", structure(&s.replacen(PDF, "(\"application\")", 1)), "one\n\nthree", 0),
        ("encrypted", structure(&format!("({PDF}{PDF} \"encrypted\" NIL NIL NIL)")), "", 2),
        ("no structure", structure("NIL"), "", 0),
        ("unbalanced", structure("(\"text\" \"plain\""), "", 0),
        ("too deep", structure(&deep), "", 0),
        (
            "too long",
            structure(&format!("({} \"mixed\" NIL NIL NIL)", PDF.repeat(STRUCTURE / PDF.len() + 1))),
            "",
            0,
        ),
        ("not text at all", with(&|l| l.structure = b"(\"\xff\" \xfe)".to_vec()), "", 0),
    ];
    for (case, letter, want, files) in cases {
        // The message after it arrives as usual.
        let next = Letter {
            size: Some(60),
            whole: Some(b"From: b@example.test\r\nSubject: Next\r\n\r\nhello".to_vec()),
            ..Default::default()
        };
        let (got, _) = poll(vec![letter, next]).await;
        let got = got.unwrap_or_else(|e| panic!("{case}: {e:?}"));
        assert_eq!(got.len(), 2, "{case}");
        assert_eq!(got[0].text, want, "{case}");
        assert_eq!(got[0].attachments.len(), files, "{case}");
        assert!(incomplete(&got[0]), "{case}");
        assert_eq!(got[0].from, "meera@example.test", "{case}");
        assert!(got[1].text == "hello" && got[1].meta["body_incomplete"].is_null(), "{case}");
    }
}

#[tokio::test]
async fn size_decides_what_is_read_whole_and_a_wrong_size_does_not_matter() {
    let raw = |s: &str| Some(format!("From: b@example.test\r\nSubject: {s}\r\n\r\n{s}").into_bytes());
    let small = |s: &str| Letter { size: Some(50), whole: raw(s), ..Default::default() };
    let hi = text("plain", "large");
    let unsized_ = Letter { size: None, ..large(&hi, &[("1", "large")]) };
    let lied = Letter { size: Some(50), whole: Some(vec![b'x'; WHOLE + 9]), ..large(&hi, &[("1", "large")]) };
    let gone = Letter { size: Some(9_000_000), ..Default::default() };
    let (got, heard) = poll(vec![small("a"), unsized_, gone, lied, small("b")]).await;
    let got = got.unwrap();
    let ids: Vec<_> = got.iter().map(|m| (m.external_id.as_str(), m.text.as_str())).collect();
    assert_eq!(ids, [("7:1", "a"), ("7:2", "large"), ("7:4", "large"), ("7:5", "b")]);
    assert!(got.iter().all(|m| !incomplete(m)));
    assert_eq!(heard[0], "UID FETCH 1:5 (UID RFC822.SIZE)");
    assert_eq!(heard.iter().filter(|c| c.contains("PEEK[]")).count(), 1, "{heard:?}");

    // Headers that go on for ever cannot show that a person wrote it.
    let mut l = large(&hi, &[("1", "large")]);
    l.head = Some(
        format!("From: b@example.test\r\nX-Pad: {}\r\nList-Id: x\r\n\r\n", "p".repeat(HEADERS)).into_bytes(),
    );
    let m = one(l).await;
    assert!(incomplete(&m) && m.meta["automatic"] == true && m.text == "large");

    // Refused headers are an error, so the place in the mailbox does not move past the message.
    let mut l = large(&hi, &[]);
    l.refuses = vec!["HEADER"];
    assert!(poll(vec![l]).await.0.is_err());
}

#[tokio::test]
async fn a_server_that_sends_far_too_much_is_cut_off() {
    for flood in
        ["* 1 FETCH (UID 1 RFC822.SIZE {99999999999999999999999}\r\n", "* 1 FETCH (UID 1 X {900000000}\r\n"]
    {
        let (near, mut far) = tokio::io::duplex(8192);
        let server = tokio::spawn(async move {
            far.write_all(flood.as_bytes()).await.unwrap();
            far
        });
        let e = read(&mut client(near), 7, 1, 1, "").await.unwrap_err();
        assert_eq!(e.code, Code::Unavailable, "{flood}");
        drop(server.await);
    }
}

#[tokio::test]
async fn a_validity_reset_during_fetch_cannot_file_a_body_under_the_old_uid() {
    let (near, mut far) = tokio::io::duplex(8192);
    far.write_all(
        b"* 1 FETCH (UID 1 RFC822.SIZE 3)\r\na1 OK sizes\r\n\
        * OK [UidValidity 8] replaced\r\n* 1 FETCH (UID 1 BODY[]<0> {3}\r\nnew)\r\na2 OK done\r\n",
    )
    .await
    .unwrap();
    let error = read(&mut client(near), 7, 1, 1, "shop@example.test").await.unwrap_err();
    assert_eq!(error.code, Code::Unavailable);
}
