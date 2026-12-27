//! What the owner reads about a command, and how it differs from what is there at the start.

use super::command::{Reading, Role};
use chausar_kernel::shown::Shown;

/// A script is shown in full up to this size; a longer one is tied to the yes by its digest.
const TEXT_MAX: usize = 64 * 1024;

/// What the owner reads, in this order: the command as written, where it runs and with what reach,
/// every file it names or starts (a script with its text), and what could not be followed.
pub fn shown(
    command: &str,
    folder: &str,
    runs: &str,
    reach: &str,
    more_reach: bool,
    r: &Reading,
) -> Vec<Shown> {
    let mut out = vec![];
    // What is not known, with the internet or other folders in reach, comes before all else.
    if more_reach && (!r.notes.is_empty() || r.held.as_ref().is_some_and(|h| !h.whole)) {
        out.push(Shown::new(
            "Not known",
            format!(
                "Not everything this command starts is known, and it can reach {reach}. Read what is not known below before you agree."
            ),
        ));
    }
    out.extend([
        Shown::new("Command", command),
        Shown::new("Folder", if folder.is_empty() { "Files".to_string() } else { folder.to_string() }),
        Shown::new("Runs", runs),
        Shown::new("Reach", reach),
    ]);
    for f in &r.files {
        out.push(match f.role {
            Role::Program if f.sha.is_empty() => {
                Shown::new("Program", format!("{} (part of this computer, not read)", f.name))
            }
            Role::Program | Role::Script => {
                let label = if f.role == Role::Program {
                    format!("Program {}", f.name)
                } else {
                    format!("Script {}", f.name)
                };
                let text = match &f.text {
                    Some(t) if t.len() <= TEXT_MAX => t.clone(),
                    _ => format!("{} bytes, too long to show here; it is tied to your yes whole", f.bytes),
                };
                Shown { digest: Some(f.sha.clone()), ..Shown::new(label, text) }
            }
            Role::Code => Shown {
                digest: Some(f.sha.clone()),
                ..Shown::new("Code", f.text.clone().unwrap_or_default())
            },
            Role::File => Shown { label: "File".into(), ..Shown::file(&f.name, f.bytes, &f.sha) },
        });
    }
    if let Some(h) = &r.held {
        out.push(Shown {
            digest: Some(h.sha.clone()),
            ..Shown::new(
                "Folder contents",
                if h.whole {
                    format!(
                        "{} files, {} bytes in the folder this runs in. If any file there differs when it starts, nothing starts.",
                        h.files, h.bytes
                    )
                } else {
                    format!(
                        "More than {} files or too many bytes to look at in the folder this runs in: only part of it is tied to your yes.",
                        h.files.min(5_000)
                    )
                },
            )
        });
    }
    if r.files.is_empty() && r.notes.is_empty() {
        out.push(Shown::new("Files it names", "No file the command line names could be found."));
    }
    if !r.notes.is_empty() {
        out.push(Shown::new(
            "Not shown",
            format!(
                "This can start other programs that are not shown: {}.",
                r.notes.iter().cloned().collect::<Vec<_>>().join("; ")
            ),
        ));
    }
    out
}

/// How what was read differs from what is there now, from what to what; `None` when it is the same.
pub fn difference(agreed: &[Shown], now: &[Shown]) -> Option<String> {
    let cut = |s: &str| {
        if s.chars().count() <= 120 {
            s.to_string()
        } else {
            format!("{}…", s.chars().take(120).collect::<String>())
        }
    };
    for a in agreed {
        if a.label == "Folder contents" && now.iter().any(|n| n.label == a.label && n.digest != a.digest) {
            return Some("a file in the folder this runs in is not as it was when you read it".to_string());
        }
        match now.iter().find(|n| n.label == a.label) {
            Some(n) if n.text == a.text && n.digest == a.digest => {}
            Some(n) if n.text == a.text => return Some(format!("{} changed", a.label)),
            Some(n) => {
                return Some(format!("{} was \"{}\" and is now \"{}\"", a.label, cut(&a.text), cut(&n.text)));
            }
            None => return Some(format!("{} was \"{}\" and is gone", a.label, cut(&a.text))),
        }
    }
    now.iter()
        .find(|n| !agreed.iter().any(|a| a.label == n.label))
        .map(|n| format!("{} is now \"{}\"", n.label, cut(&n.text)))
}
