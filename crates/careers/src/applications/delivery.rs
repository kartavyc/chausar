use super::*;
use chausar_kernel::{
    Kernel, Receipt,
    external::{self, ReceiptState},
};

pub(super) enum Way {
    Bridge,
    Adapter(Arc<dyn Submitter>),
}

pub(super) fn key(a: &Application) -> String {
    let prefix = if a.route == "bridge" { "verified:" } else { "" };
    format!("{prefix}application:{}:{}", a.id, a.fingerprint)
}

fn unchanged(ws: &str, a: &Application) -> Result<bool> {
    let body = serde_json::to_string(&a.pack)?;
    Ok(print(ws, &a.route, &a.candidate_id, &a.opportunity_id, &body) == a.fingerprint)
}

/// Everything that has to hold for this exact application to go out now. Looked at before the owner
/// is asked, and again when it goes.
pub(super) async fn may(c: &Ctx, i: &Submit) -> Result<(Application, Way)> {
    let id = i.id.as_str();
    let ws = c.workspace()?.to_string();
    let a = c.read(|db| get(db, id))?;
    let refuse = |why: &str| -> Result<Error> {
        access::log(c, &ws, Some(&a.candidate_id), "careers.application_submit", why)?;
        Ok(Error::new(Code::Denied, why.to_string())
            .recovery("Give the candidate the pack so they can apply themselves."))
    };
    let Some((platform, slug, allowed)) = c.read(|db| site(db, &ws, &a.pack))? else {
        return Err(refuse("There is no supported way to apply on this site for the candidate.")?);
    };
    if !allowed {
        return Err(refuse(&format!(
            "You have not allowed applications to be sent on {} for \"{slug}\".",
            platform.as_str()
        ))?);
    }
    let cfg = Config::of(c);
    let way = if a.route == "bridge" && cfg.bridge.as_ref().is_some_and(|b| b.supports(&ws, &a.pack)) {
        crate::heard::owner_only(c, "send this application")?;
        Way::Bridge
    } else if a.route != "bridge"
        && let Some(adapter) = cfg.submitters.iter().find(|s| s.platform() == platform)
    {
        Way::Adapter(adapter.clone())
    } else {
        return Err(refuse("There is no supported way to apply on this site for the candidate.")?);
    };
    if i.fingerprint != a.fingerprint || !unchanged(&ws, &a)? {
        return Err(Error::conflict("This application is not the one this was asked for.")
            .recovery("Open it again and use the fingerprint it has now."));
    }
    if a.approved.as_deref() != Some(&a.fingerprint) || a.state != ApplicationState::Approved {
        return Err(Error::new(
            Code::NotAllowedNow,
            "The candidate has not approved this exact application.",
        ));
    }
    // Their page opens with a link, and an assistant may have read the message the link was in.
    if a.approved_by.as_deref() == Some("page") && !crate::heard::is_person(&c.actor) {
        return Err(Error::new(
            Code::Denied,
            "This was approved on the candidate's page, so you have to send it yourself.",
        )
        .recovery("The owner can open it under Applications and send it."));
    }
    same_files(c, &a.pack).await?;
    let who = c.read(|db| crate::candidates::get(db, &a.candidate_id))?;
    let dom = text::domain(a.pack.link.as_deref().unwrap_or_default());
    if let Some(b) = c.read(|db| guard::sending(db, &a.candidate_id, &dom, Some(&a.pack.company)))? {
        if b.code == "employer_unknown" {
            c.write(|tx| guard::ask_employer(tx, &ws, &a.candidate_id))?;
        }
        return Err(b.err());
    }
    let (ok, why) =
        messages::consented(&c.clone().with_actor(Actor::system("careers")), &who, "service").await?;
    if !ok {
        return Err(Error::new(Code::NotAllowedNow, format!("The candidate has not agreed to this: {why}.")));
    }
    if let Some(why) = c.read(|db| out::shut(db, &ws, &a.candidate_id))? {
        return Err(Error::new(Code::NotAllowedNow, why));
    }
    Ok((a, way))
}
pub async fn submit(c: &Ctx, i: &Submit) -> Result<Application> {
    let (a, way) = may(c, i).await?;
    let (id, ws) = (i.id.as_str(), c.workspace()?.to_string());
    let who = c.read(|db| crate::candidates::name(db, &a.candidate_id))?;
    let binding = bridge::binding(&ws, &a);
    let (request, payload) = match &way {
        Way::Bridge => (
            json!({"binding":binding,"approved_by":a.approved_by,"approved_at":a.approved_at}),
            bridge::payload(c, &a).await?,
        ),
        Way::Adapter(_) => (serde_json::to_value(&a.pack)?, Value::Null),
    };
    c.write(|tx| {
        let now = get(tx, id)?;
        if now.fingerprint != a.fingerprint
            || now.approved != a.approved
            || now.route != a.route
            || now.candidate_id != a.candidate_id
            || !unchanged(&ws, &now)?
        {
            return Err(Error::conflict("This application changed after it was shown."));
        }
        tx.advance::<ApplicationMachine>(id, ApplicationEvent::Submit, None)
    })?;
    let key = key(&a);
    let done = out::submit(
        c,
        &a.candidate_id,
        &key,
        &format!("Apply for {} at {} for {}", a.pack.title, a.pack.company, who),
        request,
        || async {
            let result = match way {
                Way::Bridge => {
                    if let Err(e) = last_check(c, &ws, &a).await {
                        return Dispatch::Rejected(e);
                    }
                    bridge::send(c, &binding, payload).await
                }
                Way::Adapter(adapter) => {
                    adapter.submit(c, a.pack.link.as_deref().unwrap_or_default(), &a.pack).await
                }
            };
            match result {
                Dispatch::Confirmed(ref v) if reference(v).is_none() => {
                    Dispatch::Unknown("The employer has not confirmed this application.".into())
                }
                r => r,
            }
        },
    )
    .await;
    c.write(|tx| {
        match &done {
            Ok(r) => {
                tx.execute("UPDATE careers_applications SET receipt_id=? WHERE id=?", params![r.id, id])?;
                let reference = proof(&ws, &a, r).ok_or_else(|| external::uncertain(r))?;
                landed(tx, &ws, &a, reference)?;
            }
            Err(e) if e.code == Code::Uncertain => {
                let rid = e.data.as_ref().and_then(|d| d["receipt_id"].as_str()).map(str::to_string);
                lost(tx, &ws, &a, rid.as_deref(), &e.message)?;
            }
            Err(e) => {
                tx.advance::<ApplicationMachine>(id, ApplicationEvent::Refuse, Some(&e.message))?;
            }
        }
        Ok(())
    })?;
    done?;
    c.read(|db| get(db, id))
}

