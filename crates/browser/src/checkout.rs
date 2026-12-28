//! A reviewed payment can lead to a page only the owner should see and use.
use crate::foreground::Lease;
use crate::hub::{Hub, LiveTab, load};
use crate::model::{HandoffMachine, TabEvent, TabState};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Money, NewEvent, Result};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, MutexGuard};
use std::time::Duration;

pub(crate) const REASON: &str = "This checkout needs your verification.";
pub(crate) const NOTE: &str = "The owner has this tab now. Wait until they hand it back.";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CheckoutReview {
    pub merchant: Option<String>,
    pub site: Option<String>,
    pub total: Option<Money>,
    pub changed: bool,
}

pub(crate) struct Review {
    actor: Actor,
    merchant: Option<String>,
    site: String,
    total: Option<Money>,
    paused: AtomicBool,
    changed: AtomicBool,
}

#[derive(Clone)]
pub(crate) enum Checkout {
    Watching(Arc<Review>),
    Private(Option<Arc<Review>>),
}

fn state(t: &LiveTab) -> MutexGuard<'_, Option<Checkout>> {
    t.checkout.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn tracking(t: &LiveTab) -> bool {
    state(t).is_some()
}

pub(crate) fn private(t: &LiveTab) -> bool {
    match state(t).as_ref() {
        Some(Checkout::Private(_)) => true,
        Some(Checkout::Watching(r)) => r.paused.load(Ordering::SeqCst),
        None => false,
    }
}

pub(crate) fn info(t: Option<&LiveTab>) -> CheckoutReview {
    let mut out = CheckoutReview { merchant: None, site: None, total: None, changed: false };
    if let Some(t) = t
        && let Some(Checkout::Private(Some(r)) | Checkout::Watching(r)) = state(t).as_ref()
    {
        out.merchant = r.merchant.clone();
        out.site = Some(r.site.clone()).filter(|s| !s.is_empty());
        out.total = r.total.clone();
        out.changed = r.changed.load(Ordering::SeqCst);
    }
    out
}

pub(crate) fn unavailable() -> Error {
    Error::new(Code::NotAllowedNow, NOTE)
}

pub(crate) fn inherited(t: &LiveTab) -> Option<Checkout> {
    state(t).clone()
}

fn labelled<'a>(line: &'a str, labels: &[&str]) -> Option<&'a str> {
    labels.iter().find_map(|label| {
        let prefix = line.get(..label.len())?;
        let rest = line.get(label.len()..)?.strip_prefix([':', ' '])?;
        prefix.eq_ignore_ascii_case(label).then(|| rest.trim_start_matches([':', ' ']).trim_end())
    })
}

fn merchant(line: &str) -> Option<String> {
    let name = labelled(line, &["merchant", "payee", "seller", "व्यापारी"])?;
    (!name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_numeric))
        .then(|| name.to_string())
}

fn amount_line(line: &str) -> Option<&str> {
    const LABELS: &[&str] = &[
        "grand total",
        "order total",
        "total amount",
        "amount due",
        "amount to pay",
        "total",
        "amount",
        "कुल राशि",
        "कुल",
    ];
    if LABELS.iter().any(|label| line.eq_ignore_ascii_case(label)) {
        return Some("");
    }
    labelled(line, LABELS)
        .or_else(|| line.split_once(", ").and_then(|(_, rest)| labelled(rest, LABELS)))
        .or_else(|| {
            labelled(line, &["pay now", "pay", "place order"]).filter(|s| s.chars().any(char::is_numeric))
        })
}

fn total(line: &str) -> Option<Money> {
    let value = amount_line(line)?;
    let folded = value.to_ascii_lowercase();
    // A bare dollar or yen sign doesn't identify a currency. Match whole
    // amounts with an explicit code or a mark understood by Money.
    const CURRENCIES: &[(&str, &[&str])] = &[
        ("INR", &["₹", "inr", "rs.", "rs"]),
        ("USD", &["usd", "us$"]),
        ("GBP", &["£", "gbp"]),
        ("EUR", &["€", "eur"]),
        ("CAD", &["cad"]),
        ("AUD", &["aud"]),
        ("ILS", &["ils", "₪"]),
        ("JPY", &["jpy"]),
        ("KWD", &["kwd"]),
    ];
    CURRENCIES.iter().find_map(|(currency, marks)| {
        let number =
            marks.iter().find_map(|m| folded.strip_prefix(m).or_else(|| folded.strip_suffix(m)))?.trim();
        if !number.starts_with(|c: char| c.is_ascii_digit())
            || !number.ends_with(|c: char| c.is_ascii_digit())
            || !number.bytes().all(|b| b.is_ascii_digit() || matches!(b, b',' | b'.'))
        {
            return None;
        }
        Money::parse(number, currency).ok()
    })
}

