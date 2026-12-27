//! Fifth safety review, finding 39, turned round: "Empty the trash" deletes what the owner was
//! shown and nothing that arrived after. The question names every file (the first twenty, then how
//! many more), and the yes is tied to all of them; the transaction that deletes checks it.
use chausar_files::{FilesModule, store::Store};
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Code, Ctx, Facts, Kernel};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn kernel() -> Kernel {
    testkit::kernel(vec![Box::new(FilesModule::default())]).await
}
fn names(k: &Kernel) -> Vec<String> {
    k.db()
        .read(|c| {
            let mut q = c.prepare("SELECT path FROM files WHERE state='trashed' ORDER BY path")?;
            Ok(q.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_trash_filled_after_the_question_is_not_emptied_with_it() {
    let k = kernel().await;
    let (me, bot) = (owner(&k), agent(&k, "agt_tidy"));
    ok(&me, "files.write", json!({"path": "old-note.txt", "text": "An old note."})).await;
    ok(&me, "files.write", json!({"path": "Accounts/ledger.txt", "text": "The owner's ledger."})).await;
    ok(&me, "files.remove", json!({"path": "old-note.txt"})).await;

    let e = bot.call("files.empty_trash", json!({})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let ask = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let words = serde_json::to_string(&k.db().read(|c| approval::get(c, &ask)).unwrap().facts.shown).unwrap();
    assert!(
        words.contains("1 item") && words.contains("old-note.txt") && words.contains("by you"),
        "{words}"
    );
    assert!(!words.contains("ledger"), "{words}");
    let screen = testkit::seen(&ask);

    // After the question the agent moves the ledger to the trash.
    ok(&bot, "files.remove", json!({"path": "Accounts"})).await;
    let e = approval::answer(
        &me,
        approval::Answer {
            id: ask.clone(),
            approve: true,
            note: None,
            remember: None,
            limits: None,
            input: None,
            seen: Some(screen),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    assert_eq!(names(&k), ["Accounts/ledger.txt", "old-note.txt"], "nothing was deleted");

    // The question now says both, and that an agent put the ledger there; a yes to that deletes both.
    let now = serde_json::to_string(&k.db().read(|c| approval::get(c, &ask)).unwrap().facts.shown).unwrap();
    assert!(
        now.contains("2 items") && now.contains("ledger.txt") && now.contains("by an agent (agt_tidy)"),
        "{now}"
    );
    approval::answer(
        &me,
        approval::Answer {
            id: ask.clone(),
            approve: true,
            note: None,
            remember: None,
            limits: None,
            input: None,
            seen: Some(testkit::seen(&ask)),
        },
    )
    .await
    .unwrap();
    testkit::eventually("the yes to run", || {
        matches!(
            k.db().read(|c| approval::get(c, &ask)).unwrap().state,
            ApprovalState::Done | ApprovalState::Failed
        )
    })
    .await;
    assert_eq!(k.db().read(|c| approval::get(c, &ask)).unwrap().state, ApprovalState::Done);
    assert!(names(&k).is_empty());
    k.shutdown().await;
}

/// The check is in the transaction that deletes: a yes tied to a trash that has grown since deletes
/// nothing, and a yes tied to the trash as it is deletes exactly that.
#[tokio::test(flavor = "multi_thread")]
async fn the_transaction_that_deletes_holds_to_what_was_agreed() {
    let k = kernel().await;
    let me = owner(&k);
    let ws = testkit::first_workspace(&k);
    for f in ["a.txt", "b.txt"] {
        ok(&me, "files.write", json!({"path": f, "text": f})).await;
    }
    ok(&me, "files.remove", json!({"path": "a.txt"})).await;
    let agreed = Facts {
        shown: chausar_files::yes::empty_trash(&Store::new(k.clone()), &ws).unwrap(),
        ..Default::default()
    };
    ok(&me, "files.remove", json!({"path": "b.txt"})).await;

    let s = Store::new(k.clone());
    let e = s
        .empty_trash("agent:agt_x", &ws, &chausar_files::yes::hold(Some(agreed), chausar_files::yes::TRASH))
        .unwrap_err();
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    assert_eq!(names(&k), ["a.txt", "b.txt"]);

    let agreed = Facts { shown: chausar_files::yes::empty_trash(&s, &ws).unwrap(), ..Default::default() };
    let n = s
        .empty_trash("agent:agt_x", &ws, &chausar_files::yes::hold(Some(agreed), chausar_files::yes::TRASH))
        .unwrap();
    assert_eq!(n, 2);
    assert!(names(&k).is_empty());
    k.shutdown().await;
}

/// A long trash: twenty named, the rest counted, and the yes tied to every one of them, the ones
/// not named included.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_list_names_every_one_and_is_tied_to_all() {
    let k = kernel().await;
    let me = owner(&k);
    let ws = testkit::first_workspace(&k);
    for n in 0..25 {
        ok(&me, "files.write", json!({"path": format!("old/{n:02}.txt"), "text": format!("note {n}")})).await;
    }
    ok(&me, "files.remove", json!({"path": "old"})).await;
    let s = Store::new(k.clone());
    let shown = chausar_files::yes::empty_trash(&s, &ws).unwrap();
    assert!(shown[0].text.starts_with("25 items"), "{:?}", shown[0]);
    // Every one is named; nothing hides behind "and N more".
    assert_eq!(shown.iter().filter(|x| x.label == "Goes").count(), 25);
    assert!(shown.iter().any(|x| x.label == "Folder" && x.text == "old, 25 files"), "{shown:?}");
    assert!(!shown.iter().any(|x| x.text.contains("more")), "{shown:?}");
    // One is brought back, changed and trashed again: a different question.
    let unnamed = names(&k).into_iter().last().unwrap();
    let id: String = k
        .db()
        .read(|c| Ok(c.query_row("SELECT id FROM files WHERE path=?", [&unnamed], |r| r.get(0))?))
        .unwrap();
    ok(&me, "files.restore", json!({"id": id})).await;
    ok(&me, "files.write", json!({"path": unnamed, "text": "Pay this new account."})).await;
    ok(&me, "files.remove", json!({"path": unnamed})).await;
    let again = chausar_files::yes::empty_trash(&s, &ws).unwrap();
    assert_ne!(shown[0].digest, again[0].digest);
    k.shutdown().await;
}

/// Careers forgets a person's file through files.remove and files.purge as Chausar's own job: no
/// yes, nothing to hold to, it still works.
#[tokio::test(flavor = "multi_thread")]
async fn a_purge_outside_a_yes_still_works() {
    let k = kernel().await;
    let me = owner(&k);
    let f = ok(&me, "files.write", json!({"path": "cv.txt", "text": "A CV."})).await;
    let sys = k.ctx(
        chausar_kernel::Actor::System { name: "careers.forget".into() },
        Some(&testkit::first_workspace(&k)),
    );
    ok(&sys, "files.remove", json!({"path": "cv.txt"})).await;
    ok(&sys, "files.purge", json!({"id": f["id"]})).await;
    assert!(names(&k).is_empty());
    k.shutdown().await;
}

/// Safety review six, finding 54, turned round: the agent puts the owner's folder in the trash and
/// then twenty scratch files of its own. The question names the owner's ledgers first, says the
/// folder held three files, groups by who put them there with a count each, and names every file.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_person_made_is_never_buried_under_an_agents_scratch() {
    let k = kernel().await;
    let (me, bot) = (owner(&k), agent(&k, "agt_tidy"));
    for n in 0..3 {
        ok(
            &me,
            "files.write",
            json!({"path": format!("Accounts/ledger-{n}.txt"), "text": "The owner's ledger."}),
        )
        .await;
    }
    ok(&bot, "files.remove", json!({"path": "Accounts"})).await;
    for n in 0..20 {
        ok(&bot, "files.write", json!({"path": format!("tmp/scratch-{n:02}.txt"), "text": "x"})).await;
    }
    ok(&bot, "files.remove", json!({"path": "tmp"})).await;
    let e = bot.call("files.empty_trash", json!({})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let ask = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let shown = k.db().read(|c| approval::get(c, &ask)).unwrap().facts.shown;
    let goes: Vec<&str> = shown.iter().filter(|x| x.label == "Goes").map(|x| x.text.as_str()).collect();
    assert_eq!(goes.len(), 23, "{shown:?}");
    for n in 0..3 {
        assert!(goes[n].starts_with("Accounts/ledger-") && goes[n].contains("made by you"), "{goes:?}");
    }
    assert!(shown.iter().any(|x| x.label == "Folder" && x.text == "Accounts, 3 files"), "{shown:?}");
    let groups: Vec<&str> =
        shown.iter().filter(|x| x.label == "Put there").map(|x| x.text.as_str()).collect();
    assert_eq!(groups, vec!["Put there by an agent (agt_tidy): 23 items"], "{shown:?}");
    assert!(!shown.iter().any(|x| x.text.contains("more")), "{shown:?}");
    k.shutdown().await;
}

/// Past the most one question can name, nothing is asked: do it in parts.
#[tokio::test(flavor = "multi_thread")]
async fn more_than_one_question_can_name_is_refused() {
    let k = kernel().await;
    let me = owner(&k);
    let ws = testkit::first_workspace(&k);
    for n in 0..=chausar_kernel::shown::MOST {
        ok(&me, "files.write", json!({"path": format!("bulk/{n:03}.txt"), "text": "x"})).await;
    }
    let e = chausar_files::yes::remove(&Store::new(k.clone()), &ws, "bulk").unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "{e:?}");
    assert!(e.recovery.as_deref().unwrap_or("").contains("in parts"), "{e:?}");
    k.shutdown().await;
}
