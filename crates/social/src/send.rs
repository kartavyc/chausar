//! The moment of posting. Everything that was said yes to is looked at again, now: the fingerprint
//! of the post, the rules, the account and the file's bytes. Then the platform is asked once, inside
//! a receipt. A post whose outcome is not known is never sent again by this code.

use crate::post::{self, Post, list_words};
use crate::{PostEvent, PostMachine, PostState};
use base64::Engine;
use chausar_connect::attach;
use chausar_connect::hub::Hub;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Code, Ctx, Error, JobCtx, JobHandler, NewEvent, Outcome, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const SEND_JOB: &str = "social.send";

pub struct Sender;
#[async_trait::async_trait]
impl JobHandler for Sender {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id =
            job.payload::<Value>()?.get("post_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let ws = job.workspace()?.to_string();
        let ctx: Ctx = job.ctx.clone();
        // A workspace that arrived asleep posts nothing.
        if job.k.is_held(&ws) {
            return Outcome::done();
        }
        let p = match ctx.read(|c| post::get(c, &ws, &id)) {
            Ok(p) => p,
            Err(_) => return Outcome::done(),
        };
        if p.state != PostState::Ready {
            return Outcome::done();
        }
        // Not before its time: a moved post has a new job, and this one is stale.
        if p.due_at > ctx.k.now() + 1000 {
            return Outcome::done();
        }
        // What came of it is on the post itself; the job has done its part either way.
        let _ = post_now(&ctx, p).await;
        Outcome::done()
    }
}

/// Why the yes no longer holds, if it does not: what differs between what was read and what is now.
fn voided(p: &Post) -> Option<String> {
    if p.bound.as_deref() == Some(post::fingerprint(p).as_str()) {
        return None;
    }
    let then = p.agreed.clone().unwrap_or(Value::Null);
    let changed = post::what_changed(&then, &post::agreed(p));
    Some(if changed.is_empty() {
        "Your yes no longer holds: the post is not what you said yes to. Look at it again and say yes again."
            .to_string()
    } else {
        format!(
            "Your yes no longer holds: {} changed after you said yes. Look at it again and say yes again.",
            list_words(&changed)
        )
    })
}

fn stop(ctx: &Ctx, ws: &str, id: &str, event: PostEvent, code: &str, note: &str, data: Value) -> Result<()> {
    ctx.write(|tx| {
        tx.advance::<PostMachine>(id, event, Some(note))?;
        post::say(tx, id, code, note, data)?;
        if event == PostEvent::Void {
            tx.execute("UPDATE social_posts SET bound=NULL, approval_id=NULL WHERE id=?", [id])?;
            tx.emit(NewEvent::new(ws, "social", "yes_voided", id, json!({ "post_id": id })))?;
        }
        Ok(())
    })
}

/// Post one post that was said yes to, if it still is what was said yes to.
pub async fn post_now(ctx: &Ctx, p: Post) -> Result<()> {
    let ws = ctx.workspace()?.to_string();
    let id = p.id.clone();
    // 1. Is it still what was said yes to?
    if let Some(why) = voided(&p) {
        stop(
            ctx,
            &ws,
            &id,
            PostEvent::Void,
            "yes_voided",
            &why,
            json!({ "changed": post::what_changed(&p.agreed.clone().unwrap_or(Value::Null), &post::agreed(&p)) }),
        )?;
        return Err(Error::new(Code::Conflict, why));
    }
    // 2. The rules, now.
    let probs = post::problems(&p);
    if !probs.is_empty() {
        let why = format!("It was not posted: {}", post::said(&probs));
        stop(ctx, &ws, &id, PostEvent::Refuse, "refused_rules", &why, json!({ "problems": probs }))?;
        return Err(Error::new(Code::NotAllowedNow, why));
    }
    // 3. The account, now: working, this platform's, and this client's.
    let row = match crate::ops::account_for(ctx, &p).await {
        Ok(Some(r)) => r,
        Ok(None) => {
            let why = "It has no account, so it was not posted. It is on the list to post by hand.";
            stop(ctx, &ws, &id, PostEvent::Refuse, "no_account", why, json!({}))?;
            return Err(Error::new(Code::NotAllowedNow, why));
        }
        Err(e) => {
            let why = format!("It was not posted: {}", e.message);
            stop(ctx, &ws, &id, PostEvent::Refuse, "refused", &why, json!({ "reason": e.message }))?;
            return Err(e);
        }
    };
    // 4. The file's bytes, read once: the bytes checked are the bytes sent.
    let mut input =
        json!({ "text": p.text, "key": format!("social:{}:{}", p.id, &post::fingerprint(&p)[..24]) });
    if let Some(a) = &p.alt_text {
        input["alt_text"] = json!(a);
    }
    if let Some(u) = &p.public_url {
        input["public_url"] = json!(u);
    }
    if let Some(f) = &p.file {
        match read_file(ctx, &row.connector, f).await {
            Ok(b64) => input["attachments"] = json!([{ "name": f.name, "mime": f.mime, "base64": b64 }]),
            Err(e) => {
                let why = format!("It was not posted: {}", e.message);
                stop(ctx, &ws, &id, PostEvent::Void, "file_changed", &why, json!({ "reason": e.message }))?;
                return Err(e);
            }
        }
    }
    // 5. Posting. From here on, no outcome is guessed.
    let hub = ctx.k.ext::<Hub>().ok_or_else(|| Error::internal("The connections are not running."))?;
    ctx.write(|tx| {
        tx.advance::<PostMachine>(&id, PostEvent::Send, None)?;
        tx.execute(
            "UPDATE social_posts SET note=NULL, note_code=NULL, note_data=NULL, updated_at=? WHERE id=?",
            params![tx.now, id],
        )?;
        post::changed(tx, &id)?;
        Ok(())
    })?;
    let out = chausar_connect::tools::run(ctx, &hub, row.clone(), "post", input).await;
    ctx.write(|tx| {
        match &out {
            Ok(v) => {
                tx.advance::<PostMachine>(&id, PostEvent::Accept, None)?;
                tx.execute(
                    "UPDATE social_posts SET platform_id=?, link=?, receipt_id=?, done_by='the platform', done_how='the platform accepted it', done_at=?, note=NULL, note_code=NULL, note_data=NULL, updated_at=? WHERE id=?",
                    params![v.get("id").and_then(Value::as_str), v.get("link").and_then(Value::as_str), v.get("receipt_id").and_then(Value::as_str), tx.now, tx.now, id],
                )?;
                crate::results::remember_account(tx, &ws, &id, Some(&row))?;
                tx.emit(NewEvent::new(&ws, "social", "posted", &id, json!({ "post_id": id, "channel": p.channel })))?;
            }
            Err(e) if e.code == Code::Uncertain => {
                let rid = e.data.as_ref().and_then(|d| d.get("receipt_id")).and_then(Value::as_str).map(str::to_string);
                tx.advance::<PostMachine>(&id, PostEvent::LoseTrack, Some(&e.message))?;
                tx.execute("UPDATE social_posts SET receipt_id=coalesce(?,receipt_id) WHERE id=?", params![rid, id])?;
                post::say(tx, &id, "unknown", UNKNOWN_NOTE, json!({}))?;
                tx.emit(NewEvent::new(&ws, "social", "unknown", &id, json!({ "post_id": id })))?;
            }
            Err(e) => {
                tx.advance::<PostMachine>(&id, PostEvent::Refuse, Some(&e.message))?;
                post::say(tx, &id, "refused", &format!("It was not posted: {}", e.message), json!({ "reason": e.message }))?;
            }
        }
        Ok(())
    })?;
    out.map(|_| ())
}