fn only<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

// Spend is also used for actions on signed-in pages with no checkout. Once a page
// names a total, never drop an unreadable candidate and keep just the readable one.
pub(crate) fn quote(r: &crate::agreement::Reading, control: &str) -> Result<Option<Money>> {
    let unclear = || {
        Error::new(Code::Conflict, "The checkout amount or currency is unclear.")
            .recovery("Take over the tab and check the payment before continuing.")
    };
    if r.cut {
        return Err(unclear());
    }
    let mut quote = None;
    for piece in &r.page {
        let line = piece.text.trim();
        if amount_line(line).is_none() {
            continue;
        }
        let money = total(line).ok_or_else(unclear)?;
        if !piece.seen || quote.as_ref().is_some_and(|other| other != &money) {
            return Err(unclear());
        }
        quote = Some(money);
    }
    let control = control.trim_matches('"');
    let Some(want) = quote.as_ref() else {
        if chausar_intent::has(control, &["place order", "confirm payment", "pay now", "buy now", "भुगतान करें"])
            .is_some()
            || control.eq_ignore_ascii_case("pay")
            || amount_line(control).is_some()
        {
            return Err(unclear());
        }
        return Ok(None);
    };
    if !r.risks.is_empty()
        || !r.hosts.is_empty()
        || r.page.iter().any(|p| !p.seen || p.text.contains('¦') || p.text.starts_with([',', '.']))
        || r.controls.iter().chain(&r.fields).any(|f| {
            let name = f.name.to_ascii_lowercase();
            ["currency", "amount", "price", "total"].iter().any(|key| name.contains(key))
        })
        || (control.chars().any(char::is_numeric) && total(control).as_ref() != Some(want))
    {
        return Err(unclear());
    }
    Ok(quote)
}

// The review can show a local price such as “Rs 500”, but a shared balance
// cannot distinguish rupees or pounds from different countries by that mark.
pub(crate) fn limit_amount(look: &crate::reading::Look) -> Option<Money> {
    let amount = look.quote.as_ref().ok()?.as_ref()?;
    let ambiguous = look.reading.page.iter().filter_map(|p| amount_line(p.text.trim())).any(|value| {
        let lower = value.to_ascii_lowercase();
        lower.contains("rs") || lower.contains('£')
    });
    (!ambiguous).then(|| amount.clone())
}

pub(crate) fn start(
    c: &Ctx,
    h: &Arc<Hub>,
    t: &Arc<LiveTab>,
    url: &str,
    shown: &[Shown],
    total: Option<Money>,
) {
    let lines = shown
        .iter()
        .filter(|part| !part.written && matches!(part.label.as_str(), "The page says" | "Page text"))
        .flat_map(|part| part.text.lines());
    let review = Arc::new(Review {
        actor: c.actor.clone(),
        merchant: only(lines.filter_map(merchant)),
        site: url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default(),
        total,
        paused: AtomicBool::new(false),
        changed: AtomicBool::new(false),
    });
    if state(t).replace(Checkout::Watching(review)).is_none() {
        monitor(&c.k, h, t);
    }
}

pub(crate) fn clear(t: &LiveTab) {
    *state(t) = None;
}

pub(crate) async fn check(c: &Ctx, t: &LiveTab) -> Result<()> {
    if tracking(t) {
        let h = Hub::of(&c.k)?;
        let mut control = t.control.lock().await;
        if !inspect(&c.k, &h, t, &mut control).await? {
            return Err(if private(t) { unavailable() } else { crate::reader::unavailable() });
        }
    }
    Ok(())
}

#[derive(Default)]
struct Probe {
    verification: bool,
    changed: bool,
}

