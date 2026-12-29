//! A wage in a listing is not a checkout. Only replace a press with a direct,
//! same-origin GET. Never relax the classification of a press or run its handlers.
use crate::{
    gate::{self, Gate, Standing},
    hub::{LiveTab, NodeRef},
    page,
};
use chausar_kernel::{Code, Ctx, Error, Result};
use chausar_net::{Url, seen};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

const ANCHOR: &str = r#"function(){
    const a = this;
    if (window !== top || !(a instanceof HTMLAnchorElement) || !a.isConnected ||
        a.ownerDocument !== document || !a.hasAttribute('href') ||
        a.closest('form,button,label,[contenteditable],[role=button],nav') ||
        a.matches('[download],[target],[ping],[attributionsrc],[aria-label],[aria-labelledby],[aria-haspopup],[aria-expanded],[role],[title]') ||
        a.querySelector('input,textarea,select,button,a,iframe,[role],[onclick]') ||
        Array.from(a.attributes).some(attr => attr.name.startsWith('on')) ||
        document.querySelector('base,iframe,input[type=password],[autocomplete*="cc-" i],[autocomplete*="one-time-code" i]')) return null;
    return [a.href, a.innerText.replace(/\s+/g, ' ').trim()];
}"#;

fn compensation(label: &str) -> bool {
    // A comparison heading can link to the figures before showing any.
    // Match the complete heading only. No extra instruction is part of it.
    let heading = label.split_whitespace().collect::<Vec<_>>().join(" ");
    if matches!(
        heading.to_ascii_lowercase().as_str(),
        "compare pay ranges" | "compare pay range" | "view pay ranges" | "view pay range"
    ) {
        return true;
    }
    let has = |words: &[&str]| chausar_intent::has(label, words).is_some();
    if !label.chars().any(|c| c.is_numeric())
        || !has(&[
            "salary",
            "salaries",
            "ctc",
            "lpa",
            "stipend",
            "compensation",
            "wage",
            "wages",
            "hourly rate",
            "daily rate",
            "annual rate",
            "वेतन",
            "प्रति घंटा",
        ])
    {
        return false;
    }
    // Remove currency markers only. The remaining words must say nothing
    // about a purchase, a submission, an account change or a transfer.
    let words = label.replace(['₹', '$', '£', '€', '.'], " ");
    let words =
        words.split_whitespace().filter(|w| !w.eq_ignore_ascii_case("inr")).collect::<Vec<_>>().join(" ");
    chausar_intent::words(&words, true).is_none()
        && !has(&[
            "fee",
            "cart",
            "trial",
            "payment",
            "order",
            "deposit",
            "charge",
            "apply",
            "subscribe",
            "register",
            "sign in",
            "account",
            "donation",
            "कुल",
            "शुल्क",
        ])
}

// Use the top document's own DOM, not getters supplied by page scripts.
async fn world(t: &LiveTab) -> Option<u64> {
    let world = t
        .cdp
        .call(
            Some(&t.session),
            "Page.createIsolatedWorld",
            json!({"frameId":t.target,"worldName":"chausar-link"}),
        )
        .await
        .ok()?;
    world["executionContextId"].as_u64()
}

pub(crate) async fn links(t: &LiveTab) -> Option<Vec<String>> {
    let context = world(t).await?;
    let result = t
        .cdp
        .call(
            Some(&t.session),
            "Runtime.evaluate",
            json!({
                "contextId":context, "returnByValue":true,
                "expression":"[location.href,Array.from(document.links).slice(0,2000).map(a=>a.href)]"
            }),
        )
        .await
        .ok()?;
    let urls = &result["result"]["value"];
    let page = Url::parse(urls[0].as_str()?).ok()?;
    let found = urls[1]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|s| {
            let mut link = Url::parse(s).ok()?;
            if let Some(q) = link.query() {
                let (key, value) = q.split_once('=')?;
                if !matches!(key, "page" | "item" | "offset")
                    || value.is_empty()
                    || value.len() > 6
                    || !value.bytes().all(|c| c.is_ascii_digit())
                {
                    return None;
                }
                link.set_query(None);
            }
            seen::plain_link(&page, &link).then(|| s.to_string())
        })
        .collect();
    Some(found)
}

