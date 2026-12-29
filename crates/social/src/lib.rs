//! Social: posts for a client's accounts. A post is written (or handed over by Content), the owner
//! says yes to it exactly as it is (one yes may cover a month, if every post is shown in full),
//! and at its time it is posted through the platform's official API, once. A post that nobody
//! connected an account for is on the list to post by hand.
//!
//! Read `post` (the record, what a yes is tied to, the rules), `ops` (what others may ask), `send`
//! (the moment of posting) and `docs/design/posting.md`.

pub mod ops;
pub mod post;
mod results;
pub mod send;

use chausar_kernel::hold::{Keep, Otherwise, Waking, WakingKind};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Kept, Migration, Module, Result, Setup, Tx};

chausar_kernel::machine! {
    /// One post, from written to up.
    PostMachine: "social_post" on "social_posts";
    states PostState {
        Draft = "draft" ("Written. Nobody has said yes to it yet."),
        Ready = "ready" ("Said yes to. It goes at its time."),
        NeedsYes = "needs_yes" ("Something changed after the yes. It waits for a new yes."),
        Sending = "sending" ("On its way."),
        Posted = "posted" final ("It is up."),
        Failed = "failed" ("It was not posted. Nothing is up."),
        Unknown = "unknown" ("We cannot tell whether it is up. It is not posted again by itself."),
        Done = "done" final ("A person posted it by hand."),
        Cancelled = "cancelled" final ("It will not be posted."),
    }
    events PostEvent {
        Approve = "approve", Void = "void", Edit = "edit", Send = "send", Accept = "accept", Refuse = "refuse",
        LoseTrack = "lose_track", Found = "found", NotThere = "not_there", Mark = "mark", Cancel = "cancel",
    }
    Draft: Approve => Ready, Edit => Draft, Mark => Done, Cancel => Cancelled;
    Ready: Void => NeedsYes, Send => Sending, Refuse => Failed, Mark => Done, Cancel => Cancelled;
    NeedsYes: Approve => Ready, Edit => NeedsYes, Mark => Done, Cancel => Cancelled;
    Sending: Accept => Posted, Refuse => Failed, LoseTrack => Unknown;
    Failed: Edit => Draft, Approve => Ready, Mark => Done, Cancel => Cancelled;
    Unknown: Found => Posted, NotThere => NeedsYes, Mark => Done;
}

pub const MIGRATIONS: &[Migration] = &[
    Migration { module: "social", version: 1, sql: include_str!("sql/001_posts.sql") },
    Migration { module: "social", version: 2, sql: include_str!("sql/002_results.sql") },
];

pub struct Social;

#[async_trait::async_trait]
impl Module for Social {
    fn name(&self) -> &'static str {
        "social"
    }
    fn migrations(&self) -> Vec<Migration> {
        MIGRATIONS.to_vec()
    }
    fn register(&self, s: &mut Setup) {
        s.machine::<PostMachine>();
        s.job(send::SEND_JOB, send::Sender);
        ops::register(s);
        results::register(s);
    }
    /// Posts are about a business, not about a person; their words are the owner's. Nothing is
    /// searched by a person's name here, and what is public stays public.
    fn forget(&self, _tx: &Tx, _f: &chausar_kernel::Forget) -> Result<Option<Vec<Kept>>> {
        Ok(Some(vec![Kept {
            what: "Posts, their words and their pictures".into(),
            why: "They are the business's own, and what was posted is public. Change or cancel a post that names someone who asked to be forgotten.".into(),
        }]))
    }
    fn waking(&self, c: &Connection, ws: &str) -> Result<Option<Vec<Waking>>> {
        let mut q = c.prepare(
            "SELECT id, channel, due_at FROM social_posts WHERE workspace_id=? AND state='ready' ORDER BY due_at",
        )?;
        let rows = q
            .query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?
            .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
        Ok(Some(
            rows.into_iter()
                .map(|(id, channel, due)| Waking {
                    id: format!("social:post:{id}"),
                    kind: WakingKind::Message,
                    title: format!("A post for {channel}"),
                    detail: "Someone said yes to it on the other engine. It is posted at its time.".into(),
                    next_at: Some(due),
                    otherwise: Otherwise::Void,
                })
                .collect(),
        ))
    }
    /// A copy that arrives posts nothing: every post that was said yes to waits for a new yes here,
    /// unless the owner keeps it as it was.
    fn wake(&self, tx: &Tx, ws: &str, keep: &Keep) -> Result<()> {
        let ids: Vec<String> = {
            let mut q = tx.prepare("SELECT id FROM social_posts WHERE workspace_id=? AND state='ready'")?;
            q.query_map([ws], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?
        };
        for id in ids {
            if keep.keeps(&format!("social:post:{id}")) {
                let due: i64 =
                    tx.query_row("SELECT due_at FROM social_posts WHERE id=?", [&id], |r| r.get(0))?;
                tx.enqueue(
                    chausar_kernel::NewJob::new(ws, send::SEND_JOB, serde_json::json!({ "post_id": id }))
                        .at(due)
                        .dedupe(format!("social:{id}")),
                )?;
            } else {
                tx.advance::<PostMachine>(
                    &id,
                    PostEvent::Void,
                    Some("It arrived from another engine; it needs a new yes here."),
                )?;
                crate::post::say(
                    tx,
                    &id,
                    "arrived",
                    "It arrived from another engine, so the yes does not count here. Say yes again.",
                    serde_json::json!({}),
                )?;
                tx.execute(
                    "UPDATE social_posts SET bound=NULL, agreed=NULL, approval_id=NULL WHERE id=?",
                    [&id],
                )?;
            }
        }
        Ok(())
    }
}