// Inspect page prompts and field descriptors in an isolated world. Never ask
// Chrome for field values or run a script supplied by the site.
async fn probe(t: &LiveTab, review: Option<&Review>) -> Option<Probe> {
    let dialog = t.dialog.lock().unwrap_or_else(|p| p.into_inner()).clone();
    if let Some(d) = dialog {
        return Some(Probe {
            verification: d.kind == "prompt" || crate::page::challenge(&[], &d.message).is_some(),
            changed: false,
        });
    }
    let mut sessions = vec![(t.session.clone(), t.target.clone())];
    sessions.extend(
        t.frames
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(|f| (f.session.clone(), f.target.clone())),
    );
    let checks = sessions.into_iter().map(|(session, target)| async move {
        let context = t
            .cdp
            .call(
                Some(&session),
                "Page.createIsolatedWorld",
                json!({"frameId":target,"worldName":"chausar-checkout"}),
            )
            .await
            .ok()?;
        let result = t
            .cdp
            .call(
                Some(&session),
                "Runtime.evaluate",
                json!({
                    "contextId": context["executionContextId"].as_u64()?,
                    "expression": include_str!("checkout.js"), "returnByValue": true, "timeout": 500,
                }),
            )
            .await
            .ok()?;
        let v = result.pointer("/result/value")?;
        let verification = v["verification"].as_bool()?;
        let changed = review.is_some_and(|r| {
            v["details"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|line| {
                r.merchant
                    .as_ref()
                    .is_some_and(|want| merchant(line).is_some_and(|now| !want.eq_ignore_ascii_case(&now)))
                    || r.total
                        .as_ref()
                        .is_some_and(|want| amount_line(line).is_some() && total(line).as_ref() != Some(want))
            })
        });
        Some(Probe { verification, changed })
    });
    let mut out = Probe::default();
    let mut complete = true;
    for check in futures::future::join_all(checks).await {
        match check {
            Some(p) => {
                out.verification |= p.verification;
                out.changed |= p.changed;
            }
            None => complete = false,
        }
    }
    (complete || out.verification).then_some(out)
}

/// Check under the same lock as ordinary input, owner takeovers and picture leases.
/// Withhold results while the page is private or cannot be inspected.
pub(crate) async fn inspect(k: &Kernel, h: &Hub, t: &LiveTab, control: &mut Option<Lease>) -> Result<bool> {
    let Some(checkout) = state(t).clone() else { return Ok(true) };
    let review = match &checkout {
        Checkout::Watching(r) => Some(r),
        Checkout::Private(r) => r.as_ref(),
    };
    let observed =
        tokio::time::timeout(Duration::from_secs(1), probe(t, review.map(Arc::as_ref))).await.ok().flatten();
    if let Some(r) = review
        && let Some(p) = &observed
        && p.verification
    {
        r.paused.store(true, Ordering::SeqCst);
    }
    let pause = match checkout {
        Checkout::Watching(ref r) => r.paused.load(Ordering::SeqCst),
        Checkout::Private(_) => true,
    };
    if !pause {
        return Ok(observed.is_some());
    }
    let row = load(k, &t.workspace_id, &t.id)?;
    if row.state == TabState::Closed {
        return Ok(false);
    }
    let changed = review
        .is_some_and(|r| observed.is_some_and(|p| p.changed) && !r.changed.swap(true, Ordering::SeqCst));
    if row.reason.as_deref() != Some(REASON) || changed {
        // Close the existing approval for the whole family before the owner can interact.
        h.gate(k, &t.workspace_id, &t.profile_id)?.shut(&h.family(t));
        k.db().write(|tx| {
            tx.execute(
                "UPDATE browser_tabs SET reason=?, url='about:blank', title='' WHERE id=?",
                params![REASON, t.id],
            )?;
            if row.state == TabState::Agent {
                tx.advance::<HandoffMachine>(&t.id, TabEvent::Ask, Some(REASON))?;
                if let Some(r) = review {
                    crate::handoff::bind(k, tx, &t.workspace_id, &t.id, &r.actor)?;
                }
            }
            tx.emit(NewEvent::new(
                &t.workspace_id,
                "browser_tabs",
                "person_needed",
                &t.id,
                json!({"reason":REASON}),
            ))?;
            Ok(())
        })?;
        *control = None;
        t.control_changed();
        t.refs.lock().unwrap_or_else(|p| p.into_inner()).invalidate();
        t.changes.lock().unwrap_or_else(|p| p.into_inner()).clear();
        if row.state != TabState::Person {
            t.person.store(false, Ordering::SeqCst);
        }
        k.signal(Some(&t.workspace_id), &t.id, "person_needed", json!({"reason":REASON}));
    }
    if let Checkout::Watching(r) = checkout {
        *state(t) = Some(Checkout::Private(Some(r)));
    }
    Ok(false)
}

