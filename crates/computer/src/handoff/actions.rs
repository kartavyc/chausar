use super::*;
use crate::model::{ControlEvent, ControlMachine};
use crate::ops::{self, blocking, control_id};
use crate::platform::WindowScroll;
use chausar_kernel::{Effect, Empty, Op, new_id};
use serde::Deserialize;
use std::cell::Cell;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SelectWindow {
    id: String,
    pid: i32,
    window: u32,
}

#[derive(Serialize, JsonSchema)]
struct Reviewed {
    review: String,
    window: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Approval {
    id: String,
    review: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Scroll {
    id: String,
    next: u32,
    direction: WindowScroll,
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("computer.handoff_request", "Request a window control handoff").ui_only().timeout(50),
        |c: Ctx, _: Empty| async move {
            let device = view::viewer(&c)?;
            let ws = c.workspace()?;
            adapter(&c.k)?;
            expire(&c.k)?;
            let handoffs = handoffs(&c.k)?;
            let peer = Attend::new(&c)?;
            let id = c.write(|tx| {
                let mut state = handoffs.lock()?;
                let task = state.task.clone().filter(|t| t.ws == ws).ok_or_else(changed)?;
                task.pick(&c.k, tx, None)?;
                let d = view::device(&c.k, tx, device)?.ok_or_else(changed)?;
                if state.request.is_some() {
                    return Err(changed());
                }
                let now = Tick::now(tx.now);
                let request = Request {
                    id: new_id("handoff"),
                    task,
                    device: device.into(),
                    grant: d.grant,
                    requested: now,
                    peer_tick: now,
                    peer: peer.0.clone(),
                    stage: Stage::Waiting { nonce: String::new(), review: None },
                };
                event(tx, &request, "handoff_requested")?;
                let id = request.id.clone();
                state.request = Some(request);
                Ok(id)
            })?;
            attend(&c, &id, peer).await
        },
    );
    s.ops.add(
        Op::write("computer.handoff_review", "Review one window for control").ui_only(),
        |c: Ctx, i: SelectWindow| async move {
            view::host(&c)?;
            let reviewing_host = c.client_connection().cloned().ok_or_else(changed)?;
            let handoffs = handoffs(&c.k)?;
            let nonce = new_id("review");
            let pick = c.read(|db| {
                let mut state = handoffs.lock()?;
                let request = checked_request(&mut state, &c, db, &i.id)?;
                let pick = request.task.pick(&c.k, db, None)?;
                let Stage::Waiting { nonce: current, review } = &mut request.stage else {
                    return Err(changed());
                };
                *current = nonce.clone();
                *review = None;
                Ok(pick)
            })?;
            let n = adapter(&c.k)?;
            let guard = c.clone();
            let target = blocking(move || {
                let app = pick.app();
                if app.pid != i.pid {
                    return Err(changed());
                }
                pick.verify(&guard, &*n.0)?;
                crate::capability::control(&n.0.permissions())?;
                let windows = n.0.windows()?;
                let window = windows
                    .iter()
                    .find(|w| w.id == i.window)
                    .filter(|w| w.belongs_to(app) && w.unique_in(&windows))
                    .filter(|w| w.title.as_deref().is_some_and(|t| !t.trim().is_empty()))
                    .ok_or_else(changed)?;
                let generation =
                    n.0.window_control()
                        .and_then(|a| a.generation(app, window, false))
                        .ok_or_else(changed)?;
                Ok(Target { app: app.clone(), window: window.clone(), generation })
            })
            .await?;
            let n = adapter(&c.k)?;
            c.write(|tx| {
                let mut state = handoffs.lock()?;
                let request = checked_request(&mut state, &c, tx, &i.id)?;
                if !target.current(&n, false) {
                    return Err(changed());
                }
                let Stage::Waiting { nonce: current, review } = &mut request.stage else {
                    return Err(changed());
                };
                if *current != nonce || !reviewing_host.is_open() {
                    return Err(changed());
                }
                let result = Reviewed { review: nonce, window: target.title() };
                *review = Some(Review { id: result.review.clone(), target, host: reviewing_host });
                Ok(result)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "computer.handoff_allow", "Allow attended window control")
            .ui_only()
            .timeout(20),
        |c: Ctx, i: Approval| async move {
            view::host(&c)?;
            let n = adapter(&c.k)?;
            let handoffs = handoffs(&c.k)?;
            let host = Attend::new(&c)?;
            {
                let _input = handoffs.input()?;
                c.write(|tx| {
                    let mut state = handoffs.lock()?;
                    let s = checked_request(&mut state, &c, tx, &i.id)?;
                    let Stage::Waiting { review: Some(review), .. } = &s.stage else { return Err(changed()) };
                    if review.id != i.review
                        || !review.host.matches(&host.0.connection)
                        || !host.0.live()
                        || !review.target.current(&n, true)
                    {
                        return Err(changed());
                    }
                    let id = control_id(&s.task.ws);
                    tx.advance::<ControlMachine>(&id, ControlEvent::HandOver, None)?;
                    let revision =
                        tx.query_row("SELECT revision FROM computer_control WHERE id=?", [&id], |r| {
                            r.get(0)
                        })?;
                    event(tx, s, "handoff_allowed")?;
                    ops::record(tx, &s.task.ws, "owner", None, &json!({"do":"handoff_allowed"}), "done")?;
                    let Stage::Waiting { review: Some(review), .. } = std::mem::replace(
                        &mut s.stage,
                        Stage::Waiting { nonce: String::new(), review: None },
                    ) else {
                        return Err(changed());
                    };
                    let now = Tick::now(tx.now);
                    s.stage = Stage::Active(Active {
                        review,
                        revision,
                        started: now,
                        host_tick: now,
                        host: host.0.clone(),
                        next: 1,
                    });
                    Ok(())
                })?;
            }
            attend(&c, &i.id, host).await
        },
    );
    s.ops.add(
        Op::write("computer.handoff_attend", "Confirm the window handoff is attended").ui_only(),
        |c: Ctx, i: chausar_kernel::ById| async move {
            let handoffs = handoffs(&c.k)?;
            c.read(|db| {
                let mut state = handoffs.lock()?;
                let request = checked_request(&mut state, &c, db, &i.id)?;
                let now = Tick::now(c.k.now());
                if c.is_host_owner() {
                    let Stage::Active(active) = &mut request.stage else { return Err(changed()) };
                    if !active.host.belongs(&c) {
                        return Err(changed());
                    }
                    active.host_tick = now;
                } else {
                    request.peer_tick = now;
                }
                Ok(DONE)
            })
        },
    );
    s.ops.add(
        Op::write("computer.handoff_end", "End the window control handoff").ui_only(),
        |c: Ctx, i: chausar_kernel::ById| async move {
            let handoffs = handoffs(&c.k)?;
            c.write(|tx| {
                let mut state = handoffs.lock()?;
                let request = state.request.as_ref().filter(|s| s.belongs(&c, &i.id)).ok_or_else(changed)?;
                event(tx, request, "handoff_ended")?;
                state.request = None;
                Ok(DONE)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Act, "computer.handoff_scroll", "Scroll the approved window").ui_only(),
        |c: Ctx, i: Scroll| async move {
            view::viewer(&c)?;
            let n = adapter(&c.k)?;
            let handoffs = handoffs(&c.k)?;
            let lease = handoffs.input()?;
            blocking(move || {
                let _lease = lease;
                let attempted = Cell::new(false);
                let result = c.write(|tx| {
                    let mut state = handoffs.lock()?;
                    let request = checked_request(&mut state, &c, tx, &i.id)?;
                    let Stage::Active(active) = &mut request.stage else { return Err(changed()) };
                    if active.next != i.next {
                        return Err(changed());
                    }
                    let target = active.review.target.clone();
                    active.next += 1;
                    // The writer orders dispatch with Stop, role changes and grant revocation.
                    // The adapter checks the pinned native window and attendance at dispatch.
                    let authorize = || !c.cancel.is_cancelled() && request.remaining(&c.k) > 0;
                    let native = n.0.window_control().ok_or_else(changed)?;
                    attempted.set(true);
                    let action = native.scroll_window(
                        &target.app,
                        &target.window,
                        target.generation,
                        i.direction,
                        &authorize,
                    );
                    if action.is_err() {
                        event(tx, request, "handoff_ended")?;
                        state.request = None;
                    }
                    Ok(action.is_ok())
                });
                match result {
                    Ok(true) => Ok(DONE),
                    _ if attempted.get() => {
                        if let Some(s) = handoffs.lock()?.request.as_ref().filter(|s| s.id == i.id) {
                            s.peer.open.store(false, Ordering::SeqCst);
                        }
                        Err(Error::new(
                            Code::Uncertain,
                            "Window input could not be confirmed. The handoff ended.",
                        ))
                    }
                    Err(e) => Err(e),
                    Ok(false) => Err(changed()),
                }
            })
            .await
        },
    );
}
