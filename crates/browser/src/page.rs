//! What can be done inside one live tab: accessibility snapshots with refs, element inspection,
//! real mouse and keyboard input, reading, screenshots, waiting.

use crate::classify::Element;
use crate::hub::{CHALLENGE_HOSTS, LiveTab, NodeRef, Refs};
use chausar_kernel::{Code, Error, Result};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const SNAPSHOT_MAX: usize = 60_000;
const NAME_MAX: usize = 160;

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

pub struct Snapshot {
    pub text: String,
    pub url: String,
    pub title: String,
    pub truncated: bool,
    pub refs: usize,
    pub(crate) visible: HashSet<String>,
    pub(crate) document: Arc<()>,
    pub(crate) comparable: bool,
    /// Why the person is needed (a check for people on the page).
    pub person_needed: Option<String>,
}

/// Roles that only wrap others and say nothing themselves.
fn transparent(role: &str) -> bool {
    matches!(
        role,
        "none"
            | "generic"
            | "GenericContainer"
            | "presentation"
            | "InlineTextBox"
            | "LineBreak"
            | "Section"
            | "LayoutTable"
            | "LayoutTableRow"
            | "LayoutTableCell"
            | "paragraph"
            | "group"
            | "Div"
            | "Iframe"
            | "IframePresentational"
            | "LabelText"
    )
}

fn sval(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}
fn clip(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s }
}

/// One frame's accessibility tree, written as indented lines.
fn render(
    refs: &mut Refs,
    session: &str,
    nodes: &[Value],
    out: &mut String,
    picked: &[i64],
    visible: &mut HashSet<String>,
) -> (usize, bool) {
    use std::collections::HashMap;
    let by_id: HashMap<&str, &Value> =
        nodes.iter().filter_map(|n| n["nodeId"].as_str().map(|i| (i, n))).collect();
    let Some(root) = nodes.first() else { return (0, false) };
    let mut count = 0usize;
    let mut stack: Vec<(&Value, usize, String)> = vec![(root, 0, String::new())];
    const LABEL: &str = "\u{0}label";
    while let Some((n, depth, parent_name)) = stack.pop() {
        if out.len() > SNAPSHOT_MAX {
            return (count, true);
        }
        let role = n["role"]["value"].as_str().unwrap_or("");
        let name = clip(&sval(&n["name"]["value"]), NAME_MAX);
        let ignored = n["ignored"].as_bool().unwrap_or(false);
        let mut child_depth = depth;
        let mut this_name = parent_name.clone();
        let skip_text =
            role == "StaticText" && (name.is_empty() || parent_name == LABEL || parent_name.contains(&name));
        // Prose normally needs no wrapper. Keep a paragraph's ref in subsequent snapshots
        // once it is addressable from the picker, just above the text it identifies.
        let marked = role == "paragraph"
            && n["backendDOMNodeId"].as_i64().is_some_and(|id| {
                picked.contains(&id) || refs.by_node.contains_key(&(session.to_owned(), id))
            });
        if !ignored
            && !skip_text
            && (marked || !transparent(role) || !name.is_empty())
            && role != "InlineTextBox"
        {
            let mut line = format!(
                "{}- {}",
                "  ".repeat(depth),
                if role == "StaticText" {
                    "text"
                } else if role == "RootWebArea" {
                    "document"
                } else {
                    role
                }
            );
            if !name.is_empty() {
                let _ = write!(line, " \"{}\"", name.replace('"', "'"));
            }
            if role != "StaticText"
                && role != "RootWebArea"
                && let Some(b) = n["backendDOMNodeId"].as_i64()
            {
                let r = refs.assign(session, b, role, &name);
                let _ = write!(line, " [{r}]");
                visible.insert(r);
                count += 1;
            }
            let value = clip(&sval(&n["value"]["value"]), NAME_MAX);
            if !value.is_empty() && value != name {
                let _ = write!(line, " value=\"{}\"", value.replace('"', "'"));
            }
            for p in n["properties"].as_array().into_iter().flatten() {
                let (pn, pv) = (p["name"].as_str().unwrap_or(""), &p["value"]["value"]);
                match pn {
                    "checked" | "pressed" if pv != "false" && pv != &json!(false) => {
                        line.push_str(&format!(" ({pn})"))
                    }
                    "selected" | "expanded" | "disabled" | "required" | "focused" | "invalid"
                        if pv == &json!(true) || pv == "true" =>
                    {
                        line.push_str(&format!(" ({pn})"))
                    }
                    "level" => line.push_str(&format!(" (level {})", sval(pv))),
                    _ => {}
                }
            }
            out.push_str(&line);
            out.push('\n');
            child_depth = depth + 1;
            this_name = name;
        }
        if role == "LabelText" {
            this_name = LABEL.to_string();
        }
        let kids: Vec<&Value> = n["childIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c.as_str().and_then(|c| by_id.get(c).copied()))
            .collect();
        for k in kids.into_iter().rev() {
            stack.push((k, child_depth, this_name.clone()));
        }
    }
    (count, false)
}

/// Use exactly the same outline, cut-off and node identities as an agent's next snapshot.
/// Do not issue a sequence stamp or collect links from the page while pointing.
pub(crate) async fn picker_refs(t: &LiveTab, frame: &str, picked: &[i64]) -> Result<(HashSet<String>, bool)> {
    let _capture = t.snapshot_capture.lock().await;
    let document = lock(&t.refs).document.clone();
    let ax = t.cdp.call(Some(&t.session), "Accessibility.getFullAXTree", json!({"frameId":frame})).await?;
    let nodes = ax["nodes"].as_array().ok_or_else(crate::reader::unavailable)?;
    let mut visible = HashSet::new();
    let mut refs = current_refs(t, &document)?;
    let (_, cut) = render(&mut refs, &t.session, nodes, &mut String::new(), picked, &mut visible);
    Ok((visible, cut))
}

fn current_refs<'a>(t: &'a LiveTab, document: &Arc<()>) -> Result<std::sync::MutexGuard<'a, Refs>> {
    let refs = lock(&t.refs);
    if !Arc::ptr_eq(document, &refs.document) {
        return Err(crate::reader::unavailable());
    }
    Ok(refs)
}