fn reference(v: &Value) -> Option<&str> {
    v["reference"].as_str().filter(|r| !r.trim().is_empty())
}

fn proof<'a>(ws: &str, a: &Application, r: &'a Receipt) -> Option<&'a str> {
    if r.tool != "careers.application_submit"
        || r.workspace_id.as_deref() != Some(ws)
        || r.key != key(a)
        || r.state != ReceiptState::Confirmed
    {
        return None;
    }
    let response = r.response.as_ref()?;
    if a.route == "bridge" {
        let binding = bridge::binding(ws, a);
        if r.request["binding"] != binding {
            return None;
        }
        bridge::verified(response, &binding)
    } else {
        reference(response)
    }
}

async fn last_check(c: &Ctx, ws: &str, a: &Application) -> Result<()> {
    let who = c.read(|db| crate::candidates::get(db, &a.candidate_id))?;
    let (ok, why) = messages::consented(c, &who, "service").await?;
    if !ok {
        return Err(Error::new(Code::NotAllowedNow, format!("The candidate has not agreed to this: {why}.")));
    }
    c.read(|db| {
        let now = get(db, &a.id)?;
        let changed = || Error::conflict("This application changed after it was shown.");
        if now.state != ApplicationState::Submitting
            || now.route != "bridge"
            || now.fingerprint != a.fingerprint
            || now.approved.as_deref() != Some(&a.fingerprint)
            || !unchanged(ws, &now)?
            || !matches!(now.approved_by.as_deref(), Some("page" | "owner"))
            || !site(db, ws, &a.pack)?.is_some_and(|(_, _, ok)| ok)
            || out::shut(db, ws, &a.candidate_id)?.is_some()
        {
            return Err(changed());
        }
        let o = opportunities::get(db, &a.opportunity_id)?;
        crate::conflicts::clear_of(db, &o.id)?;
        let role = crate::roles::get(db, o.role_id.as_deref().ok_or_else(changed)?)?;
        if !matches!(
            o.state,
            OpportunityState::Accepted | OpportunityState::Working | OpportunityState::Replied
        ) || o.candidate_id != a.candidate_id
            || o.company != a.pack.company
            || o.title != a.pack.title
            || o.url != a.pack.link
            || role.state != RoleState::Open
            || Some(&role.url) != a.pack.link.as_ref()
            || role.company != o.company
            || role.title != o.title
            || a.pack.cv.is_none()
        {
            return Err(changed());
        }
        if let Some(b) = guard::sending(db, &a.candidate_id, &role.domain, Some(&role.company))? {
            return Err(b.err());
        }
        check_answers(db, ws, &o, &a.pack.answers)?;
        for (file, kind) in [(&a.pack.cv, DocKind::Cv), (&a.pack.letter, DocKind::CoverLetter)] {
            let Some(file) = file else { continue };
            let d = documents::get(db, &file.document_id)?;
            if attach(db, &o, &d.id, kind)? != *file
                || d.state != DocumentState::Approved
                || !documents::check(db, &a.candidate_id, kind, Some(&o), &d.lines)?.problems.is_empty()
            {
                return Err(changed());
            }
        }
        Ok(())
    })
}

