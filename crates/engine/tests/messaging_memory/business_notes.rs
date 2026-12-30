use super::*;
use chausar_kernel::rusqlite::OptionalExtension;
use chausar_providers::testkit::call;

const LIST: &str = "inbox.business_notes";
const SHARE: &str = "inbox.share_business_note";
const FORGET: &str = "inbox.forget_business_note";
const PROPOSE: &str = "inbox.propose_business_note";

impl Studio {
    async fn restart(self) -> Self {
        let Self { c, queue, model, room, agent, other } = self;
        let home = c.k.home().clone();
        let clock = c.k.clock().clone();
        c.k.shutdown().await;
        drop(c);
        let k = testkit::open(home, clock, modules(&model, &queue));
        k.start().await.unwrap();
        Self { c: testkit::owner(&k), queue, model, room, agent, other }
    }

    async fn list(&self, id: &str) -> Value {
        op(&self.c, LIST, json!({"id":id})).await
    }

    async fn share(&self, id: &str) -> Value {
        op(&self.c, SHARE, share(&self.list(id).await, NOTE)).await
    }

    async fn ask(&self, room: &Value, fact: &str, proposal: &str) -> Result<Value> {
        self.model.then([
            call(
                "tools.call",
                json!({"name":PROPOSE,
            "input":{"connection_id":"studio","text":proposal}}),
            ),
            answer("Checked."),
        ]);
        let turn = op(
            &self.c,
            "messages.send",
            json!({"conversation_id":room,
            "text":format!("Suggest a public note for studio on Slack. {fact}")}),
        )
        .await;
        // A second message can wait behind the previous answer. Its send
        // receipt has no run ID yet. Follow the actual input when it starts.
        let result = || {
            let run = self
                .c
                .read(|db| {
                    Ok(db
                        .query_row(
                            "SELECT run_id FROM run_inputs WHERE ref=?",
                            [turn["message_id"].as_str().unwrap()],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()?)
                })
                .unwrap()?;
            self.model.seen().into_iter().find(|s| s.run_id == run && !s.results.is_empty())
        };
        testkit::eventually("note suggestion", || {
            self.c.k.clock().advance(SECOND / 5);
            result().is_some()
        })
        .await;
        result().unwrap().results.pop().unwrap()
    }
}

fn share(view: &Value, text: &str) -> Value {
    json!({"connection_id":view["connection_id"],"revision":view["revision"],
        "share_with_all_approved_chats":true,"text":text})
}

fn target(view: &Value) -> Value {
    json!({"connection_id":view["connection_id"],"revision":view["revision"],"note_id":view["notes"][0]["id"]})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opt_in_covers_future_approved_chats_only_on_the_named_connection() {
    let s = Studio::new().await;
    s.slack("studio", 1, "C1:100").await;
    s.slack("other", 2, "C1:100").await;
    s.discord(3, "chausar allow review").await;
    s.discord_access(json!({"action":"approve","agent_id":s.agent})).await;
    s.pair().await;
    s.arrive("studio", 14, "C1:100", "U1", "No notes yet", json!({})).await;
    s.seen("No notes yet", false).await;
    let first = s.share("studio").await;
    assert_eq!(first["notes"][0]["shared"], true);
    s.slack("studio", 15, "C2:200").await;
    s.arrive("studio", 16, "C2:200", "U2", "A new customer", json!({})).await;
    s.seen("A new customer", true).await;
    s.arrive("other", 17, "C1:100", "U1", "Another Slack account", json!({})).await;
    s.seen("Another Slack account", false).await;
    s.discord(18, "No Discord consent").await;
    s.seen("No Discord consent", false).await;
    s.telegram(19, "No Telegram consent").await;
    s.seen("No Telegram consent", false).await;
    s.share("guild").await;
    s.share("bot").await;
    s.discord(20, "Discord consent given").await;
    s.seen("Discord consent given", true).await;
    s.telegram(21, "Telegram consent given").await;
    s.seen("Telegram consent given", true).await;
    // A new sender on another Discord channel still needs both approvals.
    let place = json!({"discord_scope":{"guild_id":"302","channel_id":"402","sender_id":"502"}});
    s.arrive("guild", 22, "402", "502", "chausar allow review", place.clone()).await;
    s.discord_access(json!({"action":"approve","agent_id":s.other})).await;
    s.arrive("guild", 23, "402", "502", "Second Discord channel", place).await;
    s.seen("Second Discord channel", true).await;
    let topic = json!({"telegram_topic":"6"});
    s.arrive("bot", 24, "-302", "71", "Join another group", topic.clone()).await;
    let groups = op(&s.c, "inbox.telegram_groups", json!({})).await;
    let next = groups.as_array().unwrap().iter().find(|g| g["group_id"] == "-302:6").unwrap();
    assert_eq!(next["state"], "pending");
    op(
        &s.c,
        "inbox.telegram_group_decide",
        json!({"id":next["id"],"revision":next["revision"],"action":"approve"}),
    )
    .await;
    s.arrive("bot", 25, "-302", "71", "Second Telegram group", topic).await;
    s.seen("Second Telegram group", true).await;
    assert!(!s.model.seen().iter().any(|t| t.text().contains("Join another group")));
    s.c.read(|db| {
        for sql in [
            "SELECT 1 FROM receipts",
            "SELECT 1 FROM inbox_outbox WHERE state<>'draft'",
            "SELECT 1 FROM events WHERE data LIKE '%Cobalt pickup%'",
            "SELECT 1 FROM jobs WHERE payload LIKE '%Cobalt pickup%'",
            "SELECT 1 FROM run_inputs WHERE text LIKE '%Cobalt pickup%'",
            "SELECT 1 FROM memories WHERE text LIKE '%Cobalt pickup%'",
        ] {
            assert!(!db.prepare(sql)?.exists([])?, "{sql}");
        }
        Ok(())
    })
    .unwrap();
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_owner_checks_every_revision_and_an_account_change_cannot_revive_sharing() {
    let s = Studio::new().await;
    let empty = s.list("studio").await;
    let mut invalid = share(&empty, NOTE);
    invalid["share_with_all_approved_chats"] = json!(false);
    assert!(s.c.call(SHARE, invalid).await.is_err());
    for bad in ["", "OTP is private", &"a".repeat(501)] {
        assert!(s.c.call(SHARE, share(&empty, bad)).await.is_err());
    }
    let saved = s.share("studio").await;
    assert!(s.c.call(SHARE, share(&empty, NOTE)).await.is_err());
    let second = op(&s.c, "workspaces.create", json!({"name":"Another shop","kind":"business"})).await;
    let away = s.c.k.ctx(Actor::Owner, second["id"].as_str());
    let mut wrong = target(&saved);
    wrong["connection_id"] = json!("other");
    assert!(s.c.call(FORGET, wrong).await.is_err());
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        op(&s.c, "agents.update", json!({"id":s.agent,"autonomy":level})).await;
        let agent = testkit::agent(&s.c.k, s.agent.as_str().unwrap());
        for denied in [
            &agent,
            &away,
            &s.c.clone().with_paired(true),
            &s.c.clone().with_remote_origin(true),
            &s.c.clone().with_local_script(),
        ] {
            assert!(denied.call(LIST, json!({"id":"studio"})).await.is_err());
            assert!(denied.call(SHARE, share(&saved, NOTE)).await.is_err());
            assert!(denied.call(FORGET, target(&saved)).await.is_err());
            assert!(denied.call(PROPOSE, json!({"connection_id":"studio","text":NOTE})).await.is_err());
        }
    }
    s.c.write(|tx| {
        tx.execute("UPDATE connections SET belongs_type='shop',belongs_id='another' WHERE id='studio'", [])?;
        tx.execute("UPDATE connections SET belongs_type=NULL,belongs_id=NULL WHERE id='studio'", [])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(s.list("studio").await["notes"][0]["shared"], false);
    assert!(s.c.call(SHARE, share(&saved, NOTE)).await.is_err());
    s.slack("studio", 1, "C1:100").await;
    s.arrive("studio", 2, "C1:100", "U1", "After business change", json!({})).await;
    s.seen("After business change", false).await;
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn suggestion_is_private_until_edited_and_shared_and_forgetting_survives_restart() {
    let s = Studio::new().await;
    s.slack("studio", 1, "C1:100").await;
    let chat = op(&s.c, "conversations.create", json!({"agent_ids":[s.agent],"kind":"direct"})).await;
    op(&s.c, "agents.update", json!({"id":s.agent,"autonomy":"autonomous","plan_first":false})).await;
    let suggestion = "Cobalt pickup closes at 3 pm.";
    assert!(s.ask(&chat["id"], "Check pickup.", "Unrelated sender said this").await.is_err());
    assert_eq!(s.list("studio").await["notes"], json!([]));
    s.ask(&chat["id"], suggestion, suggestion).await.unwrap();
    let pending = s.list("studio").await;
    assert_eq!(pending["notes"][0]["proposed_by"], s.agent, "{pending}");
    assert_eq!(pending["notes"][0]["shared"], false);
    s.arrive("studio", 2, "C1:100", "U1", "Pending review", json!({})).await;
    s.seen("Pending review", false).await;
    assert!(
        !s.model
            .seen()
            .iter()
            .find(|t| t.text().contains("Pending review"))
            .unwrap()
            .text()
            .contains(suggestion)
    );
    let s = s.restart().await;
    assert_eq!(s.list("studio").await, pending);
    let mut accept = share(&pending, NOTE);
    accept["note_id"] = pending["notes"][0]["id"].clone();
    let live = op(&s.c, SHARE, accept).await;
    let s = s.restart().await;
    assert_eq!(s.list("studio").await, live);
    s.arrive("studio", 3, "C1:100", "U1", "After restart", json!({})).await;
    s.seen("After restart", true).await;
    let mut edit = share(&live, "Pickup now closes at 5 pm.");
    edit["note_id"] = live["notes"][0]["id"].clone();
    let edited = op(&s.c, SHARE, edit).await;
    assert!(s.c.call(FORGET, target(&live)).await.is_err());
    s.arrive("studio", 4, "C1:100", "U1", "Check new time", json!({})).await;
    s.seen("Check new time", false).await;
    assert!(
        s.model
            .seen()
            .iter()
            .find(|t| t.text().contains("Check new time"))
            .unwrap()
            .text()
            .contains("Pickup now closes at 5 pm.")
    );
    op(&s.c, FORGET, target(&edited)).await;
    let s = s.restart().await;
    assert_eq!(s.list("studio").await["notes"], json!([]));
    s.arrive("studio", 5, "C1:100", "U1", "No longer shared", json!({})).await;
    s.seen("No longer shared", false).await;
    assert!(
        !s.model
            .seen()
            .iter()
            .find(|t| t.text().contains("No longer shared"))
            .unwrap()
            .text()
            .contains("Pickup now closes at 5 pm.")
    );
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn waiting_work_rechecks_consent_and_never_uses_a_replacement_note() {
    let s = Studio::new().await;
    s.discord(1, "chausar allow review").await;
    s.discord_access(json!({"action":"approve","agent_id":s.agent})).await;
    let saved = s.share("guild").await;
    s.discord(2, "Live account note").await;
    s.seen("Live account note", true).await;
    for (n, marker) in [(3, "Waiting on note"), (4, "Waiting on access")] {
        let live = s.c.k.ext::<chausar_agents::run::live::Live>().unwrap();
        let count = chausar_agents::run::live::Live::default().permits.available_permits() as u32;
        let held = live.permits.clone().acquire_many_owned(count).await.unwrap();
        s.discord(n, marker).await;
        testkit::eventually("queued review", || {
            s.c.read(|db| {
                Ok(db
                    .prepare(
                        "SELECT 1 FROM runs r JOIN run_inputs i ON i.run_id=r.id
                WHERE r.state='working' AND instr(i.text,?)>0",
                    )?
                    .exists([marker])?)
            })
            .unwrap()
        })
        .await;
        if n == 3 {
            op(&s.c, FORGET, target(&saved)).await;
            s.share("guild").await;
        } else {
            s.discord_access(json!({"action":"revoke"})).await;
        }
        drop(held);
        s.seen(marker, false).await;
    }
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_note_cannot_override_memory_controls_or_enter_an_ordinary_chat() {
    let s = Studio::new().await;
    s.slack("studio", 1, "C1:100").await;
    s.share("studio").await;
    op(&s.c, "agents.ask", json!({"agent_id":s.agent,"tools":[],"prompt":"Ordinary question"})).await;
    s.seen("Ordinary question", false).await;
    let limits = |recall| json!({"note_chars":2000,"recall_chars":recall});
    op(
        &s.c,
        "memory.set_budget",
        json!({"agent_id":s.agent,"lengths":{"previous":limits(4000),"limits":limits(0)}}),
    )
    .await;
    s.arrive("studio", 2, "C1:100", "U1", "Zero allowance", json!({})).await;
    s.seen("Zero allowance", false).await;
    op(
        &s.c,
        "memory.set_budget",
        json!({"agent_id":s.agent,"lengths":{"previous":limits(0),"limits":limits(4000)}}),
    )
    .await;
    s.arrive("studio", 3, "C1:100", "U1", "Allowance restored", json!({})).await;
    s.seen("Allowance restored", true).await;
    // Memory search is a core tool. Its explicit permission rule governs recall.
    op(
        &s.c,
        "permissions.save",
        json!({"policy":{"title":"No recall","rule":"deny",
        "scope":{"tools":["memory.search"]}}}),
    )
    .await;
    s.arrive("studio", 4, "C1:100", "U1", "Recall denied", json!({})).await;
    s.seen("Recall denied", false).await;
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saying_yes_to_a_suggestion_does_not_consent_to_recall() {
    let s = Studio::new().await;
    s.slack("studio", 1, "C1:100").await;
    let chat = op(&s.c, "conversations.create", json!({"agent_ids":[s.agent],"kind":"direct"})).await;
    op(&s.c, "agents.update", json!({"id":s.agent,"autonomy":"suggest","plan_first":false})).await;
    let note = "Cobalt pickup closes at 4 pm.";
    let request = s.ask(&chat["id"], note, note).await.unwrap();
    assert_eq!(request["status"], "waiting_for_owner", "{request}");
    let card = op(&s.c, "approvals.get", json!({"id":request["approval_id"]})).await;
    assert_eq!(card["tool"], PROPOSE);
    assert!(card["facts"]["shown"].to_string().contains(note));
    assert_eq!(s.list("studio").await["notes"], json!([]));
    op(&s.c, "approvals.answer", json!({"id":card["id"],"approve":true,"seen":card["facts"]["bound"]})).await;
    testkit::eventually("proposal only", || {
        s.c.k.clock().advance(SECOND / 5);
        let a = s.c.read(|db| chausar_kernel::approval::get(db, card["id"].as_str().unwrap())).unwrap();
        assert_ne!(a.state, chausar_kernel::approval::ApprovalState::Failed, "{:?}", a.result);
        a.state == chausar_kernel::approval::ApprovalState::Done
    })
    .await;
    let pending = s.list("studio").await;
    assert_eq!(pending["notes"][0]["shared"], false);
    assert_eq!(pending["notes"][0]["proposed_by"], s.agent);
    assert_eq!(op(&s.c, FORGET, target(&pending)).await["notes"], json!([]));
    s.c.k.shutdown().await;
}
