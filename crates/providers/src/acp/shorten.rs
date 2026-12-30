//! Shortening a conversation inside the OpenCode session that holds it.
//!
//! ACP has no request for this. A program lists its slash commands for each session, and a command
//! is sent as a prompt. To a program that did not list it, `/compact` is an ordinary message for the
//! model, so it is sent only to a session that has just listed it. The end of that prompt proves
//! nothing either: what counts is a notice that the compaction finished, or a smaller context.
//!
//! OpenCode also shortens a session by itself in the middle of a turn. Either way our instructions
//! may be gone from what it kept, so the next turn has to repeat them.

use super::options::reopening;
use super::{Acp, Errand, HELD, Live, RESTORE, split};
use crate::fault;
use crate::rpc::{CallError, Incoming};
use chausar_kernel::Result;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::MutexGuard;
use std::time::Duration;

/// In place of the mark of the instructions a session was told. No mark is this short.
const RETELL: &str = "0";
const COMMAND: &str = "compact";
/// The list of commands comes on its own, soon after the session is open.
const LISTED: Duration = Duration::from_secs(5);
/// The notice may come just after the answer.
const CONFIRMED: Duration = Duration::from_secs(2);
/// It is a model request over the whole conversation.
const SHORTEN: Duration = Duration::from_secs(10 * 60);
const ROOMS: usize = 256;

/// What one running program says about its commands and its context.
#[derive(Default)]
pub(super) struct Watch {
    /// Once known, news of any other session is not ours.
    pub session: Option<String>,
    offered: Option<bool>,
    used: Option<u64>,
    /// What was in use when the work began.
    before: Option<u64>,
    done: bool,
    failed: bool,
}
impl Watch {
    /// What came until now was the past being repeated.
    pub fn begin(&mut self) {
        (self.before, self.done, self.failed) = (self.used, false, false);
    }
    pub fn hear(&mut self, m: &Incoming) {
        let Incoming::Note { method, params } = m else { return };
        if method != "session/update"
            || self.session.as_deref().is_some_and(|id| params["sessionId"].as_str() != Some(id))
        {
            return;
        }
        let u = &params["update"];
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "available_commands_update" => {
                if let Some(all) = u["availableCommands"].as_array() {
                    self.offered = Some(all.iter().any(|c| c["name"] == COMMAND));
                }
            }
            "usage_update" => self.used = u["used"].as_u64().or(self.used),
            "compaction_update" => self.step(&u["status"]),
            "session_info_update" => self.step(&u["_meta"]["opencode/compaction"]["status"]),
            _ => {}
        }
    }
    fn step(&mut self, status: &Value) {
        match status.as_str() {
            Some("completed") if !self.failed => self.done = true,
            Some("failed" | "cancelled") => (self.done, self.failed) = (false, true),
            _ => {}
        }
    }
    fn confirmed(&self) -> bool {
        let smaller = matches!((self.before, self.used), (Some(before), Some(now)) if now < before);
        !self.failed && (self.done || smaller)
    }
}

/// How to open a session again. The protocol wants its folder, and a session is not trusted to
/// come back with the model the owner chose.
#[derive(Clone)]
struct Room {
    session: String,
    cwd: PathBuf,
    model: Option<String>,
}
/// Kept while the engine runs. Without it the conversation is summarised from our own messages.
#[derive(Default)]
pub(super) struct Shortening {
    offered: bool,
    /// It took the command and never said what became of it. Asking again could only cost more.
    silent: bool,
    rooms: VecDeque<Room>,
}
impl Shortening {
    fn remember(&mut self, room: Room) {
        self.rooms.retain(|r| r.session != room.session);
        self.rooms.push_back(room);
        if self.rooms.len() > ROOMS {
            self.rooms.pop_front();
        }
    }
}

impl Acp {
    pub(super) fn shortening(&self) -> MutexGuard<'_, Shortening> {
        self.shortening.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub(super) fn can_shorten(&self) -> bool {
        let s = self.shortening();
        self.is_opencode() && s.offered && !s.silent
    }
    /// Keep what this program said about its commands.
    pub(super) fn learn(&self, live: &Live) {
        if let Some(offered) = live.watch.offered.filter(|_| self.is_opencode()) {
            self.shortening().offered = offered;
        }
    }
    pub(super) fn remember(&self, session: &str, cwd: &Path, model: Option<&str>) {
        if self.is_opencode() {
            let model = model.map(Into::into);
            self.shortening().remember(Room { session: session.into(), cwd: cwd.into(), model });
        }
    }
    /// The session to keep after a turn. A held one keeps its mark, because it is never resumed.
    pub(super) fn after_turn(&self, live: &Live, session: Option<String>) -> Option<String> {
        let shortened = self.is_opencode() && live.watch.done;
        session.map(|s| match split(&s) {
            (id, told) if shortened && !told.ends_with(HELD) => format!("{id}#{RETELL}"),
            _ => s,
        })
    }

    pub(super) async fn shorten(&self, session: &str) -> Result<Option<String>> {
        let (id, told) = split(session);
        if !self.can_shorten() || told.ends_with(HELD) {
            return Ok(None);
        }
        let mut busy = self.claim(Some(id))?;
        let room = self.shortening().rooms.iter().find(|r| r.session == id).cloned();
        let Some(room) = room.filter(|r| r.cwd.is_dir()) else { return Ok(None) };
        let mut live = self.open(Errand { cwd: Some(room.cwd.clone()), ..Errand::default() }).await?;
        busy.until_exit(live.peer.gone());
        let shortened = self.shorten_in(&mut live, &room).await;
        self.learn(&live);
        if shortened.is_ok() {
            live.peer.finish(Duration::from_secs(5)).await; // let it save
        } else {
            live.peer.stop_and_wait().await;
        }
        Ok(shortened?.then(|| format!("{id}#{RETELL}")))
    }

