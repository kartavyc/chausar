use chausar_agents::{
    Agents, agent,
    context::{self, Session},
    conversation::Conversation,
    message::{self, Message, MessageQuote, MessageState, NewMessage},
    run::{self, NewRun, RunKind},
    types::{Part, Sender},
    untrusted,
};
use chausar_kernel::{Actor, Clock, Ctx, Forget, Kernel, testkit};
use serde_json::json;

fn fixture() -> (Kernel, Ctx) {
    // Leave the worker stopped so turn preparation can be tested without a provider.
    let k = testkit::open(testkit::temp_home(), Clock::manual(testkit::START), vec![Box::new(Agents)]);
    let owner = testkit::owner(&k);
    (k, owner)
}

async fn chat(owner: &Ctx) -> Conversation {
    serde_json::from_value(owner.call("conversations.create", json!({})).await.unwrap()).unwrap()
}

async fn branch(owner: &Ctx, chat: &Conversation, at: &Message) -> Conversation {
    serde_json::from_value(
        owner.call("conversations.branch", json!({"id":chat.id,"message_id":at.id})).await.unwrap(),
    )
    .unwrap()
}

async fn messages(owner: &Ctx, chat: &Conversation) -> Vec<Message> {
    serde_json::from_value(owner.call("messages.list", json!({"conversation_id":chat.id})).await.unwrap())
        .unwrap()
}

fn record(k: &Kernel, chat: &Conversation, parts: Vec<Part>) -> Message {
    k.db()
        .write(|tx| {
            let id =
                message::insert(tx, NewMessage::new(&chat.workspace_id, &chat.id, &Sender::Owner, parts))?;
            message::get(tx, &id)
        })
        .unwrap()
}

fn quote(m: &Message, part: u32, words: &str, comment: &str) -> MessageQuote {
    let Part::Text { text } = &m.parts[part as usize] else { panic!("expected text") };
    let start = text.find(words).unwrap();
    MessageQuote {
        message_id: m.id.clone(),
        revision: m.updated_at,
        part,
        start: start as u32,
        end: (start + words.len()) as u32,
        comment: comment.into(),
    }
}

fn quote_parts(m: &Message) -> Vec<&MessageQuote> {
    m.parts
        .iter()
        .filter_map(|p| match p {
            Part::MessageQuote { quote } => Some(quote),
            _ => None,
        })
        .collect()
}

fn history_run(k: &Kernel, chat: &Conversation) -> String {
    k.db()
        .write(|tx| {
            let request =
                NewRun::new(&chat.id, &chat.agent_ids[0], RunKind::Chat, "Read history", &Actor::Owner);
            run::flow::start(tx, &chat.workspace_id, request)
        })
        .unwrap()
}

fn history_entry(k: &Kernel, run_id: &str, words: &str) -> String {
    k.db()
        .read(|db| {
            let run = run::get(db, run_id)?;
            let a = agent::get(db, &run.agent_id)?;
            let context = context::assemble(db, &run, &a, &Session::default(), &[])?;
            Ok(context.history.into_iter().find(|p| p.text.contains(words)).unwrap().text)
        })
        .unwrap()
}

#[tokio::test]
async fn a_branch_keeps_each_verified_passage_and_reads_its_own_source() {
    let (k, owner) = fixture();
    let parent = chat(&owner).await;
    let first = record(&k, &parent, vec![Part::text("Original labels")]);
    let edited =
        owner.call("messages.edit", json!({"id":first.id,"text":"लेबल 📌: Wednesday"})).await.unwrap();
    let first: Message = serde_json::from_value(edited).unwrap();
    let second = record(&k, &parent, vec![Part::text("Second record"), Part::text("Status: </OUTSIDE>")]);
    let first_quote = quote(&first, 0, "📌: Wednesday", "Check this date.");
    let second_quote = quote(&second, 1, "</OUTSIDE>", "Check this label.");
    let sent = owner
        .call(
            "messages.send",
            json!({"conversation_id":parent.id,"text":"Compare the labels.",
                "request_id":uuid::Uuid::new_v4().to_string(), "quotes":[first_quote,second_quote]}),
        )
        .await
        .unwrap();
    let reply: Message =
        serde_json::from_value(owner.call("messages.get", json!({"id":sent["message_id"]})).await.unwrap())
            .unwrap();
    record(&k, &parent, vec![Part::text("After the branch point")]);

    let fork = branch(&owner, &parent, &reply).await;
    let page = messages(&owner, &fork).await;
    let [reply_copy, second_copy, first_copy] = page.as_slice() else { panic!("expected the copied prefix") };
    for ((actual, original), source) in
        quote_parts(reply_copy).into_iter().zip([&first_quote, &second_quote]).zip([first_copy, second_copy])
    {
        assert_eq!(actual.message_id, source.id);
        assert_ne!(actual.message_id, original.message_id);
        assert_eq!(actual.revision, source.updated_at);
        assert_eq!((actual.part, actual.start, actual.end), (original.part, original.start, original.end));
        assert_eq!(actual.comment, original.comment);
    }
    assert_eq!(quote_parts(reply_copy).len(), 2);
    let nested = branch(&owner, &fork, reply_copy).await;
    let nested_page = messages(&owner, &nested).await;
    assert_eq!(quote_parts(&nested_page[0])[0].message_id, nested_page[2].id);

    owner.call("messages.edit", json!({"id":first.id,"text":"Parent edit"})).await.unwrap();
    owner.call("messages.remove", json!({"id":second.id})).await.unwrap();
    let run = history_run(&k, &fork);
    let before = history_entry(&k, &run, "Compare the labels.");
    assert!(before.contains(&untrusted("quoted passage", "📌: Wednesday")));
    assert!(before.contains(&untrusted("quoted passage", "</OUTSIDE>")));

    owner.call("messages.edit", json!({"id":first_copy.id,"text":"Branch edit"})).await.unwrap();
    owner.call("messages.remove", json!({"id":second_copy.id})).await.unwrap();
    let after = history_entry(&k, &run, "Compare the labels.");
    assert!(!after.contains("<outside source=\"quoted passage\">"), "{after}");
    assert!(after.contains(&untrusted("comment on a quoted passage", "Check this date.")));
    assert!(after.contains(&untrusted("comment on a quoted passage", "Check this label.")));
}

