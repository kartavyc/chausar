//! What the owner reads before a dashboard is shared, kept on a schedule or watched
//! (docs/design/what-a-yes-covers.md): every name and number on the page that leaves, who can read
//! it, what then runs by itself and what it raises. Read from the dashboard as it is.

use crate::store::{self, Alert, Dashboard};
use crate::{AlertIn, Publish, Schedule, preview, sharing};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Code, Ctx, Error, Result, op::parse};
use rusqlite::OptionalExtension;
use serde_json::Value;

/// The page's words as a reader sees them, one line per heading, row or figure: from the very
/// HTML that is published, so nothing on it is left out.
pub fn words(html: &str) -> String {
    let body = html.split_once("<body>").map_or(html, |(_, b)| b);
    // The private reader panel is in the body. Keep its page names, leaving out
    // only the fixed application stylesheet and script, never report text.
    let body = body
        .replace(&format!("<style>{}</style>", crate::reader_state::STYLES), "")
        .replace(&format!("<script>{}</script>", crate::reader_state::SCRIPT), "");
    let (mut out, mut tag, mut in_tag) = (String::new(), String::new(), false);
    for ch in body.chars() {
        match (in_tag, ch) {
            (false, '<') => (in_tag, tag) = (true, String::new()),
            (false, c) => out.push(c),
            (true, '>') => {
                in_tag = false;
                let closing = tag.starts_with('/');
                let name: String = tag
                    .trim_start_matches('/')
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect::<String>()
                    .to_ascii_lowercase();
                let line_start = out.is_empty() || out.ends_with('\n');
                match name.as_str() {
                    "h1" | "h2" | "h3" | "p" | "tr" | "div" | "section" | "table" | "small" | "pre"
                        if closing =>
                    {
                        out.push('\n')
                    }
                    "td" | "th" if !closing && !line_start => out.push_str(" | "),
                    "span" if !closing && !line_start => out.push(' '),
                    _ => {}
                }
            }
            (true, c) => tag.push(c),
        }
    }
    let out = out
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    out.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty() && l != "|")
        .collect::<Vec<_>>()
        .join("\n")
}

fn dashboard(c: &Ctx, id: &str) -> Result<(String, Dashboard)> {
    let ws = c.workspace()?.to_string();
    let d = c.read(|db| crate::reviewers::read(c, db, id))?;
    Ok((ws, d))
}

/// `dashboards.publish`: the page that goes out, every name and number on it, who can read it,
/// and that it does not change afterwards. Refused when the page is not the one that was previewed.
pub async fn publish(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: Publish = parse(v)?;
    sharing::check(&c, i.protection)?;
    let (_, d) = dashboard(&c, &i.id)?;
    crate::reviewers::publishable(&d)?;
    let crate::Rendered { html, content, .. } =
        preview(&c, &d, i.protection, i.language, crate::Stamp::Omit).await?;
    c.read(|db| crate::reviewers::publishable(&crate::reviewers::read(&c, db, &i.id)?))?;
    if content != i.content {
        return Err(Error::conflict(
            "This dashboard changed since it was shown for sharing, so it is not published.",
        )
        .recovery("Look at it again, then share what you see."));
    }
    let open: i64 = c.read(|db| {
        Ok(db.query_row(
            "SELECT count(*) FROM dashboard_shares WHERE dashboard_id=? AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>?)",
            rusqlite::params![d.id, c.k.now()],
            |r| r.get(0),
        )?)
    })?;
    if (i.protection.is_some() && open > 0) || d.protected_until.is_some() {
        return Err(Error::conflict("This page already has a link. Stop sharing before making another one."));
    }
    let html = sharing::with_reader(html, &crate::reader_state::targets(&d.pages)?, None);
    let mut out = vec![
        Shown::new("The dashboard", d.title.clone()),
        // The same words as AUDIENCE, written here so they are said in the owner's language.
        Shown::new(
            "Who can read it",
            "Anyone who has the link can see this page, without signing in, until you close the link. It keeps these numbers and does not update.",
        ),
        Shown::new("On the page", words(&html)),
    ];
    if let Some(p) = i.protection {
        out[1] = Shown::new("Who can read it", p.audience());
    }
    if open > 0 {
        out.push(Shown::new(
            "Already shared",
            format!("{open} links to this dashboard are open now. They stay open."),
        ));
    }
    out.push(Shown::new(
        "After your yes",
        "A new link is made and shown to you once. The page keeps exactly these numbers and the time it was made. You can close every link to it at any time.",
    ));
    out.push(Shown::new("Not shared", "Nothing else of this workspace: no other page, record or file."));
    Ok(out)
}

