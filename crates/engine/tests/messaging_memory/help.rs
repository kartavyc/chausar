use super::*;
use chausar_kernel::Role;

const PREVIEW: &str = "inbox.team_help_preview";
const ASK: &str = "inbox.ask_team";
const ANSWER: &str = "inbox.team_reply_preview";
const DRAFT: &str = "inbox.team_reply";
const WORDS: &str = "Yes, you can collect it tomorrow.";

impl Studio {
    async fn linked(&self) -> String {
        self.note().await;
        let thread = self.slack("studio", 1, "C1:100").await;
        op(&self.c, SAVE, self.save(&self.view().await)).await;
        assert!(self.c.call(PREVIEW, json!({"id":thread})).await.is_err());
        self.arrive("studio", 2, "C1:100", "U1", "Tomorrow? @Asha", json!({"hidden":"private canary"})).await;
        thread
    }

    fn member(&self) -> Ctx {
        self.c
            .k
            .ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, self.c.workspace().ok())
    }

    async fn answer(&self, review: &Value) -> Value {
        let input = json!({"id":review["thread_id"],"revision":review["rooms"][0]["revision"]});
        for _ in 0..2 {
            assert_eq!(op(&self.c, ASK, input.clone()).await["id"], self.room);
        }
        let msg = self.post_answer(review, WORDS, "45f10f64-1826-4025-ae44-ed113c5461fb").await;
        let answer = op(&self.c, ANSWER, json!({"id":msg["id"]})).await;
        assert_eq!(answer["text"], WORDS);
        assert_eq!(answer["origin"], review["origin"]);
        json!({"id":msg["id"],"revision":answer["revision"]})
    }

    async fn post_answer(&self, review: &Value, text: &str, request: &str) -> Value {
        let post_id = format!("msg_help_{}", review["message_id"].as_str().unwrap());
        let post = op(&self.member(), "messages.get", json!({"id":post_id})).await;
        assert_eq!(post["parts"], json!([{"type":"team_post","text":review["post"]}]));
        let grants = op(&self.c, "people.audiences", json!({"for_post":true})).await;
        let access = grants
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["workspace_id"] == self.c.workspace().unwrap())
            .unwrap();
        let mut agents = vec![self.agent.as_str().unwrap(), self.other.as_str().unwrap()];
        agents.sort();
        let input = json!({"conversation_id":self.room,"text":text,"reply_to":post_id,
            "expected_reply_updated_at":post["updated_at"],"request_id":request,
            "expected_access":access["review"]["revision"],"expected_agents":agents});
        op(&self.member(), "messages.post_to_team", input).await
    }

    async fn recover_team_after_power_cut(&mut self) {
        let home = testkit::power_cut(&self.c.k).home(&self.c.k).await;
        let k = Self::open(home, &self.queue, &self.model, true);
        self.c = k.ctx(Actor::Owner, self.c.workspace().ok());
        k.start().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_reviewed_post_and_one_draft_survive_a_restart() {
    let mut s = Studio::setup(true).await;
    let thread = s.linked().await;
    let r = op(&s.c, PREVIEW, json!({"id":thread})).await;
    assert_eq!(r["post"], "Slack · C1:100 · U1\n\nTomorrow? @Asha");
    assert_eq!(r["group"], true);
    assert_eq!(r["rooms"][0]["readers"].as_array().unwrap().len(), 2);
    assert!(!r.to_string().contains("Cobalt") && !r.to_string().contains("canary"));
    let input = s.answer(&r).await;
    s.recover_team_after_power_cut().await;
    for _ in 0..2 {
        assert_eq!(op(&s.c, DRAFT, input.clone()).await["id"], thread);
    }
    let view = op(&s.c, "inbox.thread", json!({"id":thread})).await;
    let drafts: Vec<_> = view["messages"].as_array().unwrap().iter().filter(|m| m["text"] == WORDS).collect();
    assert_eq!(drafts.len(), 1);
    let draft = drafts[0];
    assert_eq!(draft["delivery"], "draft");
    assert_eq!(draft["meta"]["team_current"], true);
    assert_eq!(draft["attachments"], json!([]));
    assert_eq!(draft["meta"]["reply_route"], view["route"]);
    assert!(!op(&s.member(), "inbox.thread", json!({"id":thread})).await.to_string().contains(WORDS));
    let send = json!({"thread_id":thread,"draft_id":draft["id"],"key":"owner-review",
        "route":view["route"],"text":WORDS,"reply_revision":view["reply_revision"]});
    assert!(s.member().call("inbox.send", send.clone()).await.is_err());
    // Suppressing the individual also stops a draft addressed to the group.
    op(&s.c, "suppression.add", json!({"channel":"slack","value":"U1","reason":"Asked"})).await;
    assert!(s.c.call(DRAFT, input.clone()).await.is_err());
    let failure = s.c.call("inbox.send", send.clone()).await.unwrap_err();
    assert_eq!(failure.code, chausar_kernel::Code::Denied, "{failure:?}");
    let before = s.view().await;
    op(&s.c, SAVE, json!({"id":s.room,"revision":before["revision"],"notes":[],"scopes":[]})).await;
    assert!(s.c.call(DRAFT, input.clone()).await.is_err());
    assert_eq!(s.c.call("inbox.send", send).await.unwrap_err().code, chausar_kernel::Code::Conflict);
    s.c.read(|db| {
        assert!(!db.prepare("SELECT 1 FROM receipts")?.exists([])?);
        assert!(!db.prepare("SELECT 1 FROM inbox_outbox WHERE state!='draft'")?.exists([])?);
        Ok(())
    })
    .unwrap();
    let source = r["message_id"].as_str().unwrap();
    s.c.k
        .forget(
            "owner",
            &chausar_kernel::Forget {
                workspace_id: s.c.workspace().unwrap().to_owned(),
                record_id: source.into(),
                ..Default::default()
            },
        )
        .unwrap();
    s.c.read(|db| {
        assert!(
            !db.prepare("SELECT 1 FROM inbox_messages WHERE id=?")?
                .exists([draft["id"].as_str().unwrap()])?
        );
        assert!(
            !db.prepare("SELECT 1 FROM message_parts WHERE message_id=? AND body LIKE '%Tomorrow?%'")?
                .exists([format!("msg_help_{source}")])?
        );
        Ok(())
    })
    .unwrap();
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_host_owner_and_same_arrival_account_and_audience() {
    let s = Studio::setup(true).await;
    let thread = s.linked().await;
    let r = op(&s.c, PREVIEW, json!({"id":thread})).await;
    let ask = json!({"id":thread,"revision":r["rooms"][0]["revision"]});
    let answer = s.answer(&r).await;
    let away = testkit::owner(&s.c.k);
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        op(&s.c, "agents.update", json!({"id":s.agent,"autonomy":level})).await;
        let agent = s.c.k.ctx(
            Actor::Agent { agent_id: s.agent.as_str().unwrap().into(), run_id: "test".into() },
            s.c.workspace().ok(),
        );
        for who in [
            &agent,
            &s.member(),
            &away,
            &s.c.clone().with_remote_origin(true),
            &s.c.clone().with_paired(true),
        ] {
            for (name, input) in [
                (PREVIEW, json!({"id":thread})),
                (ASK, ask.clone()),
                (ANSWER, json!({"id":answer["id"]})),
                (DRAFT, answer.clone()),
            ] {
                assert!(who.call(name, input).await.is_err(), "{name}");
            }
        }
    }
    s.c.write(|tx| {
        tx.execute("UPDATE devices SET role='viewer' WHERE id='member'", [])?;
        Ok(())
    })
    .unwrap();
    assert!(s.c.call(DRAFT, answer).await.is_err());
    assert!(s.c.call(ASK, ask.clone()).await.is_err());
    s.c.write(|tx| {
        tx.execute("UPDATE devices SET role='member' WHERE id='member'", [])?;
        Ok(())
    })
    .unwrap();
    s.arrive("studio", 3, "C1:100", "U2", "Different sender", json!({})).await;
    assert!(s.c.call(PREVIEW, json!({"id":thread})).await.is_err());
    assert!(s.c.call(ASK, ask).await.is_err());
    s.arrive("studio", 4, "C1:100", "U1", "Changed account", json!({})).await;
    let r = op(&s.c, PREVIEW, json!({"id":thread})).await;
    s.c.write(|tx| {
        tx.execute("UPDATE connections SET account=json_set(account,'$.id','T9:U9') WHERE id='studio'", [])?;
        Ok(())
    })
    .unwrap();
    assert!(s.c.call(ASK, json!({"id":thread,"revision":r["rooms"][0]["revision"]})).await.is_err());
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn discord_grant_and_telegram_topic_cannot_be_widened() {
    let s = Studio::setup(true).await;
    s.note().await;
    s.discord(1, "chausar allow review").await;
    s.discord_access(json!({"action":"approve","agent_id":s.agent})).await;
    s.discord(2, "Before linking").await;
    s.pair().await;
    s.telegram(14, "Before linking").await;
    op(&s.c, SAVE, s.save(&s.view().await)).await;
    s.telegram(15, "In one topic").await;
    let topic = s.thread("bot", "-301");
    let e = s.c.call(PREVIEW, json!({"id":topic})).await.unwrap_err();
    assert!(e.message.contains("topic"), "{e:?}");
    s.discord(3, "Question").await;
    let thread = s.thread("guild", "401");
    let r = op(&s.c, PREVIEW, json!({"id":thread})).await;
    assert_eq!(r["origin"]["thread"], "301/401");
    let answer = s.answer(&r).await;
    s.discord_access(json!({"action":"revoke"})).await;
    assert!(s.c.call(DRAFT, answer).await.is_err());
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn approved_telegram_group_keeps_the_member_and_original_chat() {
    let s = Studio::setup(true).await;
    s.note().await;
    s.pair().await;
    s.arrive("bot", 20, "-402", "71", "Join", json!({})).await;
    let rows = op(&s.c, "inbox.telegram_groups", json!({})).await;
    let member = rows.as_array().unwrap().iter().find(|g| g["group_id"] == "-402").unwrap();
    op(
        &s.c,
        "inbox.telegram_group_decide",
        json!({
            "id":member["id"],"revision":member["revision"],"action":"approve"
        }),
    )
    .await;
    s.arrive("bot", 21, "-402", "71", "First question", json!({})).await;
    op(&s.c, SAVE, s.save(&s.view().await)).await;
    s.arrive("bot", 22, "-402", "71", "When is pickup?", json!({})).await;
    let thread = s.thread("bot", "-402");
    let r = op(&s.c, PREVIEW, json!({"id":thread})).await;
    assert_eq!(r["origin"]["sender"], "71");
    assert_eq!(r["origin"]["thread"], "-402");
    assert_eq!(r["group"], true);
    let input = s.answer(&r).await;
    op(&s.c, DRAFT, input.clone()).await;
    let view = op(&s.c, "inbox.thread", json!({"id":thread})).await;
    assert_eq!(view["reply_to"], "-402");
    let draft = view["messages"].as_array().unwrap().iter().find(|m| m["text"] == WORDS).unwrap();
    assert!(!draft.to_string().contains("Direct private canary"));
    s.arrive("bot", 23, "-402", "72", "Another member", json!({})).await;
    assert!(s.c.call(DRAFT, input).await.is_err());
    assert!(s.c.call(PREVIEW, json!({"id":thread})).await.is_err());
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attachments_and_private_context_never_become_a_reply() {
    let s = Studio::setup(true).await;
    let thread = s.linked().await;
    let r = op(&s.c, PREVIEW, json!({"id":thread})).await;
    let input = s.answer(&r).await;
    let mut substituted = input.clone();
    substituted["text"] = json!("Unreviewed");
    assert!(s.c.call(DRAFT, substituted).await.is_err());
    let set = |body: Value| {
        s.c.write(|tx| {
            tx.execute(
                "UPDATE message_parts SET body=? WHERE message_id=? AND idx=0",
                params![body.to_string(), input["id"].as_str()],
            )?;
            Ok(())
        })
        .unwrap()
    };
    for body in [
        json!({"type":"team_post","text":"Private <!--note-->"}),
        json!({"type":"team_post","text":"Changed"}),
        json!({"type":"text","text":"A private question for an agent"}),
        json!({"type":"team_post","text":WORDS,"attachments":[{
            "file_id":"private","version":1,"name":"notes","size":12,"mime":"text/plain","sha256":"unavailable"}]}),
    ] {
        set(body);
        assert!(s.c.call(DRAFT, input.clone()).await.is_err());
    }
    s.c.write(|tx| {
        tx.execute(
            "UPDATE inbox_messages SET attachments=? WHERE id=?",
            params![
                json!([{"name":"invoice","mime":"text/plain","size":12}]).to_string(),
                r["message_id"].as_str()
            ],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(s.c.call(PREVIEW, json!({"id":thread})).await.is_err());
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_separate_owner_send_can_reach_the_original_synthetic_slack_thread() {
    let s = Studio::setup(true).await;
    *s.queue.capture.lock().unwrap() = Some(vec![]);
    let thread = s.linked().await;
    let r = op(&s.c, PREVIEW, json!({"id":thread})).await;
    let input = s.answer(&r).await;
    op(&s.c, DRAFT, input.clone()).await;
    let view = op(&s.c, "inbox.thread", json!({"id":thread})).await;
    let draft = view["messages"].as_array().unwrap().iter().find(|m| m["text"] == WORDS).unwrap();
    let id = draft["id"].as_str().unwrap();
    let send = json!({"thread_id":thread,"draft_id":id,"key":format!("draft:{id}"),
        "route":view["route"],"text":WORDS,"reply_revision":view["reply_revision"]});
    for (field, value) in
        [("to", "C2"), ("text", "Other words"), ("route", "another-account"), ("reply_revision", "old")]
    {
        let mut changed = send.clone();
        changed[field] = json!(value);
        assert!(s.c.call("inbox.send", changed).await.is_err());
    }
    // A group does not inherit consent from a member writing in it.
    let refused = s.c.call("inbox.send", send.clone()).await.unwrap_err();
    assert_eq!(refused.data.unwrap()["blocks"][0]["code"], "no_consent");
    assert_eq!(*s.queue.capture.lock().unwrap(), Some(vec![]));
    op(
        &s.c,
        "consent.record",
        json!({"address":"C1:100","channel":"slack","purpose":"reply","granted":true,
        "evidence":{"source":"synthetic fixture","text":"Reply here.","given_by":"person"}}),
    )
    .await;
    assert_eq!(op(&s.c, "inbox.send", send).await["state"], "sent");
    assert_eq!(
        *s.queue.capture.lock().unwrap(),
        Some(vec![json!({"connection":"studio","input":{
            "to":"C1:100","thread":"C1:100","text":WORDS,"key":format!("inbox:studio:{id}")
        }})])
    );
    assert!(s.c.call(DRAFT, input).await.is_err());
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn discard_requires_a_fresh_review_and_a_separate_send_for_the_correction() {
    let mut s = Studio::setup(true).await;
    *s.queue.capture.lock().unwrap() = Some(vec![]);
    let thread = s.linked().await;
    let r = op(&s.c, PREVIEW, json!({"id":thread})).await;
    let first = s.answer(&r).await;
    let words = "Please collect it on Monday instead.";
    let next = s.post_answer(&r, words, "bed8e7f6-1826-4025-ae44-ed113c5461fb").await;
    let preview = json!({"id":next["id"]});
    let early = op(&s.c, ANSWER, preview.clone()).await;
    let stale = json!({"id":next["id"],"revision":early["revision"]});
    op(&s.c, DRAFT, first.clone()).await;
    for id in [&first["id"], &next["id"]] {
        let error = s.c.call(ANSWER, json!({"id":id})).await.unwrap_err();
        assert!(error.message.contains("discard"), "{error:?}");
    }
    assert!(s.c.call(DRAFT, stale.clone()).await.is_err());
    let view = op(&s.c, "inbox.thread", json!({"id":thread})).await;
    let old = view["messages"].as_array().unwrap().iter().find(|m| m["delivery"] == "draft").unwrap();
    let old_send = json!({"thread_id":thread,"draft_id":old["id"],"key":"old-send",
        "route":view["route"],"text":WORDS,"reply_revision":view["reply_revision"]});
    let discard = json!({"id":old["id"]});
    assert!(s.member().call("inbox.discard", discard.clone()).await.is_err());
    op(&s.c, "inbox.discard", discard).await;
    s.recover_team_after_power_cut().await;
    for input in [first, stale] {
        let error = s.c.call(DRAFT, input).await.unwrap_err();
        assert!(error.message.contains("again"), "{error:?}");
    }
    let fresh = op(&s.c, ANSWER, preview.clone()).await;
    assert_ne!(early["revision"], fresh["revision"]);
    assert_eq!(fresh["origin"], r["origin"]);
    assert_eq!(fresh["text"], words);
    let save = json!({"id":next["id"],"revision":fresh["revision"]});
    let (a, b) = tokio::join!(op(&s.c, DRAFT, save.clone()), op(&s.c, DRAFT, save.clone()));
    assert_eq!(a, b);
    assert_eq!(a["id"], thread);
    let view = op(&s.c, "inbox.thread", json!({"id":thread})).await;
    let drafts: Vec<_> =
        view["messages"].as_array().unwrap().iter().filter(|m| m["delivery"] == "draft").collect();
    assert_eq!(drafts.len(), 1);
    let id = drafts[0]["id"].as_str().unwrap();
    assert_ne!(id, old["id"]);
    assert_eq!(drafts[0]["meta"]["team_current"], true);
    assert_eq!(drafts[0]["text"], words);
    assert_eq!(*s.queue.capture.lock().unwrap(), Some(vec![]));
    op(
        &s.c,
        "consent.record",
        json!({"address":"C1:100","channel":"slack","purpose":"reply","granted":true,
        "evidence":{"source":"synthetic fixture","text":"Reply here.","given_by":"person"}}),
    )
    .await;
    assert!(s.c.call("inbox.send", old_send).await.is_err());
    let send = json!({"thread_id":thread,"draft_id":id,"key":format!("draft:{id}"),
        "route":view["route"],"text":words,"reply_revision":view["reply_revision"]});
    let mut changed = send.clone();
    changed["to"] = json!("C2");
    assert!(s.c.call("inbox.send", changed).await.is_err());
    assert_eq!(*s.queue.capture.lock().unwrap(), Some(vec![]));
    assert_eq!(op(&s.c, "inbox.send", send.clone()).await["state"], "sent");
    let _ = s.c.call("inbox.send", send).await;
    for (name, input) in [(ANSWER, preview), (DRAFT, save)] {
        let error = s.c.call(name, input).await.unwrap_err();
        assert!(error.message.contains("already sent"), "{error:?}");
    }
    assert_eq!(
        *s.queue.capture.lock().unwrap(),
        Some(vec![json!({"connection":"studio","input":{
            "to":"C1:100","thread":"C1:100","text":words,"key":format!("inbox:studio:{id}")
        }})])
    );
    s.c.k
        .forget(
            "owner",
            &chausar_kernel::Forget {
                workspace_id: s.c.workspace().unwrap().to_owned(),
                record_id: r["message_id"].as_str().unwrap().into(),
                ..Default::default()
            },
        )
        .unwrap();
    s.c.read(|db| {
        assert!(!db.prepare("SELECT 1 FROM inbox_messages WHERE id GLOB 'msg_team_*'")?.exists([])?);
        Ok(())
    })
    .unwrap();
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pending_or_uncertain_team_send_cannot_be_replaced() {
    use chausar_connect::inbox::{OutboxEvent, OutboxMachine};
    let s = Studio::setup(true).await;
    let thread = s.linked().await;
    let r = op(&s.c, PREVIEW, json!({"id":thread})).await;
    let input = s.answer(&r).await;
    op(&s.c, DRAFT, input.clone()).await;
    let view = op(&s.c, "inbox.thread", json!({"id":thread})).await;
    let draft = view["messages"].as_array().unwrap().iter().find(|m| m["delivery"] == "draft").unwrap();
    let id = draft["id"].as_str().unwrap();
    for event in [OutboxEvent::Send, OutboxEvent::LoseTrack] {
        s.c.write(|tx| {
            tx.advance::<OutboxMachine>(id, event, None)?;
            Ok(())
        })
        .unwrap();
        assert!(s.c.call("inbox.discard", json!({"id":id})).await.is_err());
        for (name, args) in [(ANSWER, json!({"id":input["id"]})), (DRAFT, input.clone())] {
            let error = s.c.call(name, args).await.unwrap_err();
            assert!(error.message.contains("Check delivery"), "{error:?}");
        }
    }
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_discard_retires_the_previous_review_even_when_the_words_match() {
    let s = Studio::setup(true).await;
    let thread = s.linked().await;
    let r = op(&s.c, PREVIEW, json!({"id":thread})).await;
    let mut save = s.answer(&r).await;
    let mut ids = std::collections::HashSet::new();
    for attempt in 0..3 {
        op(&s.c, DRAFT, save.clone()).await;
        let view = op(&s.c, "inbox.thread", json!({"id":thread})).await;
        let draft = view["messages"].as_array().unwrap().iter().find(|m| m["delivery"] == "draft").unwrap();
        assert_eq!(draft["meta"]["team_current"], true);
        assert!(ids.insert(draft["id"].clone()));
        op(&s.c, "inbox.discard", json!({"id":draft["id"]})).await;
        assert!(s.c.call(DRAFT, save.clone()).await.is_err());
        let id = if attempt == 0 {
            s.post_answer(&r, WORDS, "e4891b57-41c9-46e3-9a2a-97c5c74fe7c1").await["id"].clone()
        } else {
            save["id"].clone()
        };
        let fresh = op(&s.c, ANSWER, json!({"id":id})).await;
        assert_ne!(save["revision"], fresh["revision"]);
        save = json!({"id":id,"revision":fresh["revision"]});
    }
    s.c.k.shutdown().await;
}
