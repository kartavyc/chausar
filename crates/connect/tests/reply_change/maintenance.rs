//! Saved words stay out of proposals. Even a client that bypasses the desktop
//! comparison cannot replace an unrelated entry or act on an obsolete review.
use super::*;

impl Desk {
    fn change(&self, fields: Value) -> Value {
        let mut input = self.request.clone();
        let data = input.as_object_mut().unwrap();
        data.remove("reply");
        data.extend(fields.as_object().unwrap().clone());
        input
    }
}

#[tokio::test]
async fn invalid_or_combined_edits_are_never_offered() {
    let d = Desk::new("autonomous").await;
    let agent = d.start([Step::Hang]).await;
    for fields in [
        json!({"rename":{"from":"Quote","to":" Quote "}}),
        json!({"rename":{"from":"Quote","to":"New\nTitle"}}),
        json!({"rename":{"from":"Quote","to":"New","body":"Replacement"}}),
        json!({"rename":{"from":"Quote","to":"New"},"remove":"Other"}),
        json!({"remove":"Quote","clear_signature":true}),
        json!({"remove":"   "}),
        json!({"signature":" "}),
        json!({"clear_signature":false}),
        json!({"clear_signature":true,"signature":"New"}),
        json!({"remove":"Quote","send":true}),
    ] {
        let e = agent.call(PROPOSE_REPLY, d.change(fields)).await.unwrap_err();
        assert_ne!(e.code, Code::ApprovalRequired);
    }
    assert_eq!(ok(&d.owner, "approvals.list", json!({})).await, json!([]));
    d.k.shutdown().await;
}

#[tokio::test]
async fn guesses_do_not_reveal_saved_copy_and_never_change_a_similar_or_colliding_title() {
    for fields in [
        json!({"rename":{"from":"Quote","to":" OTHER "}}),
        json!({"rename":{"from":"quote","to":"New"}}),
        json!({"remove":"QUOTE"}),
        json!({"remove":"Absent"}),
        json!({"clear_signature":true}),
    ] {
        let d = Desk::new("prepare").await;
        if fields["clear_signature"] == true {
            let saved = d.library().await;
            ok(
                &d.owner,
                "inbox.save_reply_library",
                json!({"conversation":d.request["conversation"],
                "expected":saved["revision"],"signature":"","replies":saved["replies"]}),
            )
            .await;
        }
        let original = d.library().await;
        let agent = d.start([Step::Hang]).await;
        let yes = d.ask(&agent, d.change(fields)).await;
        let id = yes["id"].as_str().unwrap();
        let a = ok(&d.owner, "approvals.get", json!({"id":id})).await;
        assert!(!a.to_string().contains("Original words"));
        ok(&d.owner, "approvals.answer", yes.clone()).await;
        testkit::eventually("rejected change", || {
            let a = d.k.db().read(|db| approval::get(db, id)).unwrap();
            assert_ne!(a.state, approval::ApprovalState::Done);
            a.state == approval::ApprovalState::Failed
        })
        .await;
        assert_eq!(d.library().await, original);
        d.k.shutdown().await;
    }
}

#[tokio::test]
async fn even_a_restored_library_or_replaced_identity_cannot_refresh_an_old_review() {
    for (level, fields) in [
        ("suggest", json!({"rename":{"from":"Quote","to":"Cost"}})),
        ("prepare", json!({"remove":"Quote"})),
        ("within_limits", json!({"signature":"New signoff"})),
        ("autonomous", json!({"clear_signature":true})),
    ] {
        let d = Desk::new(level).await;
        let other = common::ready_connection(&d.k, "outlook", "desk@example.test");
        let agent = d.start([Step::Hang]).await;
        let mut wrong = d.change(fields.clone());
        wrong["connection_id"] = json!(other);
        assert_eq!(agent.call(PROPOSE_REPLY, wrong).await.unwrap_err().code, Code::Conflict);
        let initial = d.library().await;
        let mut yes = d.ask(&agent, d.change(fields.clone())).await;
        let member =
            d.owner.clone().with_actor(Actor::Person { device_id: "member".into(), role: Role::Member });
        assert!(member.call("approvals.answer", yes.clone()).await.is_err());
        d.save("Edited manually").await;
        d.save("Original words").await;
        let restored = d.library().await;
        assert_eq!(restored["replies"], initial["replies"]);
        assert_ne!(restored["revision"], initial["revision"]);
        assert_eq!(d.owner.call("approvals.answer", yes.clone()).await.unwrap_err().code, Code::Conflict);
        // Even supplying a fresh preview's bound cannot retarget the original decision.
        let id = yes["id"].as_str().unwrap().to_owned();
        let original = d.owner.read(|db| approval::get(db, &id)).unwrap();
        assert_eq!(original.facts.bound, Some(yes["seen"].as_str().unwrap().into()));
        let current = approval::now(&d.owner, &original, &original.input).await.unwrap();
        assert_ne!(current.bound, original.facts.bound);
        yes["seen"] = json!(current.bound);
        assert_eq!(d.owner.call("approvals.answer", yes).await.unwrap_err().code, Code::Conflict);
        let fresh = d.ask(&agent, d.change(fields)).await;
        assert_ne!(fresh["id"], id);
        assert_eq!(
            d.owner.read(|db| approval::get(db, &id)).unwrap().state,
            approval::ApprovalState::Withdrawn
        );
        assert_eq!(d.library().await, restored);
        let id = d.request["connection_id"].as_str().unwrap();
        d.owner
            .write(|tx| {
                Ok(tx.execute(
                    "UPDATE connections SET account=json_set(account,'$.id','replacement') WHERE id=?",
                    [id],
                )?)
            })
            .unwrap();
        assert!(d.owner.call("approvals.answer", fresh).await.is_err());
        d.k.shutdown().await;
    }
}

#[tokio::test]
async fn a_case_only_rename_keeps_the_body_and_a_final_removal_leaves_no_signature_or_reply() {
    let d = Desk::new("autonomous").await;
    let agent = d.start([Step::Hang]).await;
    let original = d.library().await;
    let yes = d.ask(&agent, d.change(json!({"rename":{"from":"Quote","to":"QUOTE"}}))).await;
    d.finish(yes).await;
    let renamed = d.library().await;
    assert_eq!(renamed["replies"][0], json!({"title":"QUOTE","body":"Original words"}));
    assert_eq!(renamed["replies"][1], original["replies"][1]);
    assert_eq!(renamed["signature"], original["signature"]);
    ok(
        &d.owner,
        "inbox.save_reply_library",
        json!({"conversation":d.request["conversation"],
        "expected":renamed["revision"],"signature":"","replies":[renamed["replies"][0]]}),
    )
    .await;
    let yes = d.ask(&agent, d.change(json!({"remove":"QUOTE"}))).await;
    d.finish(yes).await;
    assert_eq!(d.library().await["replies"], json!([]));
    assert_eq!(d.library().await["signature"], "");
    d.k.shutdown().await;
}
