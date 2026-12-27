//! The question for a command or a terminal, and the last look right before it starts (finding 57).

use super::{Confinement, command, reach};
use crate::blocking;
use crate::ops::{cwd, store, wants_of};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Code, Ctx, Error, Result};
use serde_json::Value;
use std::path::PathBuf;

fn runs_words(c: &Ctx, w: &reach::Wants) -> String {
    match reach::confinement(&c.actor, w) {
        Confinement::None if reach::as_person(&c.actor) => "As you: it can reach everything you can".into(),
        Confinement::None => {
            "Not confined: this computer cannot confine commands, so it could reach anything you can".into()
        }
        Confinement::Widened => {
            "Confined to this workspace's folders and a private temporary folder, with the access below"
                .into()
        }
        Confinement::Confined => "Confined to this workspace's folders and a private temporary folder".into(),
    }
}

fn reach_words(w: &reach::Wants) -> String {
    if !w.more() {
        return "Nothing beyond this workspace's folders; no network".into();
    }
    let mut parts = vec![];
    if w.network {
        parts.push("the internet and devices on your network".to_string());
    }
    if !w.folders.is_empty() {
        parts.push(format!("these folders: {}", w.folders.join(", ")));
    }
    let why = w.why.as_deref().map(|y| format!(". It says: \"{}\"", y.trim())).unwrap_or_default();
    format!("{}{why}", parts.join(" and "))
}

/// What a command line names and starts, read now.
async fn read_for(c: &Ctx, v: &Value) -> Result<(command::Reading, PathBuf, String, reach::Wants)> {
    let command_line = v.get("command").and_then(Value::as_str).unwrap_or("").to_string();
    let w = wants_of(v);
    let (s, ws) = (store(c), c.workspace()?.to_string());
    let (disk, folder) = cwd(&s, &ws, v.get("cwd").and_then(Value::as_str))?;
    let mut readable: Vec<PathBuf> = {
        let r = s.roots(&ws)?;
        let mut all = vec![r.files];
        all.extend(r.linked.into_iter().map(|(_, p)| p));
        all
    };
    readable.extend(w.folders.iter().map(PathBuf::from));
    let d2 = disk.clone();
    let reading = blocking(move || {
        let mut r = command::Reading::read(&command_line, &command::Ground { cwd: &d2, readable: &readable });
        r.held = Some(super::held::of(&d2));
        Ok(r)
    })
    .await?;
    Ok((reading, disk, folder, w))
}

/// Everything a command that is agreed to must find as it was shown: the folder it runs in and every
/// file the question shows, wherever it is (finding 84).
pub async fn places(c: &Ctx, v: &Value) -> Result<Vec<PathBuf>> {
    let (r, disk, _, _) = read_for(c, v).await?;
    let mut all = vec![disk];
    all.extend(r.files.iter().filter_map(|f| f.path.clone()));
    Ok(all)
}

/// What a command line names and starts, and everything else a person reads before agreeing.
pub async fn run(c: &Ctx, v: &Value) -> Result<Vec<Shown>> {
    let command_line = v.get("command").and_then(Value::as_str).unwrap_or("").to_string();
    let (reading, disk, folder, w) = read_for(c, v).await?;
    let mut shown =
        command::shown(&command_line, &folder, &runs_words(c, &w), &reach_words(&w), w.more(), &reading);
    // A command that reaches beyond the workspace goes on reading while it runs: nothing else an
    // agent does in this folder starts until it ends, so it reads what is shown here (finding 79).
    if w.more() && !reach::as_person(&c.actor) {
        shown.push(Shown::new(
            "While it runs",
            "Other commands and file changes by agents in this folder, and in every file shown above, wait until it has finished, so it reads what is shown here to the end. Changes you make yourself are not held back.",
        ));
        // An older command of an agent that is still running here would go on writing: this one does
        // not start while it runs.
        let mut spots = vec![disk];
        spots.extend(reading.files.iter().filter_map(|f| f.path.clone()));
        let older = super::busy::running_near(c, &spots)?;
        if !older.is_empty() {
            shown.push(Shown::new(
                "Already running here",
                format!(
                    "{}. This command does not start while they run: stop them first, or answer when they have finished.",
                    older.join("; ")
                ),
            ));
        }
    }
    Ok(shown)
}

/// What opening a terminal lets happen: a shell is a command line written later.
pub async fn open(c: &Ctx, v: &Value) -> Result<Vec<Shown>> {
    let w = wants_of(v);
    let (s, ws) = (store(c), c.workspace()?.to_string());
    let (_, folder) = cwd(&s, &ws, v.get("cwd").and_then(Value::as_str))?;
    Ok(vec![
        Shown::new(
            "Terminal",
            "An interactive shell. Whatever is typed into it later runs with the access below; it is not shown now.",
        ),
        Shown::new("Folder", if folder.is_empty() { "Files".to_string() } else { folder }),
        Shown::new("Runs", runs_words(c, &w)),
        Shown::new("Reach", reach_words(&w)),
    ])
}

/// Right before it starts: when the owner agreed to a command, every file it names or starts, and
/// all else they read, is as they read it, or nothing starts.
pub async fn still(c: &Ctx, v: &Value, terminal: bool) -> Result<()> {
    if let Some(f) = c.agreed()?
        && !f.shown.is_empty()
    {
        let now = if terminal { open(c, v).await? } else { run(c, v).await? };
        if let Some(d) = command::difference(&f.shown, &now) {
            return Err(Error::new(
                Code::Conflict,
                format!("This changed after you agreed: {d}. Nothing was started."),
            )
            .recovery("Read what it says now, and answer that."));
        }
    }
    c.before_acting()
}
