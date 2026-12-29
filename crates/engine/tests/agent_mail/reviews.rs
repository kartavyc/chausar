//! One request, including the turns resumed by the owner's decisions.
use super::*;
use chausar_kernel::policy::PROPOSE_REPLY;

impl Desk {
    async fn wording(&self) -> (Value, Value, Value) {
        let threads = self.owner.call("inbox.threads", json!({"connection_id":self.account})).await.unwrap();
        let view = self.owner.call("inbox.thread", json!({"id":threads[0]["id"]})).await.unwrap();
        let conversation = json!({"thread_id":view["thread"]["id"],"route":view["route"]});
        let mut input = json!({"conversation":conversation,"connection_id":self.account,
            "reply_revision":view["reply_revision"]});
        input["reply"] = json!({"title":"Collection","body":"Your order is ready for collection."});
        let first = self
            .tool(
                "Save the collection reply and signature, then show me the email for review.",
                PROPOSE_REPLY,
                input.clone(),
            )
            .await
            .unwrap();
        input.as_object_mut().unwrap().remove("reply");
        input["signature"] = json!("धन्यवाद\nStudio team");
        (first, input, view)
    }

    async fn resumed_card(&self, run_id: &str, turn: u32) -> Value {
        testkit::eventually("same run resumed for the next review", || {
            let r = self.owner.read(|db| run::get(db, run_id)).unwrap();
            r.turn >= turn && matches!(r.state, RunState::Waiting | RunState::Done)
        })
        .await;
        let resumed = self.model.last().unwrap();
        assert_eq!(resumed.run_id, run_id);
        let request = resumed.results.last().unwrap().as_ref().unwrap();
        assert_eq!(request["status"], "waiting_for_owner");
        self.owner.call("approvals.get", json!({"id":request["approval_id"]})).await.unwrap()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_request_reviews_reply_signature_and_delivery_separately() {
    let d = Desk::open().await;
    let (first, signature, view) = d.wording().await;
    let run = d.model.last().unwrap().run_id;
    let query = signature["conversation"].clone();
    let original = d.owner.call("inbox.reply_library", query.clone()).await.unwrap();
    assert_eq!(first["facts"]["content"], original["revision"]);
    assert_eq!(shown(&first, "Proposed reply"), "Your order is ready for collection.");
    d.model.then([
        call("tools.search", json!({"query":PROPOSE_REPLY})),
        call("tools.call", json!({"name":PROPOSE_REPLY,"input":signature})),
        answer("Review the signature."),
    ]);
    d.owner.call("approvals.answer", decision(&first, true)).await.unwrap();
    let second = d.resumed_card(&run, 2).await;
    let resumed = d.model.last().unwrap();
    let hits = resumed.results[0].as_ref().unwrap().as_array().unwrap();
    assert!(hits.iter().any(|hit| hit["name"] == PROPOSE_REPLY));
    assert_ne!(first["id"], second["id"]);
    assert_eq!(second["tool"], PROPOSE_REPLY);
    assert_eq!(shown(&second, "Proposed signature"), signature["signature"]);
    let partial = d.owner.call("inbox.reply_library", query.clone()).await.unwrap();
    assert_eq!(partial["replies"], json!([first["input"]["reply"]]));
    assert_eq!(partial["signature"], original["signature"]);
    assert_ne!(partial["revision"], original["revision"]);
    assert_eq!(second["facts"]["content"], partial["revision"]);
    let mut stale = decision(&second, true);
    stale["seen"] = first["facts"]["bound"].clone();
    assert_eq!(d.owner.call("approvals.answer", stale).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.owner.call("inbox.reply_library", query.clone()).await.unwrap(), partial);
    d.no_delivery();

    let mut mail = query.clone();
    mail["text"] = json!(COPY);
    mail["key"] = json!("review-pickup");
    mail["reply_to_message_id"] = view["messages"][0]["id"].clone();
    d.model
        .then([call("tools.call", json!({"name":"inbox.send","input":mail})), answer("Review the email.")]);
    d.owner.call("approvals.answer", decision(&second, true)).await.unwrap();
    let send = d.resumed_card(&run, 3).await;
    let saved = d.owner.call("inbox.reply_library", query).await.unwrap();
    assert_eq!(saved["signature"], signature["signature"]);
    assert_eq!(saved["replies"], partial["replies"]);
    assert_eq!(send["tool"], "inbox.send");
    assert_eq!(send["facts"]["recipient"], CUSTOMER);
    assert_eq!(shown(&send, "From"), format!("Email (IMAP and SMTP) ({DESK})"));
    assert_eq!(shown(&send, "Message"), COPY);
    d.no_delivery();
    d.decide(&send, false).await;
    d.no_dispatch();
    d.owner.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_recorded_host_review_can_continue_and_only_for_wording() {
    use chausar_kernel::{Actor, Role, policy::AgentEmailAccess};
    use chausar_providers::testkit::Step;
    for case in ["missing", "unrelated", "copied", "paired", "remote", "declined"] {
        let d = Desk::open().await;
        let agent_id = d.chat["agent_ids"][0].as_str().unwrap();
        d.owner
            .call("agents.update", json!({"id":agent_id,"tools":["inbox.*","agents.create"]}))
            .await
            .unwrap();
        let (first, signature, _) = d.wording().await;
        let run = d.model.last().unwrap().run_id;
        let member =
            d.owner.clone().with_actor(Actor::Person { device_id: "member".into(), role: Role::Member });
        assert!(member.call("approvals.answer", decision(&first, true)).await.is_err());
        let responder = match case {
            "paired" => d.owner.clone().with_device(Some("paired"), true),
            "remote" => d.owner.clone().with_remote_origin(true),
            _ => d.owner.clone(),
        };
        d.model.then([Step::Hang]);
        responder.call("approvals.answer", decision(&first, case != "declined")).await.unwrap();
        testkit::eventually("resumed turn", || d.model.seen().len() == 2).await;
        assert_eq!(d.model.last().unwrap().run_id, run);
        let c = d.owner.clone().with_actor(Actor::Agent { agent_id: agent_id.into(), run_id: run.clone() });
        assert!(c.tool("agents.create").await.is_err());
        assert_eq!(c.call("agents.create", json!({"name":"Extra"})).await.unwrap_err().code, Code::Denied);
        let email = d.owner.k.ext::<AgentEmailAccess>().unwrap();
        assert!(!d.owner.write(|tx| (email.0)(tx, d.owner.workspace()?, agent_id, Some(&run))).unwrap());
        if matches!(case, "missing" | "unrelated" | "copied") {
            assert!(c.tool(PROPOSE_REPLY).await.is_ok());
            d.owner
                .write(|tx| {
                    let change = match case {
                        "missing" => "DELETE FROM channel_instruction_origins WHERE run_id=?",
                        "unrelated" => {
                            "UPDATE run_inputs SET ref='approval:unrelated' WHERE run_id=? AND kind='news'"
                        }
                        _ => {
                            "INSERT INTO run_inputs(run_id,kind,ref,text,at)
                          SELECT run_id,kind,ref,text,at FROM run_inputs WHERE run_id=? AND kind='news'"
                        }
                    };
                    assert_eq!(tx.execute(change, [&run])?, 1);
                    Ok(())
                })
                .unwrap();
        }
        assert!(c.tool(PROPOSE_REPLY).await.is_err(), "{case}");
        assert_eq!(c.call(PROPOSE_REPLY, signature).await.unwrap_err().code, Code::Denied, "{case}");
        assert_eq!(d.owner.call("approvals.list", json!({"state":"pending"})).await.unwrap(), json!([]));
        d.no_delivery();
        d.owner.k.shutdown().await;
    }
}

impl Desk {
    async fn saved_copy(&self) -> (Value, Value) {
        let view = self.read().await;
        let query = json!({"thread_id":view["thread"]["id"],"route":view["route"]});
        let empty = self.owner.call("inbox.reply_library", query.clone()).await.unwrap();
        let saved = self.owner.call("inbox.save_reply_library", json!({
            "conversation":query, "expected":empty["revision"],
            "replies":[{"title":"Collection","body":"Collect by 5 pm."},{"title":"Late","body":"Ask for a later slot."}],
            "signature":"Original studio signature"
        })).await.unwrap();
        (
            json!({"conversation":query,"connection_id":self.account,"reply_revision":view["reply_revision"]}),
            saved,
        )
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn owner_renames_removes_and_changes_the_signature_one_decision_at_a_time() {
    let d = Desk::open().await;
    let (base, mut saved) = d.saved_copy().await;
    let query = &base["conversation"];
    let mut prior = Value::Null;
    for (key, value, prompt, label, text) in [
        (
            "rename",
            json!({"from":"Collection","to":"Pickup"}),
            "Rename the Collection reply to Pickup, keeping the wording.",
            "New reply title",
            "Pickup",
        ),
        (
            "signature",
            json!("धन्यवाद\r\nस्टूडियो टीम"),
            "इस खाते के हस्ताक्षर बदलकर धन्यवाद और अगली पंक्ति में स्टूडियो टीम लिखें।",
            "Proposed signature",
            "धन्यवाद\nस्टूडियो टीम",
        ),
        (
            "remove",
            json!("Pickup"),
            "Remove the saved reply called Pickup from the orders mailbox.",
            "Reply to remove",
            "Pickup",
        ),
        (
            "clear_signature",
            json!(true),
            "ऑर्डर वाले ईमेल खाते से हस्ताक्षर हटा दें।",
            "After your yes",
            "The shared signature will be removed from this account. Nothing is sent.",
        ),
    ] {
        let mut input = base.clone();
        input[key] = value;
        let card = d.tool(prompt, PROPOSE_REPLY, input).await.unwrap();
        assert_eq!(card["facts"]["content"], saved["revision"]);
        assert_eq!(
            card["effect"],
            if matches!(key, "remove" | "clear_signature") { "delete" } else { "write" }
        );
        assert_eq!(shown(&card, "Account"), DESK);
        assert_eq!(shown(&card, label), text);
        assert!(shown(&card, "After your yes").ends_with("Nothing is sent."));
        for private in ["Collect by 5 pm.", "Ask for a later slot.", "Original studio signature"] {
            assert!(!card.to_string().contains(private));
        }
        if !prior.is_null() {
            let mut wrong = decision(&card, true);
            wrong["seen"] = prior;
            assert_eq!(d.owner.call("approvals.answer", wrong).await.unwrap_err().code, Code::Conflict);
        }
        prior = card["facts"]["bound"].clone();
        assert_eq!(d.owner.call("inbox.reply_library", query.clone()).await.unwrap(), saved);
        d.decide(&card, true).await;
        match key {
            "rename" => saved["replies"][0]["title"] = json!("Pickup"),
            "signature" => saved["signature"] = json!("धन्यवाद\nस्टूडियो टीम"),
            "remove" => {
                saved["replies"].as_array_mut().unwrap().remove(0);
            }
            "clear_signature" => saved["signature"] = json!(""),
            _ => unreachable!(),
        }
        let current = d.owner.call("inbox.reply_library", query.clone()).await.unwrap();
        assert_ne!(current["revision"], saved["revision"]);
        saved["revision"] = current["revision"].clone();
        assert_eq!(current, saved);
        d.no_dispatch();
    }
    assert!(!format!("{:?}", d.model.seen()).contains("Collect by 5 pm."));
    d.owner.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_different_connected_mailbox_new_message_or_revoked_delete_permission_blocks_changes() {
    let d = Desk::open().await;
    let other = connect(&d.owner, Server::default(), "billing@studio.test").await;
    let (mut input, saved) = d.saved_copy().await;
    input["remove"] = json!("Collection");
    let mut wrong = input.clone();
    wrong["connection_id"] = other;
    assert_eq!(
        d.tool("Remove Collection in billing.", PROPOSE_REPLY, wrong).await.unwrap_err().code,
        Code::Conflict
    );
    let card = d.tool("Remove Collection from orders.", PROPOSE_REPLY, input.clone()).await.unwrap();
    d.arrive("Please hold the order for tomorrow.").await;
    assert!(d.owner.call("approvals.answer", decision(&card, true)).await.is_err());
    d.decide(&card, false).await;
    let view = d.owner.call("inbox.thread", json!({"id":input["conversation"]["thread_id"]})).await.unwrap();
    input["reply_revision"] = view["reply_revision"].clone();
    let fresh = d
        .tool("Remove Collection after checking the latest request.", PROPOSE_REPLY, input.clone())
        .await
        .unwrap();
    d.owner
        .call(
            "permissions.save",
            json!({"policy":{"title":"Keep saved replies","rule":"deny","scope":{"effects":["delete"]}}}),
        )
        .await
        .unwrap();
    assert!(d.owner.call("approvals.answer", decision(&fresh, true)).await.is_err());
    assert_eq!(d.owner.call("inbox.reply_library", input["conversation"].clone()).await.unwrap(), saved);
    d.no_dispatch();
    d.owner.k.shutdown().await;
}
