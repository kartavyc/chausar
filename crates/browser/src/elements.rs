//! Match visible page boxes to the refs an agent gets from browser.snapshot. The owner picks
//! locally. Neither the owner’s words nor the client’s pointer ever enter the website.
use crate::hub::{Hub, LiveTab};
use crate::model::TabState;
use crate::ops::check_turn;
use crate::reader::{frame, unavailable};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup, new_id};
use futures::{StreamExt, stream};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
struct PickIn {
    tab: String,
    /// Return excerpts only for the refs the owner has chosen to review or send.
    #[serde(default)]
    preview: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct BrowserElement {
    r#ref: String,
    /// Compare this again before using a ref. It conveys no access.
    stamp: String,
    role: String,
    label: String,
    /// Left, top, width and height as fractions of the live viewport.
    rect: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    excerpt: Option<ElementExcerpt>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
struct ElementExcerpt {
    text: String,
    nearby: String,
}

#[derive(Serialize, JsonSchema)]
struct BrowserElements {
    untrusted: bool,
    items: Vec<BrowserElement>,
    truncated: bool,
}

#[derive(Deserialize)]
struct BoxInfo {
    label: String,
    destination: String,
    rect: [f64; 4],
    excerpt: Option<ElementExcerpt>,
}

#[derive(Deserialize)]
struct Capture {
    items: Vec<BoxInfo>,
    truncated: bool,
}

async fn capture(t: &LiveTab, frame_id: &str, group: &str) -> Result<(Capture, Vec<i64>)> {
    capture_in(t.cdp.as_ref(), &t.session, frame_id, group).await
}

async fn capture_in(
    cdp: &dyn crate::cdp::Cdp,
    session: &str,
    frame_id: &str,
    group: &str,
) -> Result<(Capture, Vec<i64>)> {
    let session = Some(session);
    let world = cdp
        .call(
            session,
            "Page.createIsolatedWorld",
            json!({
                "frameId": frame_id, "worldName": "chausar-elements",
            }),
        )
        .await?;
    let context = world["executionContextId"].as_u64().ok_or_else(unavailable)?;
    let array = cdp
        .call(
            session,
            "Runtime.evaluate",
            json!({
                "contextId": context, "expression": include_str!("elements.js"), "objectGroup": group,
                "timeout": 2000,
            }),
        )
        .await?;
    let object = array["result"]["objectId"].as_str().ok_or_else(unavailable)?;
    let data = cdp
        .call(
            session,
            "Runtime.getProperties",
            json!({
                "objectId": object, "ownProperties": true,
            }),
        )
        .await?;
    let mut props: Vec<_> = data["result"]
        .as_array()
        .ok_or_else(unavailable)?
        .iter()
        .filter_map(|p| Some((p["name"].as_str()?.parse::<usize>().ok()?, &p["value"])))
        .collect();
    props.sort_by_key(|(index, _)| *index);
    let ((_, header), nodes) = props.split_first().ok_or_else(unavailable)?;
    let capture: Capture =
        serde_json::from_str(header["value"].as_str().ok_or_else(unavailable)?).map_err(|_| unavailable())?;
    if nodes.len() != capture.items.len() || nodes.len() > 100 {
        return Err(unavailable());
    }
    // Pass only Chrome's object handles, in order. Never guess from coordinates or label text.
    let objects = nodes
        .iter()
        .map(|(_, node)| node["objectId"].as_str().map(str::to_owned).ok_or_else(unavailable))
        .collect::<Result<Vec<_>>>()?;
    let ids = stream::iter(objects.into_iter().map(|object| async move {
        let desc = cdp.call(session, "DOM.describeNode", json!({"objectId": object, "depth": 0})).await?;
        desc["node"]["backendNodeId"].as_i64().ok_or_else(unavailable)
    }))
    .buffered(8)
    .collect::<Vec<Result<i64>>>()
    .await;
    Ok((capture, ids.into_iter().collect::<Result<Vec<_>>>()?))
}

/// Reuse the picker’s isolated, visible-text capture without producing agent
/// refs, action labels, destinations, neighboring text or live browser access.
pub(crate) async fn supervised_text(
    cdp: &dyn crate::cdp::Cdp,
    session: &str,
    frame: &str,
) -> Result<Vec<(i64, String)>> {
    let group = new_id("pick");
    let capture = capture_in(cdp, session, frame, &group).await;
    let _ = cdp.call(Some(session), "Runtime.releaseObjectGroup", json!({"objectGroup":group})).await;
    let (capture, ids) = capture?;
    Ok(ids
        .into_iter()
        .zip(capture.items)
        .filter_map(|(node, box_info)| box_info.excerpt.map(|excerpt| (node, excerpt.text)))
        .collect())
}

fn current(c: &Ctx, id: &str) -> Result<Arc<LiveTab>> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can pick a page element."));
    }
    let row = check_turn(c, id)?;
    // Inspecting a stale draft must never start Chrome or navigate to its last address.
    let t = Hub::of(&c.k)?.live(id).ok_or_else(unavailable)?;
    if row.state != TabState::Agent
        || t.with_owner()
        || row.checkout.is_some()
        || crate::checkout::tracking(&t)
        || row.profile_id != t.profile_id
        || t.dialog.lock().unwrap_or_else(|p| p.into_inner()).is_some()
    {
        return Err(unavailable());
    }
    Ok(t)
}