pub async fn snapshot(t: &LiveTab) -> Result<Snapshot> {
    let _capture = t.snapshot_capture.lock().await;
    capture_snapshot(t).await
}

// Keep the capture guard through delivery when a caller needs to issue a fresh snapshot_id.
pub(crate) async fn capture_snapshot(t: &LiveTab) -> Result<Snapshot> {
    let before = lock(&t.refs).document.clone();
    let tree = t.cdp.call(Some(&t.session), "Page.getFrameTree", json!({})).await?;
    let identity = crate::reader::frame_identity(&tree).ok();
    let document = {
        let mut refs = current_refs(t, &before)?;
        if let Some((_, loader, address)) = &identity {
            refs.observe(loader, address);
        }
        refs.document.clone()
    };
    let (url, title) = location(t).await?;
    let mut out = String::new();
    let mut refs = 0;
    let mut visible = HashSet::new();
    let mut truncated = false;
    let mut comparable = identity.as_ref().is_some_and(|(_, _, address)| address == &url);
    let mut frame_urls: Vec<String> = Vec::new();
    // Same-process frames are reached through the page; others through their own sessions.
    let mut frames: Vec<(String, String, bool)> = Vec::new();
    fn walk(f: &Value, out: &mut Vec<(String, String, bool)>, top: bool) {
        out.push((
            f["frame"]["id"].as_str().unwrap_or("").into(),
            f["frame"]["url"].as_str().unwrap_or("").into(),
            top,
        ));
        for c in f["childFrames"].as_array().into_iter().flatten() {
            walk(c, out, false);
        }
    }
    walk(&tree["frameTree"], &mut frames, true);
    for (fid, furl, top) in &frames {
        let Ok(ax) =
            t.cdp.call(Some(&t.session), "Accessibility.getFullAXTree", json!({"frameId": fid})).await
        else {
            comparable = false;
            continue;
        };
        let Some(nodes) = ax["nodes"].as_array().filter(|nodes| !nodes.is_empty()) else {
            comparable = false;
            continue;
        };
        if !top {
            let _ = writeln!(out, "\nframe {furl}:");
            frame_urls.push(furl.clone());
        }
        let (n, cut) =
            render(&mut *current_refs(t, &document)?, &t.session, nodes, &mut out, &[], &mut visible);
        refs += n;
        truncated |= cut;
    }
    let oop = lock(&t.frames).clone();
    for mut f in oop {
        if let Ok(r) = t
            .cdp
            .call(
                Some(&f.session),
                "Runtime.evaluate",
                json!({"expression": "location.href", "returnByValue": true}),
            )
            .await
        {
            f.url = r["result"]["value"].as_str().unwrap_or("").to_string();
            for x in lock(&t.frames).iter_mut().filter(|x| x.session == f.session) {
                x.url = f.url.clone();
            }
        } else {
            comparable = false;
        }
        frame_urls.push(f.url.clone());
        let Ok(ax) = t.cdp.call(Some(&f.session), "Accessibility.getFullAXTree", json!({})).await else {
            comparable = false;
            continue;
        };
        let Some(nodes) = ax["nodes"].as_array().filter(|nodes| !nodes.is_empty()) else {
            comparable = false;
            continue;
        };
        let _ = writeln!(out, "\nframe {}:", f.url);
        let (n, cut) =
            render(&mut *current_refs(t, &document)?, &f.session, nodes, &mut out, &[], &mut visible);
        refs += n;
        truncated |= cut;
    }
    if let Some(identity) = &identity
        && &crate::reader::frame(t).await? != identity
    {
        current_refs(t, &document)?.invalidate();
        return Err(crate::reader::unavailable());
    }
    current_refs(t, &document)?.retain(&visible);
    let person_needed = challenge(&frame_urls, &out);
    Ok(Snapshot { text: out, url, title, truncated, refs, visible, document, comparable, person_needed })
}

