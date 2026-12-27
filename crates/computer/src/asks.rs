//! The question for a send from an app, and the last look right before the press (finding 56): what
//! the app itself says near the control, read again just before it is pressed, and what cannot be
//! read said so.

use crate::judge;
use crate::ops::{ActIn, aimed, blocking, do_of, keys_spoken, native};
use crate::platform::Node;
use crate::verdict::menu_for;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Code, Ctx, Error, Result};
use serde_json::{Value, json};

const NEAR_MAX: usize = 40;
const TREE_MAX: usize = 4000;

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

fn text_of(n: &Node) -> String {
    n.value
        .clone()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| n.title.clone())
        .or_else(|| n.description.clone())
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The words the app shows around the control: the static texts in the nearest part of the window
/// that has any, which a person looking at the control would read with it.
fn near(tree: &[Node], r: &str) -> Vec<String> {
    let Some(at) = tree.iter().position(|n| n.r#ref == r) else { return vec![] };
    let texts = |lo: usize, hi: usize| -> Vec<String> {
        tree[lo..hi]
            .iter()
            .enumerate()
            .filter(|(i, n)| lo + i != at && n.role.contains("StaticText"))
            .map(|(_, n)| text_of(n))
            .filter(|t| !t.is_empty())
            .collect()
    };
    let (mut depth, mut from) = (tree[at].depth, at);
    while depth > 0 {
        let Some(up) = tree[..from].iter().rposition(|n| n.depth < depth) else { break };
        let end =
            tree[up + 1..].iter().position(|n| n.depth <= tree[up].depth).map_or(tree.len(), |e| up + 1 + e);
        let found = texts(up + 1, end);
        if !found.is_empty() {
            return found;
        }
        (depth, from) = (tree[up].depth, up);
    }
    texts(0, tree.len())
}

fn recipient(label: &str) -> bool {
    let l = label.to_lowercase();
    ["to", "cc", "bcc", "recipient", "email", "phone", "send to", "channel", "audience"]
        .iter()
        .any(|w| l == *w || l.starts_with(&format!("{w} ")) || l.ends_with(&format!(" {w}")))
}

/// What the owner reads: the app and window, what is pressed, the text that leaves, who it reaches,
/// the other fields, what the app says near the control, and what could not be read.
pub async fn read(c: &Ctx, i: &ActIn, kind: &str) -> Result<Vec<Shown>> {
    let n = native(c)?;
    let access = crate::desktop::Access::start(c)?;
    access.require(c, Some(i.pid), None)?;
    crate::task::action(c, kind, i)?;
    let pid = i.pid;
    let app = crate::task::apps(c, n.clone(), Some(pid)).await?.into_iter().find(|a| a.pid == pid);
    let Some(app) = app else {
        return Ok(vec![Shown::new("App", "The app could not be found, so what it says is not known.")]);
    };
    let n2 = n.clone();
    let titles: Vec<String> = blocking(move || n2.0.windows())
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|w| w.pid == pid)
        .filter_map(|w| w.title)
        .filter(|t| !t.is_empty())
        .collect();
    let node = aimed(&n, i, kind).await.ok().flatten();
    let n2 = n.clone();
    let tree = blocking(move || n2.0.tree(pid, TREE_MAX)).await.unwrap_or_default();
    let mut out = vec![
        Shown::new("App", format!("{} on this computer", app.name)),
        Shown::new(
            "Window",
            if titles.is_empty() { "No window title could be read.".to_string() } else { titles.join("; ") },
        ),
    ];
    let name = node.as_ref().map(judge::label).filter(|s| !s.is_empty());
    let does = match kind {
        "key" => format!("Press {} in {}", keys_spoken(i), app.name),
        "type" => format!("Type {}", cut(i.text.as_deref().unwrap_or(""), 300)),
        "menu" => format!("Choose {} in the menus of {}", i.path.clone().unwrap_or_default(), app.name),
        _ => "Press".to_string(),
    };
    out.push(Shown::new("Does", does));
    if kind == "key"
        && let Ok(c) = crate::keys::parse(i.key.as_deref().unwrap_or(""))
    {
        // What the app's own menu says these keys do, and what a paste would put in.
        let n2 = n.clone();
        let menus = blocking(move || n2.0.menus(pid)).await.unwrap_or_default();
        out.push(Shown::new(
            "The app calls it",
            match menu_for(&menus, &c) {
                Some(m) => m.path.join(" > "),
                None => "No menu command of the app has these keys.".to_string(),
            },
        ));
        if c.key == "v" && c.mods.contains(&crate::keys::Mod::Cmd) {
            let n2 = n.clone();
            out.push(Shown::new(
                "Pasted text",
                match blocking(move || n2.0.clipboard_text()).await {
                    Ok(Some(t)) => cut(&t, 2000),
                    Ok(None) => "The clipboard holds no text.".to_string(),
                    Err(_) => "The clipboard could not be read, so it is not known what would be pasted."
                        .to_string(),
                },
            ));
        }
    }
    out.push(Shown::new(
        "Control",
        match &name {
            Some(nm) => nm.clone(),
            None if node.is_some() => "A control with no name.".to_string(),
            None => "The control could not be read.".to_string(),
        },
    ));
    let mut unread: Vec<String> = vec![];
    match &node {
        Some(nd) => {
            let value = nd.value.clone().unwrap_or_default();
            let typed = i.text.clone().unwrap_or_default();
            let fields = judge::form_of(&tree, &nd.r#ref);
            // What leaves: what is typed, the control's own text, or the message written beside a button.
            let written: Vec<String> = fields
                .iter()
                .filter(|f| {
                    f.role == "AXTextArea"
                        || ["message", "body", "text", "comment", "reply", "subject"]
                            .iter()
                            .any(|w| judge::label(f).to_lowercase().contains(w))
                })
                .filter_map(|f| f.value.clone())
                .filter(|v| !v.trim().is_empty())
                .collect();
            let text = if !typed.is_empty() {
                typed
            } else if !value.trim().is_empty() {
                value
            } else {
                written.join("\n\n")
            };
            out.push(Shown::new(
                "Text",
                if text.trim().is_empty() {
                    "No text could be read in the control.".to_string()
                } else {
                    text
                },
            ));
            let line = |f: &&Node| {
                let l = judge::label(f);
                // What a password field holds is never read into a question.
                let v = if crate::keys::secret(f) {
                    "(a password field: what it holds is not read)".to_string()
                } else {
                    cut(f.value.as_deref().unwrap_or(""), 2000)
                };
                format!("{} = {v}", if l.is_empty() { f.role.clone() } else { l })
            };
            let to: Vec<String> = fields.iter().filter(|f| recipient(&judge::label(f))).map(line).collect();
            out.push(Shown::new(
                "To",
                if to.is_empty() {
                    "No recipient could be read in this app.".to_string()
                } else {
                    to.join("\n")
                },
            ));
            out.push(Shown::new(
                "Fields",
                if fields.is_empty() {
                    "None.".to_string()
                } else {
                    fields.iter().map(line).collect::<Vec<_>>().join("\n")
                },
            ));
            let words = near(&tree, &nd.r#ref);
            if words.is_empty() {
                unread.push("no text near the control could be read".into());
            } else {
                let mut w: Vec<String> = words.iter().take(NEAR_MAX).map(|t| cut(t, 300)).collect();
                if words.len() > NEAR_MAX {
                    w.push(format!("and {} more", words.len() - NEAR_MAX));
                }
                out.push(Shown::new("Near the control", w.join("\n")));
            }
        }
        None => unread.push("the control could not be read".into()),
    }
    if tree.len() >= TREE_MAX {
        unread.push(format!("the window holds more than {TREE_MAX} controls and only the first were read"));
    }
    if tree.is_empty() {
        unread.push("the app did not say what is in its window".into());
    }
    if !unread.is_empty() {
        out.push(Shown::new(
            "Not read",
            format!(
                "What this app says could not be fully read: {}. It is not known what this will send.",
                unread.join("; ")
            ),
        ));
    }
    out.push(Shown::new("Reach", format!("It acts inside {} with the accounts that are signed in there. Chausar does not see where it goes.", app.name)));
    access.check(c)?;
    crate::task::after_read(c).await?;
    Ok(out)
}

pub async fn shown_for(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let mut i: ActIn = serde_json::from_value(v.clone())
        .map_err(|e| Error::invalid(format!("That is not a press in an app: {e}")))?;
    crate::desktop::Access::start(&c)?.resolve(&mut i.r#ref)?;
    read(&c, &i, do_of(&v)).await
}

/// How what was read differs from what is there now, from what to what.
pub fn difference(agreed: &[Shown], now: &[Shown]) -> Option<String> {
    for a in agreed {
        match now.iter().find(|n| n.label == a.label) {
            Some(n) if n.text == a.text => {}
            Some(n) => {
                return Some(format!(
                    "{} was \"{}\" and is now \"{}\"",
                    a.label,
                    cut(&a.text, 120),
                    cut(&n.text, 120)
                ));
            }
            None => return Some(format!("{} was \"{}\" and is gone", a.label, cut(&a.text, 120))),
        }
    }
    now.iter()
        .find(|n| !agreed.iter().any(|a| a.label == n.label))
        .map(|n| format!("{} is now \"{}\"", n.label, cut(&n.text, 120)))
}

/// The last look, right before the press and after everything else: what the app says is what the
/// owner read, or what it said when the call began when nobody was asked.
pub async fn still(c: &Ctx, i: &ActIn, kind: &str, began: &[Shown]) -> Result<()> {
    let agreed = match c.agreed()? {
        Some(f) if !f.shown.is_empty() => f.shown,
        _ => began.to_vec(),
    };
    let now = read(c, i, kind).await?;
    if let Some(d) = difference(&agreed, &now) {
        return Err(Error::new(
            Code::Conflict,
            format!("The app changed after it was read: {d}. Nothing was pressed."),
        )
        .recovery("Read the app again, and ask again for what it says now."));
    }
    Ok(())
}

/// The question for an action op called directly: as `shown_for`, for this kind of action.
type Asking = std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<Shown>>> + Send>>;

pub fn shown_as(kind: &'static str) -> impl Fn(Ctx, Value) -> Asking + Send + Sync + 'static {
    move |c, mut v| {
        Box::pin(async move {
            let menu =
                v.get("path").is_some_and(|p| !p.is_null()) && v.get("ref").is_none_or(|r| r.is_null());
            v["do"] = json!(if kind == "press" && menu { "menu" } else { kind });
            shown_for(c, v).await
        })
    }
}
