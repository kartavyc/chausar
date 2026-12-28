use crate::Agents;
use crate::run::{self, RunKind, RunState, flow, waits::kind};
use chausar_kernel::{Actor, Code, Ctx, testkit};
use chausar_providers::testkit::{Scripted, Seen, answer, call};
use serde_json::{Value, json};
use std::sync::Arc;

const SHARED: &str = "Filing handbook marker sharedpoplar.";
const PRIVATE: &str = "Filing notebook marker privatemaple.";
const QUESTION: &str = "Check the filing index.";

struct Desk {
    owner: Ctx,
    brain: Arc<Scripted>,
    worker: String,
    note: Value,
}

impl Desk {
    async fn new() -> Self {
        let brain = Scripted::replying(|_| {
            vec![call("memory.search", json!({"query":"filing"})), answer("Checked.")]
        });
        let k = testkit::kernel(vec![
            Box::new(chausar_providers::testkit::module(brain.clone())),
            Box::new(Agents),
        ])
        .await;
        let owner = testkit::owner(&k);
        let worker = owner.call("agents.create", json!({"name":"Archivist"})).await.unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        owner.call("memory.save", json!({"text":SHARED})).await.unwrap();
        let note = owner
            .call(
                "memory.copy_private",
                json!({"agent_id":worker,"label":"Fictional notebook","text":PRIVATE}),
            )
            .await
            .unwrap();
        Self { owner, brain, worker, note }
    }

    async fn ok(&self, op: &str, input: Value) -> Value {
        self.owner.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }

    async fn chat(&self, group: bool) -> String {
        let mut agents = vec![self.worker.clone()];
        if group {
            agents.push(self.ok("agents.lead", json!({})).await["id"].as_str().unwrap().into());
        }
        self.ok("conversations.create", json!({"agent_ids":agents})).await["id"].as_str().unwrap().into()
    }

    async fn send(&self, chat: &str) -> Seen {
        let start = self
            .ok("messages.send", json!({"conversation_id":chat,"text":QUESTION,"to":[self.worker]}))
            .await;
        self.seen(start["run_id"].as_str().unwrap()).await
    }

    async fn seen(&self, id: &str) -> Seen {
        let run = || self.owner.read(|db| run::get(db, id)).unwrap();
        testkit::eventually("the scripted search to finish", || !run().state.is_open()).await;
        assert_eq!(run().state, RunState::Done);
        self.brain.seen().into_iter().find(|s| s.run_id == id).unwrap()
    }

    fn actor(&self, run: &str) -> Actor {
        Actor::Agent { agent_id: self.worker.clone(), run_id: run.into() }
    }
}

fn assert_search(seen: &Seen, private: bool) {
    let result = seen.results[0].as_ref().expect("memory.search should succeed").to_string();
    assert!(result.contains(SHARED), "{result}");
    assert_eq!(result.contains(PRIVATE), private, "{result}");
    let prompt = seen.text();
    assert!(prompt.contains(SHARED), "{prompt}");
    assert_eq!(prompt.contains(PRIVATE), private, "{prompt}");
}

#[tokio::test]
async fn group_and_discussion_see_shared_notes_and_the_owner_can_review_private_notes() {
    let d = Desk::new().await;
    let group = d.chat(true).await;
    let discussion = d.ok("conversations.discuss", json!({"channel_id":group,"title":"Filing"})).await;
    let want = json!({"id":d.note["id"]});
    for chat in [&group, discussion["id"].as_str().unwrap()] {
        let seen = d.send(chat).await;
        assert_search(&seen, false);
        let caller = d.owner.clone().with_actor(d.actor(&seen.run_id));
        assert_eq!(caller.call("memory.why", want.clone()).await.unwrap_err().code, Code::NotFound);
        assert!(caller.call("memory.save", json!({"text":PRIVATE,"private":true})).await.is_err());
    }
    assert_eq!(d.ok("memory.why", want).await["memory"], d.note);
    assert_eq!(d.ok("memory.list", json!({"agent_id":d.worker})).await, json!([d.note]));
}

#[tokio::test]
async fn delegated_work_cannot_resume_an_owner_session_with_private_notes() {
    let d = Desk::new().await;
    let group = d.chat(true).await;
    let parent = d.send(&group).await;
    let direct = d.chat(false).await;
    assert_search(&d.send(&direct).await, true);
    let followup = d.send(&direct).await;
    assert!(followup.session.is_some());
    assert_search(&followup, true);

    let ws = d.owner.workspace().unwrap();
    for detached in [true, false] {
        let id = d
            .owner
            .write(|tx| {
                let mut next =
                    flow::NewRun::new(&direct, &d.worker, RunKind::Ask, QUESTION, &d.actor(&parent.run_id))
                        .input(kind::NEWS, None, QUESTION);
                if detached {
                    next.parent_run_id = None;
                }
                let id = flow::start(tx, ws, next)?;
                flow::next(tx, &direct)?;
                Ok(id)
            })
            .unwrap();
        let delegated = d.seen(&id).await;
        assert_eq!(delegated.session.is_some(), !detached);
        assert_search(&delegated, false);
    }

    let owner_turn = d.send(&direct).await;
    assert!(owner_turn.session.is_some());
    assert_search(&owner_turn, true);
    let caller = d.owner.clone().with_actor(d.actor(&owner_turn.run_id));
    let saved =
        caller.call("memory.save", json!({"text":"Filing divider marker","private":true})).await.unwrap();
    assert_eq!(saved["agent_id"], d.worker);
}
