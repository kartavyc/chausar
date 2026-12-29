//! What others may ask of social.

use crate::post::{self, Post, PostFile, list_words};
use crate::{PostEvent, PostMachine, PostState, send};
use chausar_connect::attach;
use chausar_connect::connection;
use chausar_connect::hub::Hub;
use chausar_kernel::rusqlite::{self, params};
use chausar_kernel::shown::Shown;
use chausar_kernel::{
    Actor, ById, Code, Ctx, Effect, Empty, Error, Facts, Ms, NewEvent, NewJob, Op, Result, Setup, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The most posts one yes may cover.
pub const MOST: usize = 100;

/// Platforms, and what is true of each today.
pub struct Channel {
    pub id: &'static str,
    pub name: &'static str,
}
pub const CHANNELS: &[Channel] = &[
    Channel { id: "facebook_page", name: "Facebook Page" },
    Channel { id: "instagram", name: "Instagram" },
    Channel { id: "google_business", name: "Google Business Profile" },
    Channel { id: "linkedin", name: "LinkedIn" },
    Channel { id: "youtube", name: "YouTube" },
    Channel { id: "x", name: "X" },
];
pub fn channel_name(id: &str) -> String {
    CHANNELS.iter().find(|c| c.id == id).map(|c| c.name.to_string()).unwrap_or_else(|| id.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PostView {
    #[serde(flatten)]
    pub post: Post,
    /// The platform's name, in words.
    pub platform: String,
    /// The account it goes out from, in words.
    pub account: Option<String>,
    /// Whose account it is, when it is a client's.
    pub client: Option<String>,
    /// What stops it right now.
    pub problems: Vec<post::PostProblem>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScheduleIn {
    /// `facebook_page`, `instagram`, `google_business`, `linkedin`, `youtube` or `x`.
    pub channel: String,
    /// The connected account it goes out from. Leave it out and the post is on the list to post by hand.
    #[serde(default)]
    pub connection_id: Option<String>,
    /// The client (or a record of the client) it is for.
    #[serde(default)]
    pub about_id: Option<String>,
    /// The piece in Content it came from.
    #[serde(default)]
    pub piece_id: Option<String>,
    /// With `piece_id`: the campaign the piece is in. Content hands over the approved picture, the
    /// words, the description, the lines and the AI mark; what is given here is added to them.
    #[serde(default)]
    pub campaign_id: Option<String>,
    /// The exact content.post_preview seen when creating this campaign draft.
    #[serde(default)]
    pub expected_piece: Option<String>,
    /// With `piece_id`: which of the piece's formats.
    #[serde(default)]
    pub format: Option<String>,
    /// The picture, as a file in Files.
    #[serde(default)]
    pub file_id: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub alt_text: Option<String>,
    /// Instagram: where the platform can fetch the picture from the public internet.
    #[serde(default)]
    pub public_url: Option<String>,
    /// Lines that must be in the words, such as the client's registration line.
    #[serde(default)]
    pub lines: Vec<String>,
    /// It is paid for.
    #[serde(default)]
    pub ad: bool,
    /// The picture was made with AI.
    #[serde(default)]
    pub ai_made: bool,
    /// When it goes, in milliseconds since 1970.
    pub due_at: Ms,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ChangeIn {
    pub id: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub alt_text: Option<String>,
    /// Another picture.
    #[serde(default)]
    pub file_id: Option<String>,
    /// Take the picture off.
    #[serde(default)]
    pub no_file: bool,
    #[serde(default)]
    pub public_url: Option<String>,
    #[serde(default)]
    pub connection_id: Option<String>,
    #[serde(default)]
    pub lines: Option<Vec<String>>,
    #[serde(default)]
    pub ad: Option<bool>,
    #[serde(default)]
    pub ai_made: Option<bool>,
    #[serde(default)]
    pub due_at: Option<Ms>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MoveIn {
    pub id: String,
    pub due_at: Ms,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ApproveIn {
    /// The posts this yes covers. Each is shown in full, and each is covered exactly as shown.
    pub post_ids: Vec<String>,
    /// For each post, the `seen` that was on the screen when it was read.
    #[serde(default)]
    pub seen: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ToRead {
    pub post_ids: Vec<String>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct ToReadOut {
    pub shown: Vec<Shown>,
    /// For each post, the version read; send it back with the yes.
    pub seen: BTreeMap<String, String>,
    /// When each post goes, in the order of the posts, so that a screen can say it in its language.
    pub due: Vec<Ms>,
    /// The workspace's time zone, which those times are said in.
    pub timezone: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NowIn {
    pub id: String,
    #[serde(default)]
    pub seen: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MonthIn {
    /// `2027-01`. Leave it out for this month.
    #[serde(default)]
    pub month: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DoneIn {
    pub id: String,
    /// The address of the post, if the person has it.
    #[serde(default)]
    pub link: Option<String>,
    /// When they posted it, if not just now.
    #[serde(default)]
    pub posted_at: Option<Ms>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Reason {
    pub id: String,
}

fn ws(ctx: &Ctx) -> Result<String> {
    Ok(ctx.workspace()?.to_string())
}

pub(crate) fn tz(c: &rusqlite::Connection, ws: &str) -> chrono_tz::Tz {
    c.query_row("SELECT timezone FROM workspaces WHERE id=?", [ws], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(chrono_tz::Asia::Kolkata)
}

/// A time as a person reads it, in the workspace's own time zone.
pub fn when(tz: chrono_tz::Tz, at: Ms) -> String {
    use chrono::TimeZone;
    match tz.timestamp_millis_opt(at).single() {
        Some(t) => t.format("%a %-d %b %Y, %H:%M %Z").to_string(),
        None => "a time that cannot be read".into(),
    }
}

pub(crate) fn view(c: &rusqlite::Connection, ws: &str, p: Post) -> Result<PostView> {
    let (account, client) = match &p.connection_id {
        Some(id) => match connection::get(c, ws, id) {
            Ok(k) => (
                Some(k.account.as_ref().map(|a| a.name.clone()).unwrap_or(k.label.clone())),
                k.belongs_to.map(|b| b.title),
            ),
            Err(_) => (Some("an account that is gone".to_string()), None),
        },
        None => (None, None),
    };
    let problems =
        if matches!(p.state, PostState::Draft | PostState::NeedsYes | PostState::Failed | PostState::Ready) {
            post::problems(&p)
        } else {
            vec![]
        };
    Ok(PostView { platform: channel_name(&p.channel), account, client, problems, post: p })
}

fn hub(ctx: &Ctx) -> Result<std::sync::Arc<Hub>> {
    ctx.k
        .ext::<Hub>()
        .ok_or_else(|| Error::internal("The connections are not running, so nothing can be posted."))
}

/// A file that can go with a post, read as it is now.
async fn pick_file(ctx: &Ctx, channel: &str, id: &str, manual: bool) -> Result<PostFile> {
    if manual {
        return Ok(PostFile::from(&attach::for_manual_use(ctx, id).await?));
    }
    let got = attach::resolve(ctx, channel, &[id.to_string()]).await?;
    got.first().map(PostFile::from).ok_or_else(|| Error::invalid("That file cannot go with a post."))
}

/// The account a post would go out from: this client's, working, for this platform.
pub async fn account_for(ctx: &Ctx, p: &Post) -> Result<Option<chausar_connect::connection::Connection>> {
    let Some(id) = &p.connection_id else { return Ok(None) };
    let w = ws(ctx)?;
    let row = ctx.read(|c| connection::get(c, &w, id))?;
    if row.orphaned {
        return Err(chausar_connect::belongs::orphan_error(&row));
    }
    if row.connector != p.channel {
        return Err(Error::invalid(format!(
            "That account is {}, not {}.",
            row.connector,
            channel_name(&p.channel)
        )));
    }
    if !connection::works(&row) {
        return Err(Error::new(
            Code::NotAllowedNow,
            format!("The account {} needs signing in again, so nothing can be posted from it.", row.label),
        )
        .recovery("Open Connections and sign in again. Nothing was posted."));
    }
    // A client's account is used for that client only.
    chausar_connect::belongs::check_about(ctx, &row, p.about_id.as_ref().map(|a| json!(a)).as_ref()).await?;
    Ok(Some(row))
}

/// What Content hands over for a finished piece is put into the post, and what the person wrote is kept
/// with it. The picture comes from Files with the hash Content saw.
async fn from_piece(ctx: &Ctx, i: &mut ScheduleIn) -> Result<Option<String>> {
    let (Some(piece), Some(campaign)) = (i.piece_id.clone(), i.campaign_id.clone()) else {
        if i.expected_piece.is_some() {
            return Err(Error::invalid("Choose the campaign and its approved image again."));
        }
        return Ok(None);
    };
    if ctx.k.ops().get("content.piece_to_post").is_none() {
        return Err(Error::missing(
            "content",
            "Content is not set up here, so a piece cannot be handed over.",
        ));
    }
    let got = ctx
        .call(
            "content.piece_to_post",
            json!({ "campaign_id": campaign, "piece_id": piece, "format": i.format, "expected_piece":i.expected_piece, "ad":i.ad }),
        )
        .await?;
    let text = |k: &str| got.get(k).and_then(Value::as_str).map(str::to_string);
    i.file_id = text("file_id");
    if i.text.trim().is_empty() {
        i.text = text("text").unwrap_or_default();
    }
    if i.alt_text.as_deref().is_none_or(|a| a.trim().is_empty()) {
        i.alt_text = text("alt_text");
    }
    for l in got.get("lines").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        if !i.lines.iter().any(|x| x == l) {
            i.lines.push(l.to_string());
        }
    }
    i.ai_made |= got.get("ai_made").and_then(Value::as_bool).unwrap_or(false);
    let sha = text("sha256")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::conflict("The picture in Files has changed. Review the campaign again."))?;
    Ok(Some(sha))
}

async fn schedule(ctx: &Ctx, mut i: ScheduleIn) -> Result<PostView> {
    let w = ws(ctx)?;
    let expected_hash = from_piece(ctx, &mut i).await?;
    let known = CHANNELS.iter().any(|c| c.id == i.channel);
    if !known {
        return Err(Error::invalid(format!(
            "Chausar does not post to \"{}\". It posts to {}.",
            i.channel,
            CHANNELS.iter().map(|c| c.name).collect::<Vec<_>>().join(", ")
        )));
    }
    if i.connection_id.is_some() && hub(ctx)?.connector(&i.channel).is_err() {
        return Err(Error::new(
            Code::NotAllowedNow,
            format!(
                "Chausar cannot post to {} by itself yet, so this post goes on the list to post by hand.",
                channel_name(&i.channel)
            ),
        )
        .recovery("Leave the account out, and the post is on the list to post by hand."));
    }
    let file = match &i.file_id {
        Some(id) => Some(pick_file(ctx, &i.channel, id, i.connection_id.is_none()).await?),
        None => None,
    };
    if let Some(expected) = &expected_hash
        && file.as_ref().is_none_or(|f| &f.sha256 != expected)
    {
        return Err(Error::conflict("The picture in Files has changed. Review the campaign again."));
    }
    let id = new_id("post");
    let now = ctx.k.now();
    let draft = Post {
        id: id.clone(),
        workspace_id: w.clone(),
        channel: i.channel.clone(),
        connection_id: i.connection_id.clone(),
        about_id: i.about_id.clone(),
        piece_id: i.piece_id.clone(),
        file,
        text: i.text.clone(),
        alt_text: i.alt_text.clone().filter(|a| !a.trim().is_empty()),
        public_url: i.public_url.clone().filter(|a| !a.trim().is_empty()),
        lines: i.lines.iter().filter(|l| !l.trim().is_empty()).cloned().collect(),
        ad: i.ad,
        ai_made: i.ai_made,
        due_at: i.due_at,
        state: PostState::Draft,
        note: None,
        note_code: None,
        note_data: None,
        platform_id: None,
        link: None,
        done_by: None,
        done_how: None,
        done_at: None,
        said_posted_at: None,
        approved_by: None,
        approved_at: None,
        approval_id: None,
        seen: String::new(),
        bound: None,
        agreed: None,
        receipt_id: None,
        author: ctx.actor.to_string(),
        created_at: now,
        updated_at: now,
    };
    // The account is checked now so that a wrong one is said at once, not at the moment of posting.
    account_for(ctx, &draft).await?;
    if i.expected_piece.is_some() {
        // File copying and checking the account may have taken time.
        ctx.call(
            "content.post_preview",
            json!({ "campaign_id": i.campaign_id, "piece_id": i.piece_id, "format": i.format,
                    "expected_piece": i.expected_piece, "ad": i.ad }),
        )
        .await?;
    }
    ctx.write(|tx| {
        // An exact handoff creates at most one live post for this picture
        // and destination, even for concurrent saves from separate windows.
        if let (Some(_), Some(file)) = (&i.expected_piece, &draft.file) {
            let existing: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM social_posts WHERE workspace_id=? AND piece_id=?
                  AND file_path=? AND channel=? AND connection_id IS ? AND state!='cancelled')",
                params![w, draft.piece_id, file.path, draft.channel, draft.connection_id],
                |row| row.get(0),
            )?;
            if existing {
                return Err(Error::conflict("This campaign image is already in Posts for this destination.")
                    .recovery(
                        "Open Posts to review the existing post or cancel it before creating a replacement.",
                    ));
            }
        }
        insert(tx, &draft)?;
        tx.emit(NewEvent::new(
            &w,
            "social",
            "scheduled",
            &id,
            json!({ "post_id": id, "channel": draft.channel }),
        ))?;
        Ok(())
    })?;
    ctx.read(|c| view(c, &w, post::get(c, &w, &id)?))
}

fn insert(tx: &chausar_kernel::Tx, p: &Post) -> Result<()> {
    let f = p.file.as_ref();
    tx.execute(
        "INSERT INTO social_posts(id,workspace_id,channel,connection_id,about_id,piece_id,file_id,file_name,file_path,file_mime,file_size,file_sha256,text,alt_text,public_url,lines,ad,ai_made,due_at,state,author,created_at,updated_at)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,'draft',?,?,?)",
        params![
            p.id, p.workspace_id, p.channel, p.connection_id, p.about_id, p.piece_id,
            f.map(|f| f.id.clone()), f.map(|f| f.name.clone()), f.map(|f| f.path.clone()), f.map(|f| f.mime.clone()),
            f.map(|f| f.size as i64), f.map(|f| f.sha256.clone()),
            p.text, p.alt_text, p.public_url, serde_json::to_string(&p.lines)?, p.ad as i64, p.ai_made as i64, p.due_at,
            p.author, p.created_at, p.updated_at
        ],
    )?;
    Ok(())
}

async fn change(ctx: &Ctx, i: ChangeIn) -> Result<PostView> {
    let w = ws(ctx)?;
    let was = ctx.read(|c| post::get(c, &w, &i.id))?;
    if !matches!(was.state, PostState::Draft | PostState::Ready | PostState::NeedsYes | PostState::Failed) {
        return Err(Error::new(
            Code::NotAllowedNow,
            format!("This post is {}, so it cannot be changed.", ex(was.state)),
        )
        .recovery("Write a new post instead."));
    }
    let mut p = was.clone();
    if let Some(t) = i.text {
        p.text = t;
    }
    if let Some(a) = i.alt_text {
        p.alt_text = Some(a).filter(|a| !a.trim().is_empty());
    }
    if i.no_file {
        p.file = None;
    }
    if let Some(u) = i.public_url {
        p.public_url = Some(u).filter(|u| !u.trim().is_empty());
    }
    if let Some(c) = i.connection_id {
        p.connection_id = Some(c).filter(|c| !c.is_empty());
    }
    if let Some(f) = &i.file_id {
        p.file = Some(pick_file(ctx, &p.channel, f, p.connection_id.is_none()).await?);
    } else if p.connection_id.is_some()
        && was.connection_id != p.connection_id
        && let Some(file) = &p.file
    {
        attach::fresh(ctx, &p.channel, &[file.attached()]).await?;
    }
    if let Some(l) = i.lines {
        p.lines = l;
    }
    if let Some(a) = i.ad {
        p.ad = a;
    }
    if let Some(a) = i.ai_made {
        p.ai_made = a;
    }
    if let Some(d) = i.due_at {
        p.due_at = d;
    }
    account_for(ctx, &p).await?;
    let changed = post::what_changed(&post::agreed(&was), &post::agreed(&p));
    ctx.write(|tx| {
        let cur = post::get(tx, &w, &i.id)?;
        if cur.state != was.state {
            return Err(Error::new(Code::Conflict, "The post changed while it was being edited.").recovery("Read it again."));
        }
        let f = p.file.as_ref();
        tx.execute(
            "UPDATE social_posts SET connection_id=?, file_id=?, file_name=?, file_path=?, file_mime=?, file_size=?, file_sha256=?, text=?, alt_text=?, public_url=?, lines=?, ad=?, ai_made=?, due_at=?, updated_at=? WHERE id=?",
            params![
                p.connection_id, f.map(|f| f.id.clone()), f.map(|f| f.name.clone()), f.map(|f| f.path.clone()), f.map(|f| f.mime.clone()),
                f.map(|f| f.size as i64), f.map(|f| f.sha256.clone()), p.text, p.alt_text, p.public_url,
                serde_json::to_string(&p.lines)?, p.ad as i64, p.ai_made as i64, p.due_at, tx.now, p.id
            ],
        )?;
        if was.state == PostState::Ready && !changed.is_empty() {
            let note = format!("Your yes no longer holds: {} changed after you said yes. Look at it again and say yes again.", list_words(&changed));
            tx.advance::<PostMachine>(&p.id, PostEvent::Void, Some(&note))?;
            post::say(tx, &p.id, "yes_voided", &note, json!({ "changed": changed }))?;
            tx.execute("UPDATE social_posts SET bound=NULL, approval_id=NULL WHERE id=?", [&p.id])?;
            tx.emit(NewEvent::new(&w, "social", "yes_voided", &p.id, json!({ "post_id": p.id, "changed": changed })))?;
        } else if was.state == PostState::Failed {
            tx.advance::<PostMachine>(&p.id, PostEvent::Edit, None)?;
            tx.execute("UPDATE social_posts SET note=NULL, note_code=NULL, note_data=NULL WHERE id=?", [&p.id])?;
        } else if was.state == PostState::NeedsYes {
            tx.advance::<PostMachine>(&p.id, PostEvent::Edit, None)?;
        }
        post::changed(tx, &p.id)?;
        Ok(())
    })?;
    ctx.read(|c| view(c, &w, post::get(c, &w, &i.id)?))
}

fn ex(s: PostState) -> &'static str {
    use chausar_kernel::Machine;
    PostMachine::explain(s).trim_end_matches('.')
}

async fn cancel(ctx: &Ctx, id: &str) -> Result<PostView> {
    let w = ws(ctx)?;
    ctx.write(|tx| {
        let p = post::get(tx, &w, id)?;
        if matches!(p.state, PostState::Sending) {
            return Err(Error::new(Code::NotAllowedNow, "It is on its way, so it cannot be stopped now.").recovery("Wait for the answer, then look at it again."));
        }
        tx.advance::<PostMachine>(id, PostEvent::Cancel, None)?;
        tx.execute("UPDATE social_posts SET note=NULL, note_code=NULL, note_data=NULL, bound=NULL, approval_id=NULL, updated_at=? WHERE id=?", params![tx.now, id])?;
        tx.emit(NewEvent::new(&w, "social", "cancelled", id, json!({ "post_id": id })))?;
        Ok(())
    })?;
    ctx.read(|c| view(c, &w, post::get(c, &w, id)?))
}

/// Every post a yes covers, in full: where, when, the words, the picture with its bytes, its
/// description, the lines that must be there. The same function is behind the question and behind
/// what is checked at the yes.
pub fn shown_post(tz: chrono_tz::Tz, n: usize, total: usize, v: &PostView, now: Option<Ms>) -> Vec<Shown> {
    let p = &v.post;
    let head = format!("Post {n} of {total}");
    let mut out = vec![Shown::new(format!("{head}: platform"), v.platform.clone())];
    if let Some(a) = &v.account {
        out.push(Shown::new(format!("{head}: account"), a.clone()));
    }
    if let Some(c) = &v.client {
        out.push(Shown::new(format!("{head}: for"), c.clone()));
    }
    out.push(match now {
        Some(_) => Shown::new(format!("{head}: when"), "As soon as you say yes."),
        None => Shown::new(format!("{head}: when"), when(tz, p.due_at)),
    });
    out.push(Shown::new(format!("{head}: words"), p.text.clone()));
    if let Some(f) = &p.file {
        out.push(Shown {
            digest: Some(f.sha256.clone()),
            ..Shown::new(
                format!("{head}: picture"),
                format!(
                    "{}, {}, {}",
                    f.name,
                    attach::kind(&f.mime, &f.name),
                    chausar_kernel::shown::size(f.size)
                ),
            )
        });
        out.push(Shown::new(format!("{head}: picture in Files"), f.path.clone()));
    }
    if let Some(a) = &p.alt_text {
        out.push(Shown::new(format!("{head}: picture description"), a.clone()));
    }
    if let Some(u) = &p.public_url {
        out.push(Shown::new(
            format!("{head}: picture web address"),
            format!("{u} (the platform fetches the picture from here)"),
        ));
    }
    if p.ad {
        out.push(Shown::new(format!("{head}: marked as"), "An advert."));
    }
    if p.ai_made {
        out.push(Shown::new(format!("{head}: marked as"), "Made with AI."));
    }
    out
}

async fn views(ctx: &Ctx, ids: &[String]) -> Result<(chrono_tz::Tz, Vec<PostView>)> {
    let w = ws(ctx)?;
    ctx.read(|c| {
        let t = tz(c, &w);
        let v = ids.iter().map(|id| view(c, &w, post::get(c, &w, id)?)).collect::<Result<Vec<_>>>()?;
        Ok((t, v))
    })
}

async fn shows_approve(ctx: Ctx, input: Value) -> Result<Vec<Shown>> {
    let ids: Vec<String> =
        input.get("post_ids").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    shows_for(ctx, &ids, false).await
}

async fn shows_for(ctx: Ctx, ids: &[String], now: bool) -> Result<Vec<Shown>> {
    if ids.len() > MOST {
        return Err(Error::invalid(format!(
            "One yes covers at most {MOST} posts, so that every one can be read."
        ))
        .recovery("Ask for them in parts."));
    }
    let (t, vs) = views(&ctx, ids).await?;
    let total = vs.len();
    let mut out = vec![];
    for (n, v) in vs.iter().enumerate() {
        let at = if now { Some(ctx.k.now()) } else { None };
        out.extend(shown_post(t, n + 1, total, v, at));
    }
    Ok(out)
}

fn facts_for(ids: &[String], summary: String, fp: String) -> Facts {
    let _ = ids;
    Facts { summary: Some(summary), content: Some(fp), effect: Some(Effect::Publish), ..Default::default() }
}

async fn approve_facts(ctx: Ctx, input: Value) -> Facts {
    let ids: Vec<String> =
        input.get("post_ids").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
    let w = ctx.workspace().map(str::to_string).unwrap_or_default();
    let (fp, n) = ctx
        .read(|c| {
            let mut all = vec![];
            for id in &ids {
                if let Ok(p) = post::get(c, &w, id) {
                    all.push(p.seen.clone());
                }
            }
            Ok((hex::encode(<sha2::Sha256 as sha2::Digest>::digest(all.join("\n").as_bytes())), all.len()))
        })
        .unwrap_or_default();
    let summary = match n {
        1 => "Post one thing to a public account".to_string(),
        n => format!("Post {n} things to public accounts, each at its own time"),
    };
    facts_for(&ids, summary, fp)
}

/// What stops these posts from being said yes to, by name.
async fn check_all(ctx: &Ctx, vs: &[PostView]) -> Result<()> {
    for v in vs {
        let p = &v.post;
        if p.connection_id.is_none() {
            return Err(Error::new(
                Code::NotAllowedNow,
                format!("The post for {} has no connected account, so it is posted by hand and needs no yes. Say when you posted it.", v.platform),
            )
            .recovery("Open the list to post by hand."));
        }
        if !matches!(p.state, PostState::Draft | PostState::NeedsYes | PostState::Failed) {
            return Err(Error::new(
                Code::NotAllowedNow,
                format!("The post for {} is {}, so there is nothing to say yes to.", v.platform, ex(p.state)),
            ));
        }
        let probs = post::problems(p);
        if !probs.is_empty() {
            return Err(Error::new(
                Code::InvalidInput,
                format!("The post for {} cannot go yet: {}", v.platform, post::said(&probs)),
            )
            .recovery("Change it, then say yes. Nothing was posted."));
        }
        account_for(ctx, p).await?;
    }
    Ok(())
}

async fn approve(ctx: &Ctx, i: ApproveIn, now: bool) -> Result<Vec<PostView>> {
    let w = ws(ctx)?;
    if i.post_ids.is_empty() {
        return Err(Error::invalid("Say which posts the yes is for."));
    }
    if i.post_ids.len() > MOST {
        return Err(Error::invalid(format!(
            "One yes covers at most {MOST} posts, so that every one can be read."
        )));
    }
    let mut seen_ids = std::collections::BTreeSet::new();
    if i.post_ids.iter().any(|id| !seen_ids.insert(id)) {
        return Err(Error::invalid("The same post is named twice."));
    }
    let (_, vs) = views(ctx, &i.post_ids).await?;
    // A person says yes to what is on their screen: the version of each post they read.
    let person = matches!(ctx.actor, Actor::Owner | Actor::Person { .. });
    for v in &vs {
        match i.seen.get(&v.post.id) {
            Some(s) if *s == v.post.seen => {}
            Some(_) => {
                return Err(Error::new(
                    Code::Conflict,
                    format!(
                        "The post for {} changed since you read it, so nothing was approved.",
                        v.platform
                    ),
                )
                .recovery("Read it again, then say yes again."));
            }
            None if person => {
                return Err(Error::new(Code::InvalidInput, "Say which version of each post was read.")
                    .recovery("Open the posts again, then say yes."));
            }
            None => {}
        }
    }
    check_all(ctx, &vs).await?;
    let approver = ctx.actor.to_string();
    let yes = ctx.approval().map(str::to_string);
    ctx.write(|tx| {
        let at = tx.now;
        for id in &i.post_ids {
            let mut p = post::get(tx, &w, id)?;
            if !matches!(p.state, PostState::Draft | PostState::NeedsYes | PostState::Failed) {
                return Err(Error::new(Code::Conflict, "A post changed while the yes was being given.").recovery("Read them again."));
            }
            // What was read is what is said yes to; if anything differs now, none of it is.
            if i.seen.get(id).is_some_and(|s| *s != p.seen) {
                return Err(Error::new(Code::Conflict, "A post changed while the yes was being given.").recovery("Read them again."));
            }
            if now {
                p.due_at = at;
            }
            let fp = post::fingerprint(&p);
            let agreed = post::agreed(&p);
            tx.execute(
                "UPDATE social_posts SET due_at=?, bound=?, agreed=?, approval_id=?, approved_by=?, approved_at=?, note=NULL, note_code=NULL, note_data=NULL, updated_at=? WHERE id=?",
                params![p.due_at, fp, agreed.to_string(), yes, approver, at, at, id],
            )?;
            tx.advance::<PostMachine>(id, PostEvent::Approve, None)?;
            tx.enqueue(NewJob::new(&w, send::SEND_JOB, json!({ "post_id": id })).at(p.due_at.max(at)).dedupe(format!("social:{id}")))?;
            tx.emit(NewEvent::new(&w, "social", "approved", id, json!({ "post_id": id, "due_at": p.due_at })))?;
        }
        Ok(())
    })?;
    let (_, out) = views(ctx, &i.post_ids).await?;
    Ok(out)
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Month {
    pub month: String,
    pub timezone: String,
    /// Posts of this month by day.
    pub posts: Vec<PostView>,
    /// How many are in each state.
    pub counts: BTreeMap<String, u32>,
}

pub(crate) fn month_range(tz: chrono_tz::Tz, m: Option<&str>, now: Ms) -> Result<(String, Ms, Ms)> {
    use chrono::{Datelike, TimeZone};
    let (y, mo) = match m {
        Some(s) => {
            let (y, mo) = s.split_once('-').ok_or_else(|| Error::invalid("A month looks like 2027-01."))?;
            (
                y.parse::<i32>().map_err(|_| Error::invalid("A month looks like 2027-01."))?,
                mo.parse::<u32>().map_err(|_| Error::invalid("A month looks like 2027-01."))?,
            )
        }
        None => {
            let t = tz.timestamp_millis_opt(now).single().ok_or_else(|| Error::internal("no time"))?;
            (t.year(), t.month())
        }
    };
    let start = tz
        .with_ymd_and_hms(y, mo, 1, 0, 0, 0)
        .single()
        .ok_or_else(|| Error::invalid("A month looks like 2027-01."))?;
    let (ny, nm) = if mo == 12 { (y + 1, 1) } else { (y, mo + 1) };
    let end = tz
        .with_ymd_and_hms(ny, nm, 1, 0, 0, 0)
        .single()
        .ok_or_else(|| Error::invalid("A month looks like 2027-01."))?;
    Ok((format!("{y:04}-{mo:02}"), start.timestamp_millis(), end.timestamp_millis()))
}

fn month(ctx: &Ctx, i: MonthIn) -> Result<Month> {
    let w = ws(ctx)?;
    ctx.read(|c| {
        let t = tz(c, &w);
        let (name, from, to) = month_range(t, i.month.as_deref(), ctx.k.now())?;
        let mut q = c.prepare("SELECT * FROM social_posts WHERE workspace_id=? AND due_at>=? AND due_at<? AND state<>'cancelled' ORDER BY due_at, id")?;
        let posts = q.query_map(params![w, from, to], post::load)?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut counts: BTreeMap<String, u32> = BTreeMap::new();
        let mut out = vec![];
        for p in posts {
            *counts.entry(<PostMachine as chausar_kernel::Machine>::state_str(p.state).to_string()).or_default() += 1;
            out.push(view(c, &w, p)?);
        }
        Ok(Month { month: name, timezone: t.name().to_string(), posts: out, counts })
    })
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ByHand {
    pub post: PostView,
    /// What to do, in order.
    pub steps: Vec<String>,
}

// A local day can be 23 or 25 hours. Use the first real instant of the next
// calendar day, including places where the clock jumps at midnight.
fn next_day(day: chrono::DateTime<chrono_tz::Tz>) -> Result<Ms> {
    let zone = day.timezone();
    let midnight = day
        .date_naive()
        .succ_opt()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .ok_or_else(|| Error::internal("no next day"))?;
    (0..=1440)
        .find_map(|minutes| {
            midnight
                .checked_add_signed(chrono::Duration::minutes(minutes))?
                .and_local_timezone(zone)
                .earliest()
                .map(|d| d.timestamp_millis())
        })
        .ok_or_else(|| Error::internal("no next midnight"))
}

#[test]
fn due_by_midnight_on_days_with_a_clock_change() {
    use chrono::TimeZone;
    let tz = chrono_tz::America::New_York;
    for (m, d, hours) in [(3, 8, 23), (11, 1, 25)] {
        let start = tz.with_ymd_and_hms(2026, m, d, 0, 0, 0).unwrap();
        assert_eq!(next_day(start).unwrap() - start.timestamp_millis(), hours * 3_600_000);
    }
}

/// What is left to post by hand: posts with no connected account that are due by the end of today,
/// and any that could not be posted for the account's sake, each with its file and words ready.
fn today(ctx: &Ctx) -> Result<Vec<ByHand>> {
    use chrono::TimeZone;
    let w = ws(ctx)?;
    ctx.read(|c| {
        let t = tz(c, &w);
        let now = ctx.k.now();
        let day = t.timestamp_millis_opt(now).single().ok_or_else(|| Error::internal("no time"))?;
        let next = next_day(day)?;
        let mut q = c.prepare(
            "SELECT * FROM social_posts WHERE workspace_id=? AND due_at<? AND (
               (connection_id IS NULL AND state IN ('draft','needs_yes','failed'))
               OR state IN ('failed','unknown')) ORDER BY due_at, id",
        )?;
        let rows = q.query_map(params![w, next], post::load)?.collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|p| {
                let v = view(c, &w, p)?;
                let mut steps = vec![];
                if let Some(f) = &v.post.file {
                    steps.push(format!("Open the file {} in Files: {}.", f.name, f.path));
                }
                steps.push(format!("Post the words below on {}.", v.platform));
                if v.post.file.as_ref().is_some_and(|f| f.mime.starts_with("image/"))
                    && v.post.alt_text.is_some()
                {
                    steps.push("Add the picture description where the platform asks for it.".to_string());
                }
                if v.post.state == PostState::Unknown {
                    steps.insert(0, "Look at the account first: it may be up already.".to_string());
                }
                steps.push("Then say you posted it, with its address if you have it.".to_string());
                Ok(ByHand { post: v, steps })
            })
            .collect()
    })
}

async fn done(ctx: &Ctx, i: DoneIn) -> Result<PostView> {
    let w = ws(ctx)?;
    if let Some(l) = &i.link
        && !(l.starts_with("https://") || l.starts_with("http://"))
    {
        return Err(Error::invalid("A link starts with https://."));
    }
    let by = ctx.actor.to_string();
    ctx.write(|tx| {
        let p = post::get(tx, &w, &i.id)?;
        if p.state == PostState::Sending {
            return Err(Error::new(Code::NotAllowedNow, "It is on its way; wait for the answer."));
        }
        tx.advance::<PostMachine>(&i.id, PostEvent::Mark, None)?;
        tx.execute(
            "UPDATE social_posts SET link=coalesce(?,link), done_by=?, done_how='said by a person', done_at=?, said_posted_at=?, note=NULL, note_code=NULL, note_data=NULL, bound=NULL, approval_id=NULL, updated_at=? WHERE id=?",
            params![i.link, by, tx.now, i.posted_at.unwrap_or(tx.now), tx.now, i.id],
        )?;
        crate::results::remember_account(tx, &w, &i.id, None)?;
        tx.emit(NewEvent::new(&w, "social", "posted_by_hand", &i.id, json!({ "post_id": i.id })))?;
        Ok(())
    })?;
    ctx.read(|c| view(c, &w, post::get(c, &w, &i.id)?))
}

/// The owner says an unknown post did not go: it needs a new yes before anything is posted.
async fn not_posted(ctx: &Ctx, id: &str) -> Result<PostView> {
    let w = ws(ctx)?;
    ctx.write(|tx| {
        tx.advance::<PostMachine>(id, PostEvent::NotThere, Some("a person looked and it is not up"))?;
        post::say(
            tx,
            id,
            "not_posted",
            "You looked and it is not up. It is posted only after you say yes again.",
            json!({}),
        )?;
        tx.execute("UPDATE social_posts SET bound=NULL, approval_id=NULL WHERE id=?", [id])?;
        Ok(())
    })?;
    ctx.read(|c| view(c, &w, post::get(c, &w, id)?))
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Channels {
    pub channels: Vec<ChannelView>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct ChannelView {
    pub id: String,
    pub name: String,
    /// Chausar can post here itself, once an account is connected.
    pub connectable: bool,
    /// Accounts connected for it.
    pub accounts: Vec<AccountView>,
    /// What is true of it, honestly.
    pub says: String,
    /// What the owner brings before it works.
    pub needs: String,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct AccountView {
    pub id: String,
    pub name: String,
    /// Whose account it is, when it is a client's.
    pub client: Option<String>,
    pub client_id: Option<String>,
    pub works: bool,
}

fn channels(ctx: &Ctx) -> Result<Channels> {
    let w = ws(ctx)?;
    let hub = ctx.k.ext::<Hub>();
    ctx.read(|c| {
        let mut out = vec![];
        for ch in CHANNELS {
            let connectable = hub.as_ref().is_some_and(|h| h.connector(ch.id).is_ok());
            let accounts = if connectable {
                connection::list(c, &w, Some(ch.id))?
                    .into_iter()
                    .filter(|k| k.state != chausar_connect::connection::ConnectionState::Removed)
                    .map(|k| AccountView {
                        works: connection::works(&k),
                        name: k.account.as_ref().map(|a| a.name.clone()).unwrap_or(k.label.clone()),
                        client: k.belongs_to.as_ref().map(|b| b.title.clone()),
                        client_id: k.belongs_to.as_ref().map(|b| b.id.clone()),
                        id: k.id,
                    })
                    .collect()
            } else {
                vec![]
            };
            let (says, needs) = match ch.id {
                "facebook_page" => ("Posts words and a picture to a Page, sending the picture itself.", "A Meta app with posting permission (Meta reviews it), and a token for the Page."),
                "instagram" => (
                    "Instagram only takes a picture from a public web address, and this computer has none. Until you give an address on your own website, posts for Instagram are on the list to post by hand.",
                    "A Meta app with Instagram posting permission (Meta reviews it), a professional account linked to a Page, and a place on your own website where pictures can be put.",
                ),
                _ => ("Not connected yet. Posts for it are on the list to post by hand.", "Its developer access, which you register. See the handover."),
            };
            out.push(ChannelView { id: ch.id.into(), name: ch.name.into(), connectable, accounts, says: says.into(), needs: needs.into() });
        }
        Ok(Channels { channels: out })
    })
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("social.channels", "Where posts can go").describe(
            "The platforms, which accounts are connected for each, and what is true of each today.",
        ),
        |c: Ctx, _: Empty| async move { channels(&c) },
    );
    o.add(
        Op::write("social.schedule", "Write a post")
            .describe("Write a post for one platform and one time, with the words, the picture (a file in Files) and its description. Nothing is posted: the owner says yes to it, exactly as it is, before it goes. Leave the account out and the post is on the list to post by hand."),
        |c: Ctx, i: ScheduleIn| async move { schedule(&c, i).await },
    );
    o.add(
        Op::write("social.change", "Change a post")
            .describe("Change the words, picture, description, account or time of a post. A post that was said yes to needs a new yes after any change, and says what changed."),
        |c: Ctx, i: ChangeIn| async move { change(&c, i).await },
    );
    o.add(
        Op::write("social.move", "Move a post to another time")
            .describe("Another time for a post. A post that was said yes to needs a new yes."),
        |c: Ctx, i: MoveIn| async move {
            change(
                &c,
                ChangeIn {
                    id: i.id,
                    text: None,
                    alt_text: None,
                    file_id: None,
                    no_file: false,
                    public_url: None,
                    connection_id: None,
                    lines: None,
                    ad: None,
                    ai_made: None,
                    due_at: Some(i.due_at),
                },
            )
            .await
        },
    );
    o.add(
        Op::write("social.cancel", "Cancel a post").describe("The post will not be posted."),
        |c: Ctx, i: ById| async move { cancel(&c, &i.id).await },
    );
    o.add(
        Op::read("social.get", "Look at a post")
            .describe("One post: its words, picture, state and what became of it."),
        |c: Ctx, i: ById| async move {
            let w = ws(&c)?;
            c.read(|db| view(db, &w, post::get(db, &w, &i.id)?))
        },
    );
    o.add(
        Op::read("social.month", "The month's posts")
            .describe("Every post of a month by time, with its state, and how many are in each state."),
        |c: Ctx, i: MonthIn| async move { month(&c, i) },
    );
    o.add(
        Op::read("social.today", "What to post by hand")
            .describe("Posts that are for nobody's account yet, or could not be posted, that are due by the end of today, each with its file and words ready and what to do in order."),
        |c: Ctx, _: Empty| async move { today(&c) },
    );
    o.add(
        Op::read("social.to_read", "Read posts before saying yes")
            .describe("Every post of a yes in full, the way the question will show it: where and when, words, picture, its description, the lines that must be there. Each has the `seen` to send back with the yes."),
        |c: Ctx, i: ToRead| async move {
            let (t, vs) = views(&c, &i.post_ids).await?;
            let total = vs.len();
            Ok(ToReadOut {
                shown: vs.iter().enumerate().flat_map(|(n, v)| shown_post(t, n + 1, total, v, None)).collect(),
                seen: vs.iter().map(|v| (v.post.id.clone(), v.post.seen.clone())).collect(),
                due: vs.iter().map(|v| v.post.due_at).collect(),
                timezone: t.name().to_string(),
            })
        },
    );
    o.add(
        Op::new(Effect::Publish, "social.approve", "Say yes to posts")
            .describe("Say yes to these posts, each exactly as shown: platform, account, time, words, picture and its description. A change to any of them takes that post's yes back. They are posted at their times.")
            .owners_yes("It puts words on a public account that cannot be taken back.")
            .facts_in(approve_facts)
            .shows_or(shows_approve),
        |c: Ctx, i: ApproveIn| async move { approve(&c, i, false).await },
    );
    o.add(
        Op::new(Effect::Publish, "social.publish_now", "Post it now")
            .describe("Say yes to one post and post it as soon as the yes is given, not at its time.")
            .owners_yes("It puts words on a public account that cannot be taken back.")
            .facts_in(|c: Ctx, v: Value| async move {
                let id = v.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                approve_facts(c, json!({ "post_ids": [id] })).await
            })
            .shows_or(|c: Ctx, v: Value| async move {
                let id = v.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                shows_for(c, &[id], true).await
            }),
        |c: Ctx, i: NowIn| async move {
            let seen: BTreeMap<String, String> =
                i.seen.map(|s| BTreeMap::from([(i.id.clone(), s)])).unwrap_or_default();
            approve(&c, ApproveIn { post_ids: vec![i.id], seen }, true).await
        },
    );
    o.add(
        Op::write("social.done", "I posted it").describe("A person says they posted it by hand, with its address if they have it. It is their word, and it is shown as theirs.").ui_only().for_team(),
        |c: Ctx, i: DoneIn| async move { done(&c, i).await },
    );
    o.add(
        Op::write("social.not_posted", "It is not up").describe("A person looked at the account and the post is not there. It needs a new yes before it is posted.").ui_only().for_team(),
        |c: Ctx, i: Reason| async move { not_posted(&c, &i.id).await },
    );
    o.add(
        Op::new(Effect::Fetch, "social.look_up", "Look for a post on the account")
            .describe("For a post whose outcome is unknown: look at the account's latest posts for one with these exact words. Posts nothing."),
        |c: Ctx, i: ById| async move { send::look_up(&c, &i.id).await },
    );
}