fn lost(tx: &Tx, ws: &str, a: &Application, rid: Option<&str>, why: &str) -> Result<()> {
    let id = &a.id;
    tx.execute("UPDATE careers_applications SET receipt_id=? WHERE id=?", params![rid, id])?;
    tx.advance::<ApplicationMachine>(id, ApplicationEvent::LoseTrack, Some(why))?;
    crate::flags::raise(
        tx,
        ws,
        Some(&a.candidate_id),
        "ops",
        &format!("uncertain:{id}"),
        &format!(
            "We cannot tell whether the application to {} arrived. Check with the employer before anything else is sent.",
            a.pack.company
        ),
    )
}

/// Startup runs after the kernel has marked interrupted receipts uncertain. A stopped process
/// may also have committed the proof just before updating the application. Never send on startup.
pub(crate) fn recover(k: &Kernel) -> Result<()> {
    k.db().write_as("system:careers", |tx| {
        let pending = all(tx, "SELECT * FROM careers_applications WHERE state='submitting'", [], |r| {
            Ok((r.get::<_, String>("workspace_id")?, row(r)?))
        })?;
        for (ws, a) in pending {
            let id: Option<String> = opt(
                tx,
                "SELECT id FROM receipts WHERE workspace_id=? AND tool='careers.application_submit' AND key=?",
                params![ws, key(&a)],
                |r| r.get(0),
            )?;
            let receipt = id.as_deref().map(|id| external::get(tx, id)).transpose()?;
            if receipt.as_ref().is_some_and(|r| matches!(r.state, ReceiptState::Failed | ReceiptState::NotDone)) {
                tx.advance::<ApplicationMachine>(&a.id, ApplicationEvent::Refuse, None)?;
            } else if unchanged(&ws, &a)?
                && let Some(reference) = receipt.as_ref().and_then(|r| proof(&ws, &a, r))
            {
                tx.execute("UPDATE careers_applications SET receipt_id=? WHERE id=?", params![id, a.id])?;
                landed(tx, &ws, &a, reference)?;
            } else {
                // A restored or moved workspace may lack the receipt even though it went out.
                lost(tx, &ws, &a, id.as_deref(), "Chausar stopped before the answer arrived")?;
            }
        }
        Ok(())
    })
}

fn unproven() -> Error {
    Error::new(Code::Uncertain, "We could not verify a receipt for this exact application.").recovery(
        "Ask the operator to check the original submission records. Do not send the application again.",
    )
}

