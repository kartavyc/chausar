//! A live view may borrow an agent's tab until it leaves. The durable handoff machine
//! still owns explicit requests and takeovers. A stale view cannot release either.
use crate::hub::{Hub, LiveTab, load};
use crate::model::TabState;
use crate::ops::{check_turn, input_event};
use crate::page;
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Kernel, Op, Result, Setup, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio::sync::MutexGuard;
use tokio::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(30);

pub(crate) struct Lease {
    viewer: Option<String>,
    id: String,
    document: String,
    until: Instant,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ForegroundInput {
    tab: String,
    viewer: Option<String>,
    document: Option<String>,
    #[serde(default)]
    lease: Option<String>,
    #[serde(default)]
    events: Vec<Value>,
    #[serde(default)]
    release: bool,
}

#[derive(Serialize, JsonSchema)]
struct ForegroundView {
    lease: String,
}

fn stale() -> Error {
    Error::conflict("This live view no longer has control. Check the tab again.")
}

// Serialize the final keyboard, mouse or navigation dispatch with a change of hands.
// A page lookup or approval may have been waiting while the person took control.
pub(crate) async fn dispatch<'a>(
    c: &Ctx,
    t: &'a LiveTab,
    generation: usize,
    document: Option<&Arc<()>>,
) -> Result<MutexGuard<'a, Option<Lease>>> {
    let mut guard = t.control.lock().await;
    let hub = Hub::of(&c.k)?;
    check_turn(c, &t.id)?;
    if t.control_generation.load(Ordering::SeqCst) != generation
        || !hub.live(&t.id).is_some_and(|live| std::ptr::eq(t, live.as_ref()))
    {
        return Err(stale());
    }
    if crate::checkout::tracking(t) && !crate::checkout::inspect(&c.k, &hub, t, &mut guard).await? {
        return Err(crate::checkout::unavailable());
    }
    if document.is_some_and(|id| !Arc::ptr_eq(id, &t.refs.lock().unwrap_or_else(|p| p.into_inner()).document))
    {
        return Err(stale());
    }
    Ok(guard)
}

fn end(k: &Kernel, t: &LiveTab, lease: &mut Option<Lease>) {
    *lease = None;
    t.refs.lock().unwrap_or_else(|p| p.into_inner()).invalidate();
    t.control_changed();
    t.person.store(false, Ordering::SeqCst);
    k.signal(Some(&t.workspace_id), &t.id, "control", json!({"by":"agent"}));
}

fn expire(k: Kernel, t: &Arc<LiveTab>, id: String) {
    let weak = Arc::downgrade(t);
    tokio::spawn(async move {
        let mut until = Instant::now() + IDLE;
        loop {
            tokio::time::sleep_until(until).await;
            let Some(t) = weak.upgrade() else { return };
            let mut guard = t.control.lock().await;
            let Some(lease) = guard.as_ref().filter(|l| l.id == id) else { return };
            until = lease.until;
            if Instant::now() >= until {
                end(&k, &t, &mut guard);
                return;
            }
        }
    });
}

pub(crate) fn review_changes(c: &Ctx, t: &LiveTab) -> Result<()> {
    let gate = Hub::of(&c.k)?.gate(&c.k, c.workspace()?, &t.profile_id)?;
    if !t.changes.lock().unwrap_or_else(|p| p.into_inner()).is_empty()
        && gate.standing(&t.address()) != crate::gate::Standing::Work
    {
        gate.unseen(&t.id);
    }
    Ok(())
}

