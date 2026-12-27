//! What a press would really reach. A bar, a notice or a second button can lie over the control
//! somebody said yes to, and a click goes to whatever is on top at that point (safety finding 89).
//! So the point is tried the way the browser itself tries it, right before the press.
use crate::hub::{LiveTab, NodeRef};
use crate::page;
use chausar_kernel::{Code, Error, Result};
use serde_json::{Value, json};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What counts as a control of its own: the same list that names the control in the question.
pub const CONTROLS: &str = "a[href],button,input,textarea,select,summary,label,[contenteditable=\"\"],[contenteditable=true],[role=button],[role=link],[role=tab],[role=menuitem],[role=checkbox],[role=switch],[role=textbox],[role=searchbox],[role=combobox],[role=option]";

/// Whether a press on `h` is a press on this element: the same control, or a field and its label.
/// Another control inside it is another control.
const SAME: &str = "function(h, list){
  const el = n => n.nodeType === 1 ? n : n.parentElement, up = n => n.parentElement || (n.getRootNode() && n.getRootNode().host) || null;
  const mine = el(this), own = mine.closest(list) || mine;
  for (let e = el(h); e; e = up(e)) {
    if (e === own || e === mine) return true;
    if ((e.tagName === 'LABEL' && e.control === own) || (own.tagName === 'LABEL' && own.control === e)) return true;
    if (e.matches(list)) return false;
  }
  return false;
}";

/// Where an element is: in its own frame, and on the page.
struct Place {
    inside: (f64, f64),
    page: (f64, f64),
    /// The element that holds its frame, when the frame runs in another process.
    frame: Option<i64>,
}

async fn place(t: &LiveTab, n: &NodeRef) -> Result<Place> {
    let inside = page::middle(t, n).await?;
    let (mut x, mut y) = inside;
    let mut frame = None;
    if n.session != t.session {
        // A frame in another process: add where its box sits on the page.
        let target = lock(&t.frames)
            .iter()
            .find(|f| f.session == n.session)
            .map(|f| f.target.clone())
            .unwrap_or_default();
        let owner = t.cdp.call(Some(&t.session), "DOM.getFrameOwner", json!({"frameId": target})).await?;
        let b = t
            .cdp
            .call(Some(&t.session), "DOM.getBoxModel", json!({"backendNodeId": owner["backendNodeId"]}))
            .await?;
        x += b["model"]["content"][0].as_f64().unwrap_or(0.0);
        y += b["model"]["content"][1].as_f64().unwrap_or(0.0);
        frame = owner["backendNodeId"].as_i64();
    }
    Ok(Place { inside, page: (x, y), frame })
}

/// The element's centre, in the top page's coordinates.
pub async fn centre(t: &LiveTab, n: &NodeRef) -> Result<(f64, f64)> {
    Ok(place(t, n).await?.page)
}

/// The element a click at this point of a page or frame would reach, as it is scrolled now.
pub async fn under(t: &LiveTab, session: &str, (x, y): (f64, f64)) -> Option<i64> {
    let m = t.cdp.call(Some(session), "Page.getLayoutMetrics", json!({})).await.ok()?;
    let by = |k: &str| m["cssLayoutViewport"][k].as_f64().unwrap_or(0.0);
    let (x, y) = (x + by("pageX"), y + by("pageY"));
    // What ignores the pointer is passed through, as a real click passes through it.
    let at = json!({"x": x.round() as i64, "y": y.round() as i64, "includeUserAgentShadowDOM": false, "ignorePointerEventsNone": false});
    t.cdp.call(Some(session), "DOM.getNodeForLocation", at).await.ok()?["backendNodeId"].as_i64()
}

/// What lies over the element at its centre: `None` when the click reaches it.
async fn over(t: &LiveTab, n: &NodeRef, p: &Place) -> Option<String> {
    if let Some(frame) = p.frame {
        let top = under(t, &t.session, p.page).await;
        if top != Some(frame) {
            return Some(named(t, &t.session, top).await);
        }
    }
    let hit = under(t, &n.session, p.inside).await;
    if let Some(h) = hit
        && same(t, n, h).await.unwrap_or(false)
    {
        return None;
    }
    Some(named(t, &n.session, hit).await)
}

fn node(session: &str, backend: i64) -> NodeRef {
    NodeRef { session: session.into(), backend, role: String::new(), name: String::new() }
}

async fn named(t: &LiveTab, session: &str, hit: Option<i64>) -> String {
    match hit {
        Some(b) => page::inspect(t, &node(session, b)).await.map(|e| e.text).unwrap_or_default(),
        None => String::new(),
    }
}

async fn same(t: &LiveTab, n: &NodeRef, hit: i64) -> Result<bool> {
    if hit == n.backend {
        return Ok(true);
    }
    let (me, it) = (page::object(t, n).await?, page::object(t, &node(&n.session, hit)).await?);
    let call = json!({"objectId": me, "functionDeclaration": SAME, "arguments": [{"objectId": it}, {"value": CONTROLS}], "returnByValue": true});
    let r = t.cdp.call(Some(&n.session), "Runtime.callFunctionOn", call).await?;
    Ok(r["result"]["value"] == Value::Bool(true))
}

/// Where to press so that this element gets it. The pointer goes there first, as a page may put
/// something in the way when it arrives. What a fixed bar covers is scrolled clear once.
pub async fn reach(t: &LiveTab, n: &NodeRef) -> Result<(f64, f64)> {
    let mut lies = String::new();
    for again in [false, true] {
        if again {
            let _ = page::on(t, n, "function(){ const e = this.nodeType === 1 ? this : this.parentElement; e.scrollIntoView({block: 'center', inline: 'center', behavior: 'instant'}); }", vec![]).await;
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        let p = place(t, n).await?;
        page::mouse(t, "mouseMoved", p.page.0, p.page.1, "none", 0).await?;
        match over(t, n, &p).await {
            None => return Ok(p.page),
            Some(what) => lies = what,
        }
    }
    Err(covered(&lies))
}

/// The same for where a drag ends, without moving anything.
pub async fn open(t: &LiveTab, n: &NodeRef) -> Result<(f64, f64)> {
    let p = place(t, n).await?;
    match over(t, n, &p).await {
        None => Ok(p.page),
        Some(what) => Err(covered(&what)),
    }
}

/// A press by position: the pointer goes there, and what was judged must still be what is there.
pub async fn still(t: &LiveTab, n: &NodeRef, at: (f64, f64)) -> Result<()> {
    page::mouse(t, "mouseMoved", at.0, at.1, "none", 0).await?;
    let hit = under(t, &n.session, at).await;
    if let Some(h) = hit
        && same(t, n, h).await.unwrap_or(false)
    {
        return Ok(());
    }
    Err(covered(&named(t, &n.session, hit).await))
}

fn covered(what: &str) -> Error {
    Error::new(
        Code::NotAllowedNow,
        "Something else lies over that element, so the press would reach that instead. Nothing was pressed.",
    )
    .recovery(
        "Take a new snapshot, deal with what lies over it first, such as a notice or a bar, and try again.",
    )
    .detail(format!("on top: {:?}", what.chars().take(80).collect::<String>()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_control_is_the_same_thing_here_and_in_the_question() {
        assert!(super::page::INSPECT.contains(&format!("closest('{}')", super::CONTROLS)));
    }
}