async fn elements(c: Ctx, i: PickIn) -> Result<BrowserElements> {
    let t = current(&c, &i.tab)?;
    if i.preview.len() > 8 || i.preview.iter().any(|r| r.len() > 21) {
        return Err(unavailable());
    }
    let document = t.refs.lock().unwrap_or_else(|p| p.into_inner()).document.clone();
    let before = frame(&t).await?;
    if !url::Url::parse(&before.2).is_ok_and(|u| matches!(u.scheme(), "http" | "https")) {
        return Err(unavailable());
    }
    let group = new_id("pick");
    let result = capture(&t, &before.0, &group).await;
    let _ = t.cdp.call(Some(&t.session), "Runtime.releaseObjectGroup", json!({"objectGroup":group})).await;
    let (capture, ids) = result?;
    let (visible, cut) = crate::page::picker_refs(&t, &before.0, &ids).await?;
    if frame(&t).await? != before || !Arc::ptr_eq(&current(&c, &i.tab)?, &t) {
        return Err(unavailable());
    }
    let refs = t.refs.lock().unwrap_or_else(|p| p.into_inner());
    if !Arc::ptr_eq(&document, &refs.document) {
        return Err(unavailable());
    }
    let mut items = vec![];
    let picker_id = refs.picker_id.get_or_init(|| new_id("document"));
    for (id, info) in ids.into_iter().zip(capture.items) {
        let Some(r) = refs.by_node.get(&(t.session.clone(), id)).filter(|r| visible.contains(*r)) else {
            continue;
        };
        let Some(n) = refs.by_ref.get(r) else { continue };
        if !matches!(
            n.role.as_str(),
            "button"
                | "link"
                | "heading"
                | "paragraph"
                | "image"
                | "tab"
                | "menuitem"
                | "listitem"
                | "cell"
                | "rowheader"
                | "columnheader"
                | "DisclosureTriangle"
        ) {
            continue;
        }
        // Bind the reviewed excerpt and the full label to the document and node.
        let key = json!([
            picker_id,
            t.id,
            before,
            id,
            r,
            n.role,
            n.name,
            info.label,
            info.destination,
            info.rect,
            info.excerpt,
        ]);
        items.push(BrowserElement {
            r#ref: r.clone(),
            stamp: hex::encode(Sha256::digest(key.to_string())),
            role: n.role.clone(),
            label: info.label.chars().take(160).collect(),
            rect: info.rect,
            excerpt: if i.preview.contains(r) { info.excerpt } else { None },
        });
    }
    Ok(BrowserElements { untrusted: true, items, truncated: cut || capture.truncated })
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(Op::read("browser.elements", "Pick a page element").ui_only().timeout(15), elements);
}