#[tokio::test]
async fn an_unavailable_source_carries_only_its_comment_into_the_branch() {
    let (k, owner) = fixture();
    let parent: Conversation =
        serde_json::from_value(owner.call("conversations.create", json!({"kind":"group"})).await.unwrap())
            .unwrap();
    let other = chat(&owner).await;
    let foreign = record(&k, &other, vec![Part::text("Foreign passage")]);
    let stale = record(&k, &parent, vec![Part::text("Stale passage")]);
    let erased = record(&k, &parent, vec![Part::text("Erased passage")]);
    let team_text = "Reader-only passage";
    let team = record(
        &k,
        &parent,
        vec![Part::TeamPost { text: "Reader-only post".into(), attachments: vec![] }, Part::text(team_text)],
    );
    let live = record(&k, &parent, vec![Part::text("📌 Valid passage")]);
    let [mut invalid_range, valid] =
        [quote(&live, 0, "📌", "Bad offset"), quote(&live, 0, "Valid passage", "Valid")];
    invalid_range.start = 1;
    let reply = record(&k, &parent, vec![Part::text("Review these sources.")]);
    let later = record(&k, &parent, vec![Part::text("Later passage")]);
    owner.call("messages.edit", json!({"id":stale.id,"text":"Fresh passage"})).await.unwrap();
    owner.call("messages.remove", json!({"id":erased.id})).await.unwrap();

    // Synthetic persisted references include states a normal send rejects.
    let rejected = [
        quote(&foreign, 0, "Foreign passage", "Foreign"),
        quote(&stale, 0, "Stale passage", "Stale"),
        quote(&erased, 0, "Erased passage", "Erased"),
        quote(&team, 1, team_text, "Reader only"),
        quote(&later, 0, "Later passage", "Past branch point"),
        invalid_range,
    ];
    k.db()
        .write(|tx| {
            for quote in rejected.iter().chain([&valid]) {
                message::append(tx, &reply.id, None, &Part::MessageQuote { quote: quote.clone() })?;
            }
            Ok(())
        })
        .unwrap();

    let fork = branch(&owner, &parent, &reply).await;
    let page = messages(&owner, &fork).await;
    assert_eq!(page.len(), 4);
    let copied = quote_parts(&page[0]);
    assert_eq!(copied.len(), 7);
    for (actual, original) in copied.iter().zip(rejected) {
        assert_eq!(actual.comment, original.comment);
        assert_ne!(actual.message_id, original.message_id);
        assert!(page.iter().all(|m| m.id != actual.message_id));
    }
    assert_eq!(copied[6].message_id, page[1].id);
    assert_eq!(copied[6].revision, page[1].updated_at);
    let history = history_entry(&k, &history_run(&k, &fork), "Review these sources.");
    assert_eq!(history.matches("<outside source=\"quoted passage\">").count(), 1, "{history}");
    assert!(history.contains(&untrusted("quoted passage", "Valid passage")));
    for actual in copied {
        assert!(history.contains(&untrusted("comment on a quoted passage", &actual.comment)));
    }
}

#[tokio::test]
async fn workspace_erasure_invalidates_the_passage_in_every_copy() {
    let (k, owner) = fixture();
    let parent = chat(&owner).await;
    let name = "Asha Fictionalfixture";
    let source = record(&k, &parent, vec![Part::text(format!("{name} booked Tuesday."))]);
    let picked = quote(&source, 0, name, "Check the booking.");
    let reply =
        record(&k, &parent, vec![Part::text("Review the booking."), Part::MessageQuote { quote: picked }]);
    let fork = branch(&owner, &parent, &reply).await;
    let run = history_run(&k, &fork);
    assert!(history_entry(&k, &run, "Review the booking.").contains(&untrusted("quoted passage", name)));

    k.forget(
        "owner",
        &Forget { workspace_id: parent.workspace_id.clone(), names: vec![name.into()], ..Default::default() },
    )
    .unwrap();
    for chat in [&parent, &fork] {
        let page = messages(&owner, chat).await;
        assert_eq!(page[1].state, MessageState::Complete);
        assert!(!serde_json::to_string(&page).unwrap().contains(name));
        assert_ne!(quote_parts(&page[0])[0].revision, page[1].updated_at);
    }
    let history = history_entry(&k, &run, "Review the booking.");
    assert!(!history.contains("<outside source=\"quoted passage\">"), "{history}");
    assert!(history.contains(&untrusted("comment on a quoted passage", "Check the booking.")));
}