/// Whether the page is asking for proof that a person is there.
pub fn challenge(frame_urls: &[String], text: &str) -> Option<String> {
    if frame_urls.iter().any(|u| CHALLENGE_HOSTS.iter().any(|h| u.to_lowercase().contains(h))) {
        return Some("The page shows a check that a person is using it.".into());
    }
    let l = text.to_lowercase();
    [
        "verify you are human",
        "i'm not a robot",
        "i am not a robot",
        "are you a robot",
        "complete the security check",
        "press and hold",
    ]
    .iter()
    .find(|p| l.contains(*p))
    .map(|_| "The page asks to prove a person is using it.".into())
}

/// Address and title, from the browser rather than the page, so a dialog cannot block it.
pub async fn location(t: &LiveTab) -> Result<(String, String)> {
    let v = t.cdp.call(None, "Target.getTargetInfo", json!({"targetId": t.target})).await?;
    Ok((
        v["targetInfo"]["url"].as_str().unwrap_or("").into(),
        v["targetInfo"]["title"].as_str().unwrap_or("").into(),
    ))
}

/// Evaluate in the top frame and return the value.
pub async fn eval(t: &LiveTab, expr: &str) -> Result<Value> {
    let r = t
        .cdp
        .call(
            Some(&t.session),
            "Runtime.evaluate",
            json!({"expression": expr, "returnByValue": true, "awaitPromise": true}),
        )
        .await?;
    if let Some(e) = r.get("exceptionDetails") {
        return Err(Error::internal("page script failed").detail(e.to_string()));
    }
    Ok(r["result"]["value"].clone())
}

pub fn resolve(t: &LiveTab, r: &str) -> Result<NodeRef> {
    lock(&t.refs).by_ref.get(r).cloned().ok_or_else(|| {
        Error::new(Code::NotFound, format!("There is no element {r} on the page now."))
            .recovery("Take a new snapshot and use a ref from it. Refs change when the page changes.")
    })
}

/// The element under a point of the top page, if any. A frame from another process shows as its
/// frame element, which cannot be judged further.
pub async fn at_point(t: &LiveTab, x: f64, y: f64) -> Result<Option<NodeRef>> {
    Ok(crate::top::under(t, &t.session, (x, y)).await.map(|backend| NodeRef {
        session: t.session.clone(),
        backend,
        role: String::new(),
        name: String::new(),
    }))
}

pub async fn object(t: &LiveTab, n: &NodeRef) -> Result<String> {
    let r =
        t.cdp.call(Some(&n.session), "DOM.resolveNode", json!({"backendNodeId": n.backend})).await.map_err(
            |e| {
                Error::new(Code::NotFound, "That element is no longer on the page.")
                    .recovery("Take a new snapshot.")
                    .detail(e.message)
            },
        )?;
    Ok(r["object"]["objectId"].as_str().unwrap_or_default().to_string())
}

