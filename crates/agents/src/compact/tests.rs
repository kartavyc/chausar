use super::{SUMMARY_INPUT, SummaryPlan, pending, prepare, prepare_from};
use crate::conversation::{self, ConversationCreate};
use crate::message::{self, MessageQuote, NewMessage};
use crate::types::{Part, Sender};
use chausar_kernel::{Clock, Kernel, Result, Tx, testkit};
use serde_json::json;

fn chat() -> (Kernel, String, String) {
    let k = testkit::open(testkit::temp_home(), Clock::manual(testkit::START), vec![Box::new(crate::Agents)]);
    let ws = testkit::first_workspace(&k);
    let chat =
        k.db().write(|tx| Ok(conversation::create(tx, &ws, ConversationCreate::default())?.id)).unwrap();
    (k, ws, chat)
}

fn post(tx: &Tx, ws: &str, chat: &str, parts: Vec<Part>) -> Result<message::Message> {
    let id = message::insert(tx, NewMessage::new(ws, chat, &Sender::Owner, parts))?;
    message::get(tx, &id)
}

fn quote(source: &message::Message, comment: &str) -> Part {
    let Part::Text { text } = &source.parts[0] else { panic!("source must have text") };
    Part::MessageQuote {
        quote: MessageQuote {
            message_id: source.id.clone(),
            revision: source.updated_at,
            part: 0,
            start: 0,
            end: text.len() as u32,
            comment: comment.into(),
        },
    }
}

fn plan(k: &Kernel, chat: &str) -> SummaryPlan {
    k.db().read(|db| prepare(db, chat, None, 0, SUMMARY_INPUT)).unwrap().expect("eligible history")
}

#[tokio::test]
async fn quote_only_posts_and_comments_reach_compaction_without_copying_the_passages() {
    let (k, ws, chat) = chat();
    let (live, changed, erased, bare, comments) = k
        .db()
        .write(|tx| {
            let live = post(tx, &ws, &chat, vec![Part::text("Original cedar sample")])?;
            let changed = post(tx, &ws, &chat, vec![Part::text("Obsolete ash sample")])?;
            let erased = post(tx, &ws, &chat, vec![Part::text("Withdrawn spruce sample")])?;
            let bare = post(tx, &ws, &chat, vec![quote(&live, "")])?;
            let comments = post(
                tx,
                &ws,
                &chat,
                vec![
                    quote(&changed, "रंग का नमूना रखें।\nCheck it in daylight."),
                    quote(&erased, "Save a second swatch."),
                ],
            )?;
            post(tx, &ws, &chat, vec![quote(&live, "Latest comment stays in the transcript.")])?;
            Ok((live, changed, erased, bare, comments))
        })
        .unwrap();
    let owner = testkit::owner(&k);
    owner.call("messages.edit", json!({"id":changed.id,"text":"Current birch sample"})).await.unwrap();
    owner.call("messages.remove", json!({"id":erased.id})).await.unwrap();

    let initial = plan(&k, &chat);
    assert_eq!(initial.last, comments.seq);
    assert_eq!(initial.prompt.matches("Owner: [Quoted passage omitted]").count(), 2);
    assert_eq!(initial.prompt.matches("[Quoted passage omitted]").count(), 3);
    assert!(initial.prompt.contains("Comment on the quote: रंग का नमूना रखें।\n  Check it in daylight."));
    assert!(initial.prompt.contains("Comment on the quote: Save a second swatch."));
    assert_eq!(initial.prompt.matches("Original cedar sample").count(), 1);
    assert_eq!(initial.prompt.matches("Current birch sample").count(), 1);
    for hidden in [&live.id, &changed.id, &erased.id, &bare.id] {
        assert!(!initial.prompt.contains(hidden.as_str()));
    }
    for hidden in ["Obsolete ash sample", "Withdrawn spruce sample", "Latest comment"] {
        assert!(!initial.prompt.contains(hidden));
    }
    assert!(
        k.db()
            .write(|tx| initial.save(tx, &ws, &chat, "The owner chose the original cedar sample."))
            .unwrap()
    );

    owner.call("messages.remove", json!({"id":live.id})).await.unwrap();
    let rebuilt = plan(&k, &chat);
    assert!(!rebuilt.prompt.contains("Original cedar sample"));
    assert!(rebuilt.prompt.contains("Save a second swatch."));
}

#[tokio::test]
async fn edits_and_deletions_reject_late_summaries_even_with_an_unchanged_cursor() {
    let (k, ws, chat) = chat();
    let (changed, erased) = k
        .db()
        .write(|tx| {
            let changed = post(tx, &ws, &chat, vec![Part::text("Old finish")])?;
            let erased = post(tx, &ws, &chat, vec![Part::text("Sample to remove")])?;
            post(tx, &ws, &chat, vec![quote(&erased, "Keep the separate measurement.")])?;
            post(tx, &ws, &chat, vec![Part::text("Current request")])?;
            Ok((changed, erased))
        })
        .unwrap();
    let owner = testkit::owner(&k);
    let before_edit = plan(&k, &chat);
    let history = k.db().read(|db| pending(db, &chat)).unwrap();
    owner.call("messages.edit", json!({"id":changed.id,"text":"New finish"})).await.unwrap();
    // An edit can also land between reading history and building the plan on a pooled reader.
    let during_edit =
        k.db().read(|db| prepare_from(db, &chat, &history, None, 0, SUMMARY_INPUT)).unwrap().unwrap();
    assert!(during_edit.prompt.contains("Old finish"));
    k.db()
        .write(|tx| {
            for stale in [before_edit, during_edit] {
                assert!(!stale.save(tx, &ws, &chat, "Old finish")?);
            }
            Ok(())
        })
        .unwrap();

    let before_delete = plan(&k, &chat);
    assert!(before_delete.prompt.contains("Sample to remove"));
    owner.call("messages.remove", json!({"id":erased.id})).await.unwrap();
    k.db()
        .write(|tx| {
            assert!(!before_delete.save(tx, &ws, &chat, "Sample to remove")?);
            let saved: (Option<String>, i64) =
                tx.query_row("SELECT summary, summary_upto FROM conversations WHERE id=?", [&chat], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            assert_eq!(saved, (None, 0));
            Ok(())
        })
        .unwrap();

    let current = plan(&k, &chat);
    assert!(!current.prompt.contains("Sample to remove"));
    assert!(current.prompt.contains("Keep the separate measurement."));
    assert!(k.db().write(|tx| current.save(tx, &ws, &chat, "Keep the separate measurement.")).unwrap());
}