pub(crate) fn monitor(k: &Kernel, h: &Arc<Hub>, t: &Arc<LiveTab>) {
    let (k, h, tab) = (k.clone(), Arc::downgrade(h), Arc::downgrade(t));
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let (Some(h), Some(t)) = (h.upgrade(), tab.upgrade()) else { return };
            let Ok(mut control) = t.control.try_lock() else { continue };
            if k.stopping().is_cancelled()
                || !tracking(&t)
                || !h.live(&t.id).is_some_and(|live| Arc::ptr_eq(&t, &live))
            {
                return;
            }
            let _ = inspect(&k, &h, &t, &mut control).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agreement::{Field, Piece, Reading};

    fn page(lines: &[&str]) -> Reading {
        Reading {
            page: lines
                .iter()
                .map(|line| Piece { text: (*line).into(), seen: true, ..Default::default() })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn exact_totals_must_agree_in_currency_and_minor_units() {
        for (line, minor, currency) in [
            ("Total ₹1,00,000.50", 10_000_050, "INR"),
            ("1 chair, total Rs 500", 50_000, "INR"),
            ("Amount due: US$0.01", 1, "USD"),
            ("Total 500 JPY", 500, "JPY"),
            ("Total KWD 1.005", 1_005, "KWD"),
        ] {
            assert_eq!(quote(&page(&[line]), "Place order").unwrap(), Money::new(minor, currency).ok());
        }
        let r = page(&["Total INR 500.00", "Amount due: ₹500"]);
        assert_eq!(quote(&r, "Pay ₹500").unwrap(), Money::new(50_000, "INR").ok());
        assert!(quote(&r, "Pay USD 500").is_err());
        for other in [
            "Total EUR 500",
            "Total USD 499.99",
            "Total $500",
            "Total ABC 500",
            "Total USD 500.001",
            "Total USD 500.",
            "Total -500 USD",
            "Total USD 500 EUR",
            "Total",
            "Pay CAD 500",
        ] {
            assert!(quote(&page(&["Total USD 500", other]), "Pay").is_err(), "{other}");
        }
    }

    #[test]
    fn the_page_words_bind_the_reviewed_currency_and_minor_units() {
        let text = "Total USD 500.01";
        let (shown, amount) = crate::agreement::review("Pay", true, "Pay", "shop.test", &page(&[text]), 0);
        assert_eq!(amount.unwrap(), Money::new(50_001, "USD").ok());
        let item = shown.iter().find(|s| s.label == "The page says").unwrap();
        assert_eq!(item.text, text);
        assert_eq!(item.digest, Some(crate::ops::content_hash(&[text, "USD", "50001"])));
        let mut stale = shown.clone();
        stale.iter_mut().find(|s| s.label == "The page says").unwrap().digest =
            Some(crate::ops::content_hash(&[text, "CAD", "50001"]));
        assert!(crate::agreement::first_change(&stale, &shown).is_some());
    }

    #[test]
    fn a_partial_reading_cannot_supply_a_checkout_amount() {
        let partial = r#"{"page":[{"text":"Total USD 500","seen":true}],"pieces":[],"fields":[],"controls":[],"hosts":[],"cut":false}"#;
        assert!(serde_json::from_str::<Reading>(partial).is_err());
        let r = page(&["Total USD 500"]);
        assert!(quote(&page(&[]), "Place order").is_err());
        assert_eq!(quote(&page(&[]), "Continue").unwrap(), None);
        let mut hidden = r.clone();
        hidden.page[0].seen = false;
        for partial in [
            hidden,
            Reading { cut: true, ..r.clone() },
            Reading { risks: vec!["canvas".into()], ..r.clone() },
            Reading { hosts: vec!["pay.example".into()], ..r.clone() },
            Reading {
                controls: vec![Field { name: "currency".into(), value: "CAD".into(), ..Default::default() }],
                ..r
            },
        ] {
            assert!(quote(&partial, "Pay").is_err());
        }
    }

    #[test]
    fn only_explicit_review_details_are_used() {
        assert_eq!(merchant("Merchant: Paper Garden").as_deref(), Some("Paper Garden"));
        assert!(merchant("Buy from Paper Garden").is_none());
        assert!(total("Subtotal: INR 500").is_none());
        assert!(total("Total: 500").is_none());
        assert!(total("Total: INR 500 [unclear] 0").is_none());
    }
}