/// What the screen says about a post whose outcome is not known.
pub const UNKNOWN_NOTE: &str = "We cannot tell whether it is up: the answer did not come back. It will not be posted again by itself. Look at the account, then say what you found, or ask Chausar to look for it.";

/// The file as it is now, compared with what was said yes to, and its bytes.
async fn read_file(ctx: &Ctx, channel: &str, f: &post::PostFile) -> Result<String> {
    attach::fresh(ctx, channel, std::slice::from_ref(&f.attached())).await?;
    let unreadable = || Error::new(Code::Conflict, format!("The file {} cannot be read now.", f.name));
    let v = ctx
        .call("files.read", json!({ "id": f.id, "encoding": "base64" }))
        .await
        .map_err(|_| unreadable())?;
    let b64 = v.get("base64").and_then(Value::as_str).ok_or_else(unreadable)?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| unreadable())?;
    if hex::encode(Sha256::digest(&bytes)) != f.sha256 {
        return Err(Error::new(
            Code::Conflict,
            format!("The file {} was changed, so what was approved is not what would go.", f.name),
        )
        .recovery("Read it again, then say yes again."));
    }
    Ok(b64.to_string())
}

/// For a post whose outcome is unknown: look on the account. Posts nothing.
pub async fn look_up(ctx: &Ctx, id: &str) -> Result<Value> {
    let ws = ctx.workspace()?.to_string();
    let p = ctx.read(|c| post::get(c, &ws, id))?;
    if p.state != PostState::Unknown {
        return Err(Error::new(Code::NotAllowedNow, "Only a post whose outcome is not known is looked for."));
    }
    let hub = ctx.k.ext::<Hub>().ok_or_else(|| Error::internal("The connections are not running."))?;
    let Some(row) = crate::ops::account_for(ctx, &p).await? else {
        return Err(Error::new(Code::NotAllowedNow, "It has no account to look at."));
    };
    let found =
        chausar_connect::tools::run(ctx, &hub, row.clone(), "find", json!({ "text": p.text })).await?;
    let read_at = ctx.k.now();
    if found.get("found").and_then(Value::as_bool) == Some(true) {
        ctx.write(|tx| {
            tx.advance::<PostMachine>(id, PostEvent::Found, Some("found on the account"))?;
            tx.execute(
                "UPDATE social_posts SET platform_id=?, link=?, done_by='the platform', done_how='found on the account', done_at=?, note=NULL, note_code=NULL, note_data=NULL, updated_at=? WHERE id=?",
                params![found.get("id").and_then(Value::as_str), found.get("link").and_then(Value::as_str), tx.now, tx.now, id],
            )?;
            crate::results::remember_account(tx, &ws, id, Some(&row))?;
            post::changed(tx, id)?;
            Ok(())
        })?;
        return Ok(json!({ "found": true, "read_at": read_at }));
    }
    ctx.write(|tx| {
        post::say(tx, id, "not_found", "Looked at the account's latest posts and did not find it. That does not prove it is not there: a platform can be slow to show a post. Look at the account yourself, then say what you found.", json!({ "read_at": read_at }))?;
        Ok(())
    })?;
    Ok(json!({ "found": false, "read_at": read_at }))
}
