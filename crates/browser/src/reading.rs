//! Reading the page for the question before a send, a publication or a payment (safety finding 51):
//! the live half of `agreement`. Looks at the part of the page around the control, never acts on it.

use crate::agreement::{self, ACTIVITY, Reading};
use crate::hub::{LiveTab, NodeRef};
use crate::ops::{ConsequentialIn, aimed, control_of, drive, site};
use crate::page;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Ctx, Facts};
use serde_json::Value;

/// What the page says, as the owner reads it.
pub struct Look {
    pub reading: Reading,
    pub(crate) quote: chausar_kernel::Result<Option<chausar_kernel::Money>>,
    pub shown: Vec<Shown>,
    /// Over everything the yes is tied to on the page, apart from the count of acts.
    pub digest: String,
}

async fn read(t: &LiveTab, el: Option<&NodeRef>) -> Option<Reading> {
    // A page that is showing a dialog cannot be run anything in until it is answered: what is asked
    // is the dialog's own words.
    let dialog = t.dialog.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(d) = dialog {
        return Some(Reading {
            scope: "the dialog".into(),
            pieces: vec![agreement::Piece {
                text: d.message.clone(),
                seen: true,
                why: String::new(),
                block: 1,
            }],
            page: vec![agreement::Piece { text: d.message, seen: true, why: String::new(), block: 1 }],
            ..Default::default()
        });
    }
    let v = match el {
        Some(n) => page::on(t, n, agreement::SCRIPT, vec![]).await.ok()?,
        None => page::eval(t, &format!("({}).call(null)", agreement::SCRIPT)).await.ok()?,
    };
    serde_json::from_str(v.as_str()?).ok()
}

/// Look at the page around `el` now.
pub async fn look_at(t: &LiveTab, el: Option<&NodeRef>, verb: &str, pays: bool) -> Option<Look> {
    let reading = read(t, el).await?;
    let control = control_of(t, el).await;
    let (url, _) = page::location(t).await.ok()?;
    let name = control.as_ref().map_or("a control with no name".to_string(), |c| {
        if c.name.is_empty() { "a control with no name".into() } else { format!("\"{}\"", c.name) }
    });
    let host = control.as_ref().map_or_else(|| site(&url), |c| c.host.clone());
    let (shown, quote) =
        agreement::review(verb, pays, &name, &host, &reading, ACTIVITY.count(&t.profile_id, &url));
    let digest = crate::ops::content_hash(
        &shown
            .iter()
            .filter(|s| s.label != "Before the press")
            .flat_map(|s| [s.label.as_str(), s.text.as_str(), s.digest.as_deref().unwrap_or("")])
            .collect::<Vec<_>>(),
    );
    Some(Look { reading, quote, shown, digest })
}

/// The look for a call to `browser.send`, `.publish` or `.pay`, from its input.
pub async fn look_for(c: &Ctx, v: &Value, verb: &str, pays: bool) -> Option<Look> {
    let i: ConsequentialIn = serde_json::from_value(v.clone()).ok()?;
    let (_, t) = drive(c, &i.tab).await.ok()?;
    // A ref gone stale (the page was reloaded) is read as the page as a whole, so that what changed
    // can still be said.
    let el = aimed(c, &t, &i.action).await.ok().flatten();
    let look = look_at(&t, el.as_ref(), verb, pays).await?;
    crate::checkout::check(c, &t).await.ok()?;
    Some(look)
}

/// What the owner reads: everything the page itself says is being agreed to.
pub async fn shown_for(c: Ctx, v: Value, verb: &'static str, pays: bool) -> Vec<Shown> {
    match look_for(&c, &v, verb, pays).await {
        Some(l) => l.shown,
        None => vec![Shown::new(
            "Page",
            "The page could not be looked at, so what it says is not known. It is not known what this will do.",
        )],
    }
}

/// A payment on a web page is a quoted spend with no amount: what it costs is only what the page
/// says, so no limit and no permission covers it, and the question states no price (finding 81).
pub fn into_facts(f: &mut Facts, pays: bool) {
    if pays {
        f.amount = None;
        f.quoted = true;
    }
}

/// How what the owner read differs from the page now, in words: from what to what.
pub fn difference(agreed: &[Shown], now: Option<&Look>) -> Option<String> {
    match now {
        None => Some("The page could not be looked at again".into()),
        Some(n) => agreement::first_change(agreed, &n.shown),
    }
}

/// Words for the control being pressed, when a look is not needed.
pub fn pays(effect: chausar_kernel::Effect) -> bool {
    effect == chausar_kernel::Effect::Spend
}

pub fn verb(effect: chausar_kernel::Effect) -> &'static str {
    match effect {
        chausar_kernel::Effect::Spend => "Pay",
        chausar_kernel::Effect::Publish => "Publish",
        _ => "Send",
    }
}