    /// `false` if nothing was asked of it: the session is gone, or it does not list the command.
    async fn shorten_in(&self, live: &mut Live, room: &Room) -> Result<bool> {
        let (name, id) = (&*self.about.name, &*room.session);
        let Some(method) = reopening(&live.hello) else { return Ok(false) };
        live.watch.session = Some(id.into());
        let params = json!({ "sessionId": id, "cwd": room.cwd, "mcpServers": [] });
        let about = match Self::call(live, method, params, RESTORE).await {
            Ok(about) => about,
            Err(CallError::Refused(e)) if super::missing_session(&e) => return Ok(false),
            Err(e) => return Err(self.explain(live, e).await),
        };
        // The command is paid for like any message, so never on a model nobody chose.
        self.choose(live, id, &about, room.model.as_deref(), None).await?;
        Self::listen(live, LISTED, |w| w.offered.is_some()).await;
        if !*live.watch.offered.get_or_insert(false) {
            return Ok(false);
        }
        live.watch.begin();
        let ask = json!({ "sessionId": id, "prompt": [{ "type": "text", "text": format!("/{COMMAND}") }] });
        // `call` refuses whatever it asks for meanwhile: this work needs no tools.
        let end = match Self::call(live, "session/prompt", ask, SHORTEN).await {
            Ok(end) => end,
            Err(e) => return Err(self.explain(live, e).await),
        };
        if end["stopReason"] == "end_turn" {
            Self::listen(live, CONFIRMED, |w| w.failed || w.confirmed()).await;
            if live.watch.confirmed() {
                return Ok(true);
            }
            if !live.watch.failed {
                self.shortening().silent = true;
                let detail = "it did not say that it shortened the conversation";
                return Err(fault::protocol(&self.about.id, name, detail));
            }
        }
        Err(fault::down(&self.about.id, name).detail("it did not finish shortening the conversation"))
    }

    async fn listen(live: &mut Live, limit: Duration, enough: fn(&Watch) -> bool) {
        let Live { peer, news, watch, .. } = live;
        let wait = async {
            while !enough(watch) {
                let Some(m) = news.recv().await else { return };
                watch.hear(&m);
                Self::decline(peer, m).await;
            }
        };
        let _ = tokio::time::timeout(limit, wait).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(w: &mut Watch, session: &str, update: Value) {
        let params = json!({ "sessionId": session, "update": update });
        w.hear(&Incoming::Note { method: "session/update".into(), params });
    }

    #[test]
    fn only_this_session_and_only_a_finished_compaction_count() {
        let notice = |status: &str| {
            json!({ "sessionUpdate": "session_info_update",
            "_meta": { "opencode/compaction": { "status": status, "messageId": "m1" } } })
        };
        let standard = |status: &str| {
            json!({ "sessionUpdate": "compaction_update",
            "compactionId": "c1", "status": status })
        };
        let mut w = Watch { session: Some("mine".into()), ..Watch::default() };
        heard(&mut w, "other", notice("completed"));
        heard(&mut w, "mine", json!({ "sessionUpdate": "session_info_update", "title": "Named" }));
        heard(&mut w, "mine", standard("in_progress"));
        assert!(!w.confirmed());
        heard(&mut w, "mine", notice("completed"));
        assert!(w.confirmed());
        w.begin(); // a repeated past proves nothing about what comes next
        assert!(!w.confirmed());
        heard(&mut w, "mine", standard("completed"));
        assert!(w.confirmed());
        heard(&mut w, "mine", standard("failed"));
        heard(&mut w, "mine", notice("completed"));
        assert!(!w.confirmed() && !w.done);
    }

    #[test]
    fn a_smaller_context_counts_only_against_a_known_size() {
        let usage = |used: u64| json!({ "sessionUpdate": "usage_update", "used": used, "size": 1000 });
        let mut w = Watch::default();
        w.begin();
        heard(&mut w, "s", usage(100));
        assert!(!w.confirmed());
        w.begin();
        heard(&mut w, "s", usage(100));
        assert!(!w.confirmed());
        heard(&mut w, "s", usage(20));
        assert!(w.confirmed());
    }

    #[test]
    fn a_command_is_known_by_its_exact_name() {
        let list = |name: &str| {
            json!({ "sessionUpdate": "available_commands_update",
            "availableCommands": [{ "name": name, "description": "compact the session" }] })
        };
        let mut w = Watch::default();
        assert_eq!(w.offered, None);
        heard(&mut w, "s", list("compact-notes"));
        assert_eq!(w.offered, Some(false));
        heard(&mut w, "s", list("compact"));
        assert_eq!(w.offered, Some(true));
    }

    #[test]
    fn the_oldest_folders_are_let_go() {
        let mut s = Shortening::default();
        let room = |n: usize| Room { session: n.to_string(), cwd: PathBuf::new(), model: None };
        (0..=ROOMS).for_each(|n| s.remember(room(n)));
        s.remember(room(1)); // used again
        assert_eq!(s.rooms.len(), ROOMS);
        assert_eq!(s.rooms.front().unwrap().session, "2");
        assert_eq!(s.rooms.back().unwrap().session, "1");
    }
}