/// Call `f` (a function source, `this` is the element) and return its value.
pub async fn on(t: &LiveTab, n: &NodeRef, f: &str, args: Vec<Value>) -> Result<Value> {
    let id = object(t, n).await?;
    let args: Vec<Value> = args.into_iter().map(|a| json!({"value": a})).collect();
    let r = t.cdp.call(Some(&n.session), "Runtime.callFunctionOn", json!({"objectId": id, "functionDeclaration": f, "arguments": args, "returnByValue": true, "awaitPromise": true})).await?;
    if let Some(e) = r.get("exceptionDetails") {
        return Err(Error::internal("page script failed").detail(e.to_string()));
    }
    Ok(r["result"]["value"].clone())
}

/// What an element is, for judging what pressing it would do. It climbs from the node to the
/// control around it (an icon inside a button is the button). A field's label is its own label,
/// name or placeholder: never what was typed into it.
pub const INSPECT: &str = r#"function(){
  let e = this.nodeType === 1 ? this : this.parentElement; if (!e) return {};
  e = e.closest('a[href],button,input,textarea,select,summary,label,[contenteditable=""],[contenteditable=true],[role=button],[role=link],[role=tab],[role=menuitem],[role=checkbox],[role=switch],[role=textbox],[role=searchbox],[role=combobox],[role=option]') || e;
  const tag = e.tagName.toLowerCase(), kind = String(e.type || e.getAttribute('type') || '').toLowerCase(), role = e.getAttribute('role') || '';
  const f = e.form || e.closest('form');
  const editable = e.isContentEditable || tag === 'textarea' || (tag === 'input' && !['submit','button','image','reset','checkbox','radio','file','range','color','hidden'].includes(kind)) || ['textbox','searchbox','combobox'].includes(role);
  const clip = s => String(s || '').replace(/\s+/g, ' ').trim().slice(0, 200);
  const labelled = () => { const id = e.getAttribute('aria-labelledby'); if (id) { const l = id.split(' ').map(i => document.getElementById(i)).filter(Boolean).map(x => x.innerText).join(' '); if (l.trim()) return l; } return ''; };
  let text;
  if (editable) {
    const lab = (e.labels && e.labels[0] && e.labels[0].innerText) || '';
    text = clip(e.getAttribute('aria-label') || labelled() || lab || e.getAttribute('placeholder') || e.getAttribute('data-placeholder') || e.getAttribute('aria-placeholder') || e.name || e.id || e.title);
  } else if (tag === 'body' || tag === 'html') {
    text = '';
  } else {
    text = clip(e.getAttribute('aria-label') || labelled() || e.innerText || (kind === 'submit' || kind === 'button' ? e.value : '') || e.title || e.alt || (e.querySelector && e.querySelector('img[alt]') ? e.querySelector('img[alt]').alt : ''));
  }
  let submit = '', method = '', action = '';
  if (f) { const b = f.querySelector('button:not([type=button]):not([type=reset]), input[type=submit], input[type=image]'); if (b) submit = clip(b.getAttribute('aria-label') || b.innerText || b.value);
    // The button that sends it may say where to and how, instead of the form.
    const by = editable ? b : e, own = n => by && by.getAttribute('form' + n);
    method = String(own('method') || f.getAttribute('method') || 'get').toLowerCase();
    try { action = new URL(own('action') || f.getAttribute('action') || '', document.baseURI).href; } catch (_) {} }
  const href = tag === 'a' && e.href ? String(e.href) : '';
  let same_page = false;
  if (href) { try { const u = new URL(href, location.href); same_page = u.protocol === 'javascript:' || (u.origin + u.pathname + u.search === location.origin + location.pathname + location.search); } catch (_) { same_page = true; } }
  const nm = String(e.name || e.id || '').toLowerCase();
  const search = kind === 'search' || role === 'searchbox' || !!e.closest('[role=search]') || (editable && ['q','query','search','s','keyword','keywords','search_query','searchterm'].includes(nm));
  let names = '', beside = '', digits = 0;
  if (editable) {
    const ids = s => String(s || '').split(' ').map(i => i && document.getElementById(i)).filter(Boolean).map(x => x.innerText).join(' ');
    names = clip([e.getAttribute('aria-label'), labelled(), ...[...(e.labels || [])].map(l => l.innerText), e.getAttribute('placeholder'), e.getAttribute('data-placeholder'), e.name, e.id, e.title, ids(e.getAttribute('aria-describedby'))].filter(Boolean).join(' '));
    if (tag === 'input') {
      for (let p = e.parentElement, i = 0; p && i < 4; p = p.parentElement, i++) { const s = clip(p.innerText); if (s.length >= 200) break; beside = s; }
      const numeric = ['numeric', 'decimal', 'tel'].includes(String(e.inputMode || '').toLowerCase()) || ['tel', 'number'].includes(kind) || /^\[0-9\]|^\\d|^\[\\d/.test(e.getAttribute('pattern') || '');
      const most = e.maxLength > 0 ? e.maxLength : 0;
      if (most === 1 || (numeric && most > 0 && most <= 8)) digits = most;
    }
  }
  return { names, beside, digits, tag, kind, role, text, href, same_page, rel: String(e.rel || '').toLowerCase(),
    in_form: !!f, form_action: action, form_get: !!f && method === 'get' && !f.querySelector('input[type=password]'),
    form_has_password: !!f && !!f.querySelector('input[type=password]'), form_has_card: !!f && !!f.querySelector('[autocomplete*="cc-" i]'),
    autocomplete: String(e.getAttribute('autocomplete') || '').toLowerCase(), submit_text: submit,
    editable, search, expander: e.hasAttribute('aria-expanded') || tag === 'summary', popup: !!e.getAttribute('aria-haspopup') && e.getAttribute('aria-haspopup') !== 'false',
    tab: role === 'tab', in_nav: !!e.closest('nav,[role=navigation]'), in_challenge: false };
}"#;