/// A copy can lose the link, the receipt itself, or both. A conflicting record is never
/// treated as a missing one, even if it belongs to a different workspace.
fn original(db: &Connection, ws: &str, a: &Application, binding: &Value) -> Result<Option<Receipt>> {
    let id: Option<String> = opt(
        db,
        "SELECT id FROM receipts WHERE id=? OR (coalesce(workspace_id,'')=? AND key=?)",
        params![a.receipt_id, ws, key(a)],
        |r| r.get(0),
    )?;
    let Some(id) = id else { return Ok(None) };
    let r = external::get(db, &id)?;
    if a.receipt_id.as_ref().is_some_and(|linked| linked != &id)
        || r.tool != "careers.application_submit"
        || r.workspace_id.as_deref() != Some(ws)
        || r.key != key(a)
        || r.state != ReceiptState::Uncertain
        || r.request["binding"] != *binding
    {
        return Err(unproven());
    }
    Ok(Some(r))
}

/// The only request on this engine was a status check. Keep the actual evidence without
/// inventing a dispatch, its time, or its caller. The caller settles this in the same transaction.
fn recovered_receipt(tx: &Tx, ws: &str, a: &Application, binding: &Value) -> Result<String> {
    let id = new_id("rct");
    let request = json!({"operation":"status","binding":binding});
    let event = json!({
        "tool": "careers.application_submit",
        "summary": "Employer receipt recovered from an application status check."
    });
    tx.execute(
        "INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,attempts,created_at,updated_at)
         VALUES(?,?,'careers.application_submit',?,?,?,'uncertain',0,?,?)",
        params![id, ws, key(a), event["summary"].as_str(), request.to_string(), tx.now, tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "receipts", "created", &id, event))?;
    Ok(id)
}

/// A human assertion cannot settle a managed receipt. Read the original adapter's journal
/// without sending the pack, then commit the matched proof and application together.
pub(super) async fn check(c: &Ctx, a: &Application, i: &Settle) -> Result<Application> {
    crate::heard::owner_only(c, "check this application")?;
    let ws = c.workspace()?;
    let waiting = || Error::conflict("This application is not waiting to be settled.");
    if !Config::of(c).bridge.as_ref().is_some_and(|b| b.supports(ws, &a.pack)) {
        return Err(bridge::offline());
    }
    if a.state != ApplicationState::Uncertain || !i.arrived || i.reference.is_some() {
        return Err(waiting());
    }
    if !unchanged(ws, a)? || a.approved.as_deref() != Some(&a.fingerprint) {
        return Err(unproven());
    }
    let binding = bridge::binding(ws, a);
    let prior = c.read(|db| original(db, ws, a, &binding))?;
    let uncertain = || prior.as_ref().map_or_else(unproven, external::uncertain);
    let answer = bridge::exchange(c, &binding, None).await?.ok_or_else(uncertain)?;
    let reference = bridge::verified(&answer, &binding).ok_or_else(uncertain)?;
    c.write(|tx| {
        let current = get(tx, &a.id)?;
        if current.receipt_id != a.receipt_id
            || current.state != ApplicationState::Uncertain
            || current.approved != a.approved
            || !unchanged(ws, &current)?
            || bridge::binding(ws, &current) != binding
        {
            return Err(waiting());
        }
        let id = match (prior, original(tx, ws, a, &binding)?) {
            (Some(before), Some(now)) if before.id == now.id && before.attempts == now.attempts => now.id,
            (None, None) => recovered_receipt(tx, ws, a, &binding)?,
            _ => return Err(waiting()),
        };
        tx.execute("UPDATE careers_applications SET receipt_id=? WHERE id=?", params![id, a.id])?;
        tx.execute("UPDATE receipts SET response=?,error=NULL WHERE id=?", params![answer.to_string(), id])?;
        external::settle(tx, &id, true, Some(reference))?;
        landed(tx, ws, a, reference)?;
        crate::flags::clear_key(tx, ws, &format!("{}:ops:uncertain:{}", a.candidate_id, a.id), "confirmed")?;
        get(tx, &a.id)
    })
}
