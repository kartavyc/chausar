//! One scenario's correspondence as a person reads it, kept in docs/verification/playbooks/<id>/
//! by the tests of each finished playbook.

use chausar_market::check::ScenarioResult;

const BY_TEMPLATES: &str = "every message's words come from the playbook's own templates, filled in by \
     code from the records. No model wrote any of them. Where a model was asked (to say what a \
     reply means, or to read names, dates and figures out of one), its answers are scripted in \
     the scenario file, so any words of a model quoted in a message, such as a summary of a \
     dispute, are scripted too.";
/// Where an assistant writes: the note to an employer, and why a job may fit.
const ASSISTANT_WRITES: &str = "the letters come from the playbook's own templates, filled in by code from \
     the records. The assistant writes three things in them: why a job may fit and what may be \
     missing, the note to an employer, and the lines of a CV and its letter. Here no model wrote \
     those either: they are scripted in the scenario file, as is what each reply was taken to mean. \
     They show what code lets through, not how well a model writes.";

/// One scenario's correspondence as a person reads it.
#[allow(dead_code)]
pub fn written(s: &ScenarioResult) -> String {
    written_by(s, BY_TEMPLATES)
}

fn written_by(s: &ScenarioResult, who_wrote: &str) -> String {
    let mut out = format!(
        "# {}\n\nScenario `{}` ({}), {} steps passed. Every message below left a stand-in mailbox in the \
         playbook check; nothing was sent to anyone real.\n\n\
         Who wrote what: {who_wrote} Every approval and every choice was made by the scenario in \
         place of the owner; that is a test, not the owner's yes.\n",
        s.title, s.id, s.file, s.passed
    );
    if s.transcript.is_empty() {
        out.push_str("\nNothing was sent.\n");
    }
    for t in &s.transcript {
        let subject = t.subject.as_deref().unwrap_or("(no subject)");
        // Each consent question gets a fresh code. Keep the words and verify the code's format
        // before replacing it in the example correspondence.
        let subject = match subject.strip_suffix(']').and_then(|x| x.rsplit_once(" [")) {
            Some((title, code))
                if title.starts_with("May this go to ")
                    && title.ends_with(" in your name?")
                    && code.len() == 12
                    && code.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) =>
            {
                format!("{title} [question code]")
            }
            _ => subject.to_owned(),
        };
        out.push_str(&format!(
            "\n---\n\n## {}. {}\n\n- Story date: {}\n- To: {}{}\n- From: {}\n- About: {}\n- Purpose: {}\n- Prepared by: {}\n- Released by: {}\n{}\n{}\n",
            t.n,
            subject,
            t.at,
            t.to,
            match (&t.channel, &t.template) {
                (Some(c), Some(n)) => format!(" by {c}, approved template {n}"),
                (Some(c), None) => format!(" by {c}"),
                _ => String::new(),
            },
            t.from.clone().unwrap_or_else(|| "-".into()),
            t.about.clone().unwrap_or_else(|| "-".into()),
            t.purpose.clone().unwrap_or_else(|| "-".into()),
            t.prepared_by.clone().unwrap_or_else(|| "-".into()),
            t.released_by,
            if t.files.is_empty() { String::new() } else { format!("- Attached: {}\n", t.files.join(", ")) },
            t.text.trim_end().lines().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n"),
        ));
    }
    out
}

/// Writes each scenario's correspondence under docs/verification/playbooks/<id>/ with
/// `CHAUSAR_BLESS=1`; otherwise names the files whose words changed.
#[allow(dead_code)]
pub fn changed(id: &str, scenarios: &[ScenarioResult]) -> Vec<String> {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/verification/playbooks")
        .join(id);
    let bless = std::env::var("CHAUSAR_BLESS").is_ok();
    let mut differ = vec![];
    for s in scenarios {
        let path = dir.join(format!("{}.md", s.id));
        let now = written_by(s, if id == "job-search-service" { ASSISTANT_WRITES } else { BY_TEMPLATES });
        if bless {
            std::fs::create_dir_all(&dir).expect("verification folder");
            std::fs::write(&path, &now).expect("write the correspondence");
        } else if std::fs::read_to_string(&path).ok().map(|o| letters(&o)) != Some(letters(&now)) {
            differ.push(path.display().to_string());
        }
    }
    differ
}

/// The letters of one story without their number, their day and the step that let them go, in one fixed order. Several letters to one person are
/// spread over the days, and which of them goes first is not fixed; what they say is. The days are the scenarios' own
/// steps to check.
fn letters(story: &str) -> Vec<String> {
    let mut l: Vec<String> = story
        .split("\n---\n\n## ")
        .enumerate()
        .map(|(n, part)| {
            let part = if n == 0 { part } else { part.split_once(". ").map_or(part, |(_, rest)| rest) };
            part.lines()
                .filter(|l| !l.starts_with("- Story date: "))
                // "step 12: the scenario approved ...": which step let a spread letter go follows its day.
                .map(|l| {
                    if l.starts_with("- Released by: ") {
                        l.chars().filter(|c| !c.is_ascii_digit()).collect()
                    } else if l.starts_with("- Attached: ") {
                        // "CV v1 1f0cf54b.pdf": the fingerprint in a paper's file name is new in every run.
                        l.split(' ')
                            .map(|w| match w.split_once('.') {
                                Some((f, rest))
                                    if f.len() == 8 && f.chars().all(|c| c.is_ascii_hexdigit()) =>
                                {
                                    format!("*.{rest}")
                                }
                                _ => w.to_string(),
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                    } else {
                        l.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect();
    l.sort();
    l
}