/// What the element is, for deciding what pressing it would do.
pub async fn inspect(t: &LiveTab, n: &NodeRef) -> Result<Element> {
    let v = on(t, n, INSPECT, vec![]).await?;
    let mut e: Element = serde_json::from_value(v).unwrap_or_default();
    if n.session != t.session {
        let url = lock(&t.frames)
            .iter()
            .find(|f| f.session == n.session)
            .map(|f| f.url.clone())
            .unwrap_or_default();
        e.in_challenge = challenge(&[url], "").is_some();
    }
    if e.text.is_empty() && !e.editable {
        e.text = n.name.clone();
    }
    Ok(e)
}

/// The element that has focus, wherever on the page it is: in a frame of the same site, behind a
/// shadow root, or in a frame of another site. `None` when it cannot be told.
pub async fn focused(t: &LiveTab) -> Result<Option<Element>> {
    const DEEP: &str = "(() => { let e = document.activeElement; for (let n = 0; e && n < 20; n++) { if (e.shadowRoot && e.shadowRoot.activeElement) { e = e.shadowRoot.activeElement; continue; } if (e.tagName === 'IFRAME') { try { const d = e.contentDocument; if (d && d.activeElement) { e = d.activeElement; continue; } } catch (_) {} } break; } return e; })()";
    let look = async |session: &str| -> Result<Option<Element>> {
        let v = json!({ "expression": DEEP });
        let r = t.cdp.call(Some(session), "Runtime.evaluate", v).await?;
        let Some(id) = r["result"]["objectId"].as_str() else { return Ok(None) };
        let f = json!({"objectId": id, "functionDeclaration": INSPECT, "returnByValue": true});
        let v = t.cdp.call(Some(session), "Runtime.callFunctionOn", f).await?;
        Ok(serde_json::from_value(v["result"]["value"].clone()).ok())
    };
    let top = look(&t.session).await?;
    if top.as_ref().is_none_or(|e| e.tag != "iframe") {
        return Ok(top);
    }
    // In a frame that runs in another process: ask the one that has the focus.
    let frames: Vec<String> = lock(&t.frames).iter().map(|f| f.session.clone()).collect();
    for s in frames {
        let has = json!({"expression": "document.hasFocus() && !!document.activeElement && !['BODY','HTML','IFRAME'].includes(document.activeElement.tagName)", "returnByValue": true});
        if t.cdp.call(Some(&s), "Runtime.evaluate", has).await.is_ok_and(|v| v["result"]["value"] == true) {
            return look(&s).await;
        }
    }
    Ok(top)
}