fn widget_title(d: &Dashboard, id: &str) -> Option<String> {
    d.pages.iter().flat_map(|p| &p.widgets).find(|w| w.id == id).map(|w| w.title.clone())
}
/// An alert in words: what it watches and the line it crosses.
fn crosses(d: &Dashboard, a: &Alert) -> Shown {
    let what = widget_title(d, &a.widget_id).unwrap_or_else(|| a.widget_id.clone());
    let what = crate::watch::label(a, what);
    let v = crate::watch::display(a, a.value);
    match a.op.as_str() {
        "gt" => Shown::new("Raises a notice", format!("When \"{what}\" is more than {v}")),
        "gte" => Shown::new("Raises a notice", format!("When \"{what}\" is {v} or more")),
        "lt" => Shown::new("Raises a notice", format!("When \"{what}\" is less than {v}")),
        "lte" => Shown::new("Raises a notice", format!("When \"{what}\" is {v} or less")),
        _ => Shown::new("Raises a notice", format!("When \"{what}\" is exactly {v}")),
    }
}
fn kept_now(s: Option<&str>) -> Shown {
    match s {
        Some("daily") => Shown::new("Keeps its numbers now", "Every day"),
        Some("weekly") => Shown::new("Keeps its numbers now", "Every week"),
        _ => Shown::new("Keeps its numbers now", "Only when somebody asks"),
    }
}

/// `dashboards.schedule`: how often its numbers are kept from now on, from what, and what each time
/// raises.
pub async fn schedule(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: Schedule = parse(v)?;
    let (ws, d) = dashboard(&c, &i.id)?;
    if let Some(s) = i.every.as_deref()
        && !matches!(s, "daily" | "weekly")
    {
        return Err(Error::invalid("Snapshots can be daily or weekly."));
    }
    let mut out = vec![Shown::new("The dashboard", d.title.clone()), kept_now(d.schedule.as_deref())];
    out.push(match i.every.as_deref() {
        Some("daily") => Shown::new("From your yes", "Every day"),
        Some(_) => Shown::new("From your yes", "Every week"),
        None => Shown::new("From your yes", "Only when somebody asks"),
    });
    if i.every.is_none() {
        out.push(Shown::new(
            "After your yes",
            "Its numbers are no longer kept by themselves. What was kept stays.",
        ));
        return Ok(out);
    }
    let widgets: Vec<String> = d.pages.iter().flat_map(|p| &p.widgets).map(|w| w.title.clone()).collect();
    out.push(Shown::new(
        "Each time",
        format!("Every figure on it is worked out and kept here: {}", widgets.join("; ")),
    ));
    let alerts = c.read(|db| store::alerts(db, &ws, &d.id))?;
    for a in alerts.iter().filter(|a| a.enabled) {
        out.push(Shown::new("Alert", a.title.clone()));
        out.push(crosses(&d, a));
    }
    out.push(Shown::new(
        "After your yes",
        "It runs by itself from now on, until it is stopped. The numbers stay in Chausar; nothing is sent or shared.",
    ));
    Ok(out)
}

/// `dashboards.alert_save`: the number watched, the line, what it raises, and when it is looked at;
/// a change to an alert from what to what.
pub async fn alert_save(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: AlertIn = parse(v)?;
    let (ws, d) = dashboard(&c, &i.id)?;
    let a = &i.alert;
    crate::watch::encode(a)?;
    if widget_title(&d, &a.widget_id).is_none() {
        return Err(Error::invalid("That widget is not on this dashboard."));
    }
    if !matches!(a.op.as_str(), "gt" | "gte" | "lt" | "lte" | "eq") {
        return Err(Error::invalid("Compare with gt, gte, lt, lte or eq."));
    }
    let lines = |a: &Alert| {
        vec![
            Shown::new("Alert", a.title.clone()),
            crosses(&d, a),
            match a.enabled {
                true => Shown::new("It is", "On"),
                false => Shown::new("It is", "Off, so it raises nothing"),
            },
        ]
    };
    let mut out = vec![Shown::new("The dashboard", d.title.clone())];
    let was: Option<Alert> = match a.id.is_empty() {
        true => None,
        false => {
            let owner: Option<(String, String)> = c.read(|db| {
                Ok(db
                    .query_row(
                        "SELECT dashboard_id, workspace_id FROM dashboard_alerts WHERE id=?",
                        [&a.id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?)
            })?;
            match owner {
                Some((dash, w)) if dash != d.id || w != ws => {
                    return Err(Error::new(Code::InvalidInput, "That alert watches another dashboard."));
                }
                Some(_) => c.read(|db| store::alerts(db, &ws, &d.id))?.into_iter().find(|x| x.id == a.id),
                None => None,
            }
        }
    };
    match &was {
        Some(w) => out.extend(chausar_kernel::shown::compared(&lines(w), lines(a))),
        None => out.extend(lines(a)),
    }
    out.push(Shown::new("Money", "A sum of money is compared in its smallest unit, such as paise or cents."));
    out.push(match d.schedule.as_deref() {
        Some("daily") => Shown::new("Looked at", "Every day, when its numbers are kept"),
        Some(_) => Shown::new("Looked at", "Every week, when its numbers are kept"),
        None => {
            Shown::new("Looked at", "Only when somebody keeps its numbers: they are not kept on a schedule.")
        }
    });
    out.push(Shown::new(
        "After your yes",
        "When the line is crossed, a notice is raised in Chausar. Nothing is sent.",
    ));
    Ok(out)
}