pub(crate) async fn destination(
    c: &Ctx,
    t: &LiveTab,
    gate: &Gate,
    n: &NodeRef,
    url: &str,
    label: &str,
) -> Option<String> {
    if n.session != t.session
        || n.role != "link"
        || n.name != label
        || !compensation(label)
        || gate.standing(url) != Standing::Open
        || gate.has_line(url)
        || t.network_failed.load(Ordering::SeqCst)
        || crate::checkout::tracking(t)
    {
        return None;
    }
    let e = page::inspect(t, n).await.ok()?;
    if e.tag != "a"
        || e.text != label
        || e.in_form
        || e.same_page
        || e.in_challenge
        || gate::link_orders(&e)
        || gate::carries_a_ticket(&e.href)
    {
        return None;
    }
    let page = Url::parse(url).ok()?;
    let dest = Url::parse(&e.href).ok()?;
    if !seen::plain_link(&page, &dest)
        || gate.standing(&e.href) != Standing::Open
        || !dest.path().bytes().all(|c| c.is_ascii_alphanumeric() || b"/-_.".contains(&c))
        || chausar_intent::words(dest.path(), false).is_some()
        || chausar_intent::has(
            dest.path(),
            &[
                "cart",
                "billing",
                "payment",
                "payments",
                "purchase",
                "subscribe",
                "checkout",
                "transfer",
                "apply",
                "redirect",
                "login",
                "logout",
            ],
        )
        .is_some()
        || c.read(|db| seen::judge(db, c.workspace()?, &dest, c.k.now())).ok()?.sends()
    {
        return None;
    }
    let text = page::all_text(t).await?;
    if text.contains('¤') || gate::about_an_order(label, &text) || page::challenge(&[], &text).is_some() {
        return None;
    }
    // The page must not be able to redefine DOM accessors to make a
    // checkout or a different destination look like a plain link.
    let session = Some(t.session.as_str());
    let context = world(t).await?;
    let node = t
        .cdp
        .call(session, "DOM.resolveNode", json!({"backendNodeId":n.backend,"executionContextId":context}))
        .await
        .ok()?;
    let id = node["object"]["objectId"].as_str()?;
    let result = t
        .cdp
        .call(
            session,
            "Runtime.callFunctionOn",
            json!({"objectId":id,"functionDeclaration":ANCHOR,"returnByValue":true}),
        )
        .await;
    let _ = t.cdp.call(session, "Runtime.releaseObject", json!({"objectId":id})).await;
    let live = &result.ok()?["result"]["value"];
    (*live == json!([dest.as_str(), label])).then(|| dest.to_string())
}

// A direct read is a static document. Do not let the response start another
// navigation, fetch subresources, execute scripts, submit a form or download.
// The hub replays these headers with the body and refuses an unreadable body.
pub(crate) fn response(p: &Value) -> gate::Answer {
    let id = &p["requestId"];
    let refuse = || gate::Answer {
        method: "Fetch.failRequest",
        params: json!({"requestId":id,"errorReason":"Aborted"}),
        owner_on: None,
    };
    let Some(headers) = p["responseHeaders"].as_array() else { return refuse() };
    let named = |h: &Value, n: &str| h["name"].as_str().is_some_and(|k| k.eq_ignore_ascii_case(n));
    let html = headers.iter().any(|h| {
        named(h, "content-type")
            && h["value"].as_str().is_some_and(|s| {
                s.split(';').next().is_some_and(|v| v.trim().eq_ignore_ascii_case("text/html"))
            })
    });
    if p["responseStatusCode"] != 200
        || !html
        || headers.iter().any(|h| named(h, "refresh") || named(h, "content-disposition"))
    {
        return refuse();
    }
    // Whitelist only headers needed to interpret and restrict this copy.
    let mut out: Vec<_> = headers
        .iter()
        .filter(|h| named(h, "content-type") || named(h, "content-security-policy"))
        .cloned()
        .collect();
    out.push(json!({"name":"Content-Security-Policy","value":"sandbox; default-src 'none'; base-uri 'none'; form-action 'none'; style-src 'unsafe-inline'"}));
    out.push(json!({"name":"Cache-Control","value":"no-store"}));
    gate::Answer {
        method: "Fetch.continueResponse",
        params: json!({"requestId":id,"responseCode":200,"responseHeaders":out}),
        owner_on: None,
    }
}

pub(crate) fn changed() -> Error {
    Error::new(Code::Conflict, "The link changed or redirected. Chausar stopped before following it.")
        .recovery("Take a new snapshot and check the destination before continuing.")
}

// Chrome returns from Page.navigate after the document response. Require
// confirmation from the response guard. A cancelled call can leave only
// this exact address restricted, never a later unrelated page.
pub(crate) async fn open(t: &LiveTab, url: &str) -> Result<()> {
    t.expect_read(url);
    let r = t.cdp.call(Some(&t.session), "Page.navigate", json!({"url":url})).await?;
    if t.take_read(url) || r["errorText"].is_string() || !r["loaderId"].is_string() || r["isDownload"] == true
    {
        return Err(changed());
    }
    Ok(())
}