const TEXT: &str = r#"(() => {
  const out = []; let n = 0;
  const walk = r => {
    for (const e of r.querySelectorAll('*')) {
      if (++n > 60000) { out.push('¤'); return; }
      for (const a of ['aria-label', 'placeholder', 'alt', 'title']) { const v = e.getAttribute(a); if (v) out.push(v); }
      if (e.tagName === 'INPUT' && ['submit', 'button', 'reset'].includes(e.type)) out.push(e.value);
      if (e.shadowRoot) { for (const c of e.shadowRoot.children) if (!/^(STYLE|SCRIPT)$/.test(c.tagName)) out.push(c.innerText || c.textContent || ''); walk(e.shadowRoot); }
      if (e.tagName === 'IFRAME') { try { const d = e.contentDocument; if (d && d.body) { out.push(d.body.innerText); walk(d); } } catch (_) {} }
    }
  };
  if (document.body) { out.push(document.body.innerText); walk(document); }
  out.push(document.title);
  return out.join('\n');
})()"#;

/// Everything written on the page, with what stands in open shadow roots, frames of the same site,
/// and the names of its controls; then that of its other frames.
pub async fn all_text(t: &LiveTab) -> Option<String> {
    let mut out = String::new();
    let sessions: Vec<String> =
        std::iter::once(t.session.clone()).chain(lock(&t.frames).iter().map(|f| f.session.clone())).collect();
    for (n, s) in sessions.iter().enumerate() {
        let v = json!({"expression": TEXT, "returnByValue": true});
        let r = t.cdp.call(Some(s), "Runtime.evaluate", v).await.ok();
        match r.and_then(|r| r["result"]["value"].as_str().map(str::to_string)) {
            Some(text) => out.push_str(&text),
            None if n == 0 => return None,
            None => {}
        }
        out.push('\n');
    }
    Some(out)
}

/// The element's centre, in the coordinates of its own frame.
pub async fn middle(t: &LiveTab, n: &NodeRef) -> Result<(f64, f64)> {
    let _ =
        t.cdp.call(Some(&n.session), "DOM.scrollIntoViewIfNeeded", json!({"backendNodeId": n.backend})).await;
    let q = t
        .cdp
        .call(Some(&n.session), "DOM.getContentQuads", json!({"backendNodeId": n.backend}))
        .await
        .map_err(|e| {
            Error::new(Code::NotAllowedNow, "That element cannot be pressed: it is hidden or has no size.")
                .recovery("Take a new snapshot and pick a visible element.")
                .detail(e.message)
        })?;
    let quad = q["quads"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| Error::new(Code::NotAllowedNow, "That element is not visible."))?;
    let xs: Vec<f64> = quad.iter().step_by(2).filter_map(Value::as_f64).collect();
    let ys: Vec<f64> = quad.iter().skip(1).step_by(2).filter_map(Value::as_f64).collect();
    let (x, y) =
        (xs.iter().sum::<f64>() / xs.len().max(1) as f64, ys.iter().sum::<f64>() / ys.len().max(1) as f64);
    Ok((x, y))
}

/// Send an input event. A dialog the page opens in answer blocks the event's reply until it is
/// answered, so return as soon as one shows.
pub async fn input(t: &LiveTab, method: &str, params: Value) -> Result<()> {
    let call = t.cdp.call(Some(&t.session), method, params);
    let dialog = async {
        loop {
            tokio::time::sleep(Duration::from_millis(40)).await;
            if lock(&t.dialog).is_some() {
                return;
            }
        }
    };
    tokio::select! {
        r = call => r.map(|_| ()),
        _ = dialog => Ok(()),
    }
}

pub async fn mouse(t: &LiveTab, kind: &str, x: f64, y: f64, button: &str, clicks: u32) -> Result<()> {
    input(t, "Input.dispatchMouseEvent", json!({"type": kind, "x": x, "y": y, "button": button, "clickCount": clicks, "buttons": if kind == "mousePressed" || (kind == "mouseMoved" && button == "left") { 1 } else { 0 }})).await?;
    Ok(())
}

pub async fn click_at(t: &LiveTab, x: f64, y: f64, button: &str, count: u32) -> Result<()> {
    mouse(t, "mouseMoved", x, y, "none", 0).await?;
    for c in 1..=count.max(1) {
        mouse(t, "mousePressed", x, y, button, c).await?;
        mouse(t, "mouseReleased", x, y, button, c).await?;
        if lock(&t.dialog).is_some() {
            break;
        }
    }
    Ok(())
}