pub(crate) async fn input(
    c: &Ctx,
    t: &Arc<LiveTab>,
    viewer: Option<&str>,
    document: Option<&str>,
    events: &[Value],
) -> Result<()> {
    let gate = Hub::of(&c.k)?.gate(&c.k, c.workspace()?, &t.profile_id)?;
    if viewer.is_some() && document.is_none() {
        return Err(stale());
    }
    let mut acted = false;
    for e in events.iter().take(200) {
        let (method, p) = input_event(e)?;
        // Each press can navigate before its release, even in a single packet.
        if let Some(id) = document
            && !t.matches_view(id).await
        {
            return Err(stale());
        }
        t.check_viewer(c, viewer)?;
        if matches!(e["type"].as_str(), Some("mousePressed" | "mouseReleased" | "keyDown" | "char"))
            || method == "Input.insertText"
        {
            acted = true;
            gate.used_by_owner(&c.k)?;
            t.person.store(true, Ordering::SeqCst);
            gate.owner_pressed(&t.id);
        }
        page::input(t, method, p).await?;
        if e["kind"] == "wheel" {
            t.settle_scroll(&c.k);
        }
    }
    if acted && let Ok((url, _)) = page::location(t).await {
        crate::agreement::ACTIVITY.bump(&t.profile_id, &url);
    }
    Ok(())
}

async fn foreground(c: Ctx, i: ForegroundInput) -> Result<ForegroundView> {
    let ws = c.workspace()?;
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can use this live view."));
    }
    let hub = Hub::of(&c.k)?;
    let t = hub.live(&i.tab).filter(|t| t.workspace_id == ws).ok_or_else(stale)?;
    let mut guard = t.control.lock().await;
    if load(&c.k, ws, &i.tab)?.state != TabState::Agent {
        return Err(stale());
    }
    if crate::checkout::tracking(&t) && !crate::checkout::inspect(&c.k, &hub, &t, &mut guard).await? {
        return Err(stale());
    }
    c.before_acting()?;
    if !i.release {
        t.check_viewer(&c, i.viewer.as_deref())?;
    }
    // A dead socket cannot return its lease. Let the reconnected view
    // borrow immediately without waiting for the idle deadline.
    if guard.as_ref().and_then(|l| l.viewer.as_deref()).is_some_and(|name| !t.viewer_open(name)) {
        end(&c.k, &t, &mut guard);
    }
    if let Some(lease) = guard.as_mut() {
        if (!i.release && lease.viewer != i.viewer) || Some(&lease.id) != i.lease.as_ref() {
            return Err(stale());
        }
        if i.release || lease.until <= Instant::now() {
            end(&c.k, &t, &mut guard);
            return if i.release { Ok(ForegroundView { lease: String::new() }) } else { Err(stale()) };
        }
        if i.document.as_ref() != Some(&lease.document)
            || (i.events.is_empty() && !t.matches_view(&lease.document).await)
        {
            end(&c.k, &t, &mut guard);
            return Err(stale());
        }
        lease.until = Instant::now() + IDLE;
    } else {
        let first = i.events.first().ok_or_else(stale)?;
        if i.release
            || i.lease.is_some()
            || t.watching.load(Ordering::SeqCst) == 0
            || !matches!(
                (first["kind"].as_str(), first["type"].as_str()),
                (Some("mouse"), Some("mousePressed"))
                    | (Some("key"), Some("keyDown"))
                    | (Some("wheel" | "text"), _)
            )
        {
            return Err(stale());
        }
        let document = i.document.as_deref().ok_or_else(stale)?;
        if !t.matches_view(document).await {
            return Err(stale());
        }
        hub.select_headless(&t).await?;
        review_changes(&c, &t)?;
        let id = new_id("view");
        *guard = Some(Lease {
            viewer: i.viewer.clone(),
            id: id.clone(),
            document: document.into(),
            until: Instant::now() + IDLE,
        });
        t.person.store(true, Ordering::SeqCst);
        t.control_changed();
        t.refs.lock().unwrap_or_else(|p| p.into_inner()).invalidate();
        expire(c.k.clone(), &t, id);
        c.k.signal(Some(ws), &i.tab, "control", json!({"by":"foreground"}));
    }
    if let Err(e) = input(&c, &t, i.viewer.as_deref(), i.document.as_deref(), &i.events).await {
        end(&c.k, &t, &mut guard);
        return Err(e);
    }
    Ok(ForegroundView { lease: guard.as_ref().ok_or_else(stale)?.id.clone() })
}

pub fn register(s: &mut Setup) {
    s.ops.add(Op::new(Effect::Act, "browser.foreground", "Use a tab while it is open").ui_only(), foreground);
}
