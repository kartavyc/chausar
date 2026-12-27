//! Only the host can select a window and inspect the masked preview.
use super::*;

// The host can still identify the approved window while Stop can prevent
// collection. No window name goes to the other device or the activity log.
pub(super) fn host_label(c: &Ctx, s: &Session) -> Result<Option<String>> {
    if !c.is_host_owner() || s.state != ViewState::Ready {
        return Ok(None);
    }
    let screen = display(&c.k)?;
    let slot = screen.picture.lock().map_err(|_| changed())?;
    Ok(slot.as_ref().filter(|p| p.request.id == s.id && p.request.turn == s.turn).map(|p| p.label.clone()))
}

pub(super) async fn take(c: &Ctx, i: ViewPreview) -> Result<WindowPicture> {
    host(c)?;
    crate::capability::require_picture(c).await?;
    let n = ops::native(c)?;
    let access = Access::start(c)?;
    let guard = c.clone();
    let ViewPreview { request, pid, window, live } = i;
    let waiting = pending(live);
    team::verify(c, &request, waiting).await?;
    let pending = request.clone();
    c.read(|db| check(c, db, &pending, waiting))?;
    let (app_key, label, bytes, target) = crate::desktop::read(c, move || {
        let computer = &*n.0;
        let app = computer.apps()?.into_iter().find(|a| a.pid == pid).ok_or_else(changed)?;
        let app_key = safety::key(&app);
        if let Some(why) = safety::blocked(&app) {
            return Err(Error::new(Code::Denied, why));
        }
        let authorize = || {
            guard.read(|db| {
                let s = check(&guard, db, &pending, waiting)?;
                if !sessions::allowed(db, &s.ws, &app_key)? {
                    return Err(Error::new(Code::Denied, "The owner has not allowed that app."));
                }
                Ok(())
            })
        };
        authorize()?;
        let target = live.then(|| live::Target::pin(computer, &app, window)).transpose()?;
        let picture = match &target {
            Some(t) => t.picture(computer, false, authorize),
            None => {
                ops::window_picture(computer, &app, Some(window), None, pending.id.starts_with("review_"))
            }
        };
        computer.put_back();
        let bytes = picture?;
        if bytes.len() > 12 * 1024 * 1024 {
            return Err(Error::invalid("The picture is too large. Make the window smaller and try again."));
        }
        if !computer.apps()?.contains(&app) || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(changed());
        }
        Ok((app_key, format!("{} · #{}", app.name, window), bytes, target))
    })
    .await?;
    crate::capability::require_picture(c).await?;
    let png = WindowPicture {
        live_window: target.as_ref().map(live::Target::label),
        preview: new_id("preview"),
        base64: base64::engine::general_purpose::STANDARD.encode(bytes),
    };
    let result = c.write(|tx| {
        let s = check(c, tx, &request, waiting)?;
        if !sessions::allowed(tx, &s.ws, &app_key)? {
            return Err(changed());
        }
        *display(&c.k)?.picture.lock().unwrap_or_else(|p| p.into_inner()) =
            Some(Picture { request, app_key, label, target, png: png.clone() });
        Ok(png)
    });
    if let Err(e) = access.check(c) {
        discard(&c.k);
        return Err(e);
    }
    result
}