/// A key by its DOM name (`Enter`, `Tab`, `ArrowDown`, `a`), with modifiers like `Control+a`.
pub async fn key(t: &LiveTab, combo: &str) -> Result<()> {
    let parts: Vec<&str> = combo.split('+').collect();
    let (mods, k) = parts.split_at(parts.len() - 1);
    let k = k[0];
    let mut m = 0;
    for p in mods {
        m |= match p.to_lowercase().as_str() {
            "alt" | "option" => 1,
            "control" | "ctrl" => 2,
            "meta" | "cmd" | "command" => 4,
            "shift" => 8,
            other => return Err(Error::invalid(format!("Unknown modifier key \"{other}\"."))),
        };
    }
    let (code, vk, text): (String, i64, Option<String>) = match k {
        "Enter" | "Return" | "NumpadEnter" | "\r" | "\n" => ("Enter".into(), 13, Some("\r".into())),
        "Tab" => ("Tab".into(), 9, None),
        "Escape" => ("Escape".into(), 27, None),
        "Backspace" => ("Backspace".into(), 8, None),
        "Delete" => ("Delete".into(), 46, None),
        "Space" | " " => ("Space".into(), 32, Some(" ".into())),
        "ArrowUp" => ("ArrowUp".into(), 38, None),
        "ArrowDown" => ("ArrowDown".into(), 40, None),
        "ArrowLeft" => ("ArrowLeft".into(), 37, None),
        "ArrowRight" => ("ArrowRight".into(), 39, None),
        "Home" => ("Home".into(), 36, None),
        "End" => ("End".into(), 35, None),
        "PageUp" => ("PageUp".into(), 33, None),
        "PageDown" => ("PageDown".into(), 34, None),
        s if s.chars().count() == 1 => {
            let c = s.chars().next().unwrap_or(' ');
            let up = c.to_ascii_uppercase();
            let code = if c.is_ascii_alphabetic() {
                format!("Key{up}")
            } else if c.is_ascii_digit() {
                format!("Digit{c}")
            } else {
                String::new()
            };
            (code, up as i64, if m & 7 == 0 { Some(s.to_string()) } else { None })
        }
        other => {
            return Err(Error::invalid(format!("Unknown key \"{other}\"."))
                .recovery("Use names like Enter, Tab, Escape, ArrowDown, or a single character."));
        }
    };
    let key_name = if k == "Space" { " " } else { k };
    let mut down = json!({"type": if text.is_some() { "keyDown" } else { "rawKeyDown" }, "key": key_name, "code": code, "windowsVirtualKeyCode": vk, "modifiers": m});
    if let Some(tx) = &text {
        down["text"] = json!(tx);
    }
    input(t, "Input.dispatchKeyEvent", down).await?;
    if lock(&t.dialog).is_none() {
        input(t, "Input.dispatchKeyEvent", json!({"type": "keyUp", "key": key_name, "code": code, "windowsVirtualKeyCode": vk, "modifiers": m})).await?;
    }
    Ok(())
}

/// Wait until the page has settled: loaded, and no requests for a moment. Gives up quietly.
pub async fn settle(t: &LiveTab, max: Duration) {
    let start = Instant::now();
    tokio::time::sleep(Duration::from_millis(60)).await;
    while start.elapsed() < max {
        if lock(&t.dialog).is_some() {
            return;
        }
        let ready = eval(t, "document.readyState")
            .await
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        let now = crate::hub::wall();
        // Requests open for seconds (streams, long polls) do not count as loading.
        let busy = lock(&t.inflight).values().any(|&at| now - at < 3000);
        let quiet = !busy && now - t.last_net.load(Ordering::SeqCst) > 350;
        if ready == "complete" && quiet || lock(&t.dialog).is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
}

/// The readable text of the top frame and same-process frames.
pub async fn read_text(t: &LiveTab) -> Result<String> {
    let v = eval(t, r#"(() => { const parts = [document.body ? document.body.innerText : ''];
        for (const f of document.querySelectorAll('iframe')) { try { const d = f.contentDocument; if (d && d.body) parts.push('\n[frame ' + f.src + ']\n' + d.body.innerText); } catch (e) {} }
        return parts.join('\n'); })()"#).await?;
    let mut s = v.as_str().unwrap_or("").to_string();
    let frames = lock(&t.frames).clone();
    for f in frames {
        if let Ok(r) = t
            .cdp
            .call(
                Some(&f.session),
                "Runtime.evaluate",
                json!({"expression": "document.body ? document.body.innerText : ''", "returnByValue": true}),
            )
            .await
        {
            let _ = write!(s, "\n[frame {}]\n{}", f.url, r["result"]["value"].as_str().unwrap_or(""));
        }
    }
    Ok(s)
}
