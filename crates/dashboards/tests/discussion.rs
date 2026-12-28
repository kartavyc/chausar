//! A comment belongs to the card and version that was read. Only its author or the owner closes it,
//! and a draft made from it stays the owner's alone until a separate step publishes it.
use chausar_business::Business;
use chausar_dashboards::Dashboards;
use chausar_kernel::testkit::{self, agent, first_workspace, owner};
use chausar_kernel::{Actor, Code, Ctx, Kernel, Role};
use chausar_server::ServerModule;
use rusqlite::params;
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn refused(c: &Ctx, op: &str, input: Value) -> Code {
    match c.call(op, input).await {
        Ok(v) => panic!("{op} was allowed: {v}"),
        Err(e) => e.code,
    }
}

/// A paired teammate in the first workspace.
fn mate(k: &Kernel, id: &str, role: Role) -> Ctx {
    let ws = first_workspace(k);
    let name = if role == Role::Viewer { "viewer" } else { "member" };
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?1,?3,?4)",
                params![id, name, tx.now, json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    k.ctx(Actor::Person { device_id: id.into(), role }, Some(&ws)).with_device(Some(id), true)
}

async fn start() -> (Kernel, Ctx, Value) {
    let k = testkit::kernel(vec![Box::new(Dashboards), Box::new(ServerModule::default())]).await;
    let me = owner(&k);
    let board = ok(
        &me,
        "dashboards.save",
        json!({"title": "Bakery week", "pages": [{"id": "plan", "title": "Plan", "widgets": [
            {"id": "oven", "kind": "text", "title": "Oven", "options": {"text": "Heat at six"}, "layout": {"x": 0, "y": 0, "w": 6, "h": 3}},
            {"id": "shop", "kind": "text", "title": "Shop", "options": {"text": "Open at nine"}, "layout": {"x": 6, "y": 0, "w": 6, "h": 3}}
        ]}]}),
    )
    .await;
    (k, me, board)
}
/// Save the dashboard with one value changed, as an ordinary edit.
async fn edit(c: &Ctx, id: &Value, at: &str, to: Value) -> Value {
    let mut now = ok(c, "dashboards.get", json!({"id": id})).await;
    *now.pointer_mut(at).unwrap() = to;
    let input = json!({"id": id, "version": now["version"], "title": now["title"], "pages": now["pages"]});
    ok(c, "dashboards.save", input).await
}
async fn say(c: &Ctx, board: &Value, widget: Value, text: &str) -> Value {
    let input = json!({"id": board["id"], "widget": widget, "text": text, "version": board["version"]});
    ok(c, "dashboards.comment", input).await
}
async fn comment(c: &Ctx, board: &Value, id: &Value) -> Value {
    let all = ok(c, "dashboards.comments", json!({"id": board["id"]})).await;
    all.as_array().unwrap().iter().find(|x| x["id"] == *id).unwrap().clone()
}
fn close(board: &Value, comment: &Value, resolved: bool) -> Value {
    json!({"id": board["id"], "comment": comment["id"], "stamp": comment["stamp"], "resolved": resolved, "draft": comment["draft"]})
}
fn draft(board: &Value, comment: &Value, text: &str) -> Value {
    let mut pages = board["pages"].clone();
    pages[0]["widgets"][0]["options"]["text"] = json!(text);
    json!({"id": board["id"], "comment": comment["id"], "stamp": comment["stamp"], "version": board["version"], "pages": pages})
}
fn at(board: &Value, revision: &Value) -> Value {
    json!({"id": board["id"], "revision": revision["id"]})
}

#[tokio::test]
async fn a_comment_names_the_card_and_version_that_was_read() {
    let (_k, me, board) = start().await;
    let on_oven = say(&me, &board, json!("oven"), "Too early?").await;
    let on_all = say(&me, &board, Value::Null, "Print this").await;
    assert_eq!(
        (&on_oven["version"], &on_oven["section"], &on_oven["current"], &on_oven["state"]),
        (&json!(1), &json!("Oven"), &json!(true), &json!("open"))
    );
    assert!(on_all.get("section").is_none());
    let stray = json!({"id": board["id"], "widget": "van", "text": "Hello"});
    assert_eq!(refused(&me, "dashboards.comment", stray).await, Code::InvalidInput);

    // Moving the card, or changing another one, leaves what was said standing.
    edit(&me, &board["id"], "/pages/0/widgets/0/layout/h", json!(4)).await;
    edit(&me, &board["id"], "/pages/0/widgets/1/title", json!("Counter")).await;
    assert_eq!(comment(&me, &board, &on_oven["id"]).await["current"], true);
    assert_eq!(comment(&me, &board, &on_all["id"]).await["current"], false);

    // The card itself changed: the comment keeps the name it was read under.
    edit(&me, &board["id"], "/pages/0/widgets/0/title", json!("Ovens")).await;
    let later = comment(&me, &board, &on_oven["id"]).await;
    assert_eq!((&later["section"], &later["current"]), (&json!("Oven"), &json!(false)));

    let late = json!({"id": board["id"], "widget": "oven", "text": "And now?", "version": 1});
    let e = me.call("dashboards.comment", late).await.unwrap_err();
    assert_eq!((e.code, e.data.unwrap()["version"].clone()), (Code::Conflict, json!(4)));
}

#[tokio::test]
async fn only_the_author_or_the_owner_resolves_and_reopens() {
    let (k, me, board) = start().await;
    let (asha, ravi) = (mate(&k, "asha", Role::Member), mate(&k, "ravi", Role::Member));
    let (guest, bot) = (mate(&k, "guest", Role::Viewer), agent(&k, "agt_1"));
    let hers = say(&asha, &board, json!("shop"), "Open earlier").await;
    assert_eq!(hers["may_resolve"], true);
    assert_eq!(comment(&ravi, &board, &hers["id"]).await["may_resolve"], false);
    for other in [&ravi, &guest, &bot] {
        assert_eq!(
            refused(other, "dashboards.comment_resolve", close(&board, &hers, true)).await,
            Code::Denied
        );
    }

    let done = ok(&asha, "dashboards.comment_resolve", close(&board, &hers, true)).await;
    assert_eq!((&done["state"], &done["resolved_by"]), (&json!("resolved"), &json!("person:asha")));
    // The same request again changes nothing, even with the old stamp.
    assert_eq!(ok(&asha, "dashboards.comment_resolve", close(&board, &hers, true)).await, done);
    let open = ok(&me, "dashboards.comment_resolve", close(&board, &done, false)).await;
    assert_eq!((&open["state"], &open["stamp"]), (&json!("open"), &json!(2)));
    assert!(open.get("resolved_by").is_none());
    // Somebody who last saw it before it was closed and opened again has to look first.
    assert_eq!(
        refused(&asha, "dashboards.comment_resolve", close(&board, &hers, true)).await,
        Code::Conflict
    );

    // An agent's comment is the owner's to close, and a comment is not reached through another board.
    let its = say(&bot, &board, Value::Null, "Add a chart?").await;
    assert_eq!(refused(&bot, "dashboards.comment_resolve", close(&board, &its, true)).await, Code::Denied);
    ok(&me, "dashboards.comment_resolve", close(&board, &its, true)).await;
    let input =
        json!({"title": "Other", "pages": [{"title": "P", "widgets": [{"kind": "text", "title": "T"}]}]});
    let other = ok(&me, "dashboards.save", input).await;
    assert_eq!(refused(&me, "dashboards.comment_resolve", close(&other, &open, true)).await, Code::NotFound);

    // A device that was taken away can no longer close its own comment.
    k.db().write(|tx| Ok(tx.execute("UPDATE devices SET revoked_at=1 WHERE id='asha'", [])?)).unwrap();
    assert!(asha.call("dashboards.comment_resolve", close(&board, &open, true)).await.is_err());
    assert_eq!(comment(&me, &board, &open["id"]).await["state"], "open");
}

#[tokio::test]
async fn a_draft_is_the_owners_alone_until_it_is_published() {
    let (k, me, board) = start().await;
    let (asha, bot) = (mate(&k, "asha", Role::Member), agent(&k, "agt_1"));
    let hers = say(&asha, &board, json!("oven"), "Say seven").await;
    let link = ok(&me, "dashboards.publish_preview", json!({"id": board["id"]})).await;
    ok(&me, "dashboards.publish", json!({"id": board["id"], "content": link["content"]})).await;
    let shared = || -> (String, i64) {
        k.db()
            .read(|c| {
                Ok(c.query_row("SELECT max(html), count(*) FROM dashboard_shares", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?)
            })
            .unwrap()
    };
    let public = shared();

    for other in [&asha, &bot] {
        let input = draft(&board, &hers, "Heat at seven");
        assert_eq!(refused(other, "dashboards.revision_draft", input).await, Code::Denied);
    }
    let made = ok(&me, "dashboards.revision_draft", draft(&board, &hers, "Heat at seven")).await;
    assert_eq!(made["current"], true);
    assert_eq!(
        made["changes"],
        json!([{"widget_id": "oven", "card": "Oven", "field": "note", "before": "Heat at six", "after": "Heat at seven"}])
    );

    // Nothing moved, and nobody else can read the draft, act on it or tell that it is there.
    assert_eq!(ok(&me, "dashboards.get", json!({"id": board["id"]})).await["version"], 1);
    assert_eq!(comment(&me, &board, &hers["id"]).await["draft"], made["id"]);
    for other in [&asha, &bot] {
        assert!(comment(other, &board, &hers["id"]).await.get("draft").is_none());
        for op in ["dashboards.revision", "dashboards.revision_publish", "dashboards.revision_discard"] {
            assert_eq!(refused(other, op, at(&board, &made)).await, Code::Denied, "{op}");
        }
    }
    let heard: i64 = k
        .db()
        .read(|c| {
            let id = made["id"].as_str().unwrap();
            Ok(c.query_row(
                "SELECT count(*) FROM events WHERE entity_id=?1 OR instr(data, ?1) > 0",
                [id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(heard, 0, "no event tells the workspace of a waiting draft");

    let saved = ok(&me, "dashboards.revision_publish", at(&board, &made)).await;
    assert_eq!(saved["version"], 2);
    assert_eq!(saved["pages"][0]["widgets"][0]["options"]["text"], "Heat at seven");
    assert_eq!(saved["pages"][0]["widgets"][1], board["pages"][0]["widgets"][1]);
    let after = comment(&asha, &board, &hers["id"]).await;
    assert_eq!((&after["state"], &after["published_version"]), (&json!("resolved"), &json!(2)));
    // A lost answer: asking again makes no second version. The public page is another matter.
    assert_eq!(ok(&me, "dashboards.revision_publish", at(&board, &made)).await["version"], 2);
    assert_eq!(refused(&me, "dashboards.revision_discard", at(&board, &made)).await, Code::NotAllowedNow);
    assert_eq!(shared(), public);
}

#[tokio::test]
async fn a_draft_fails_closed_when_anything_it_rests_on_moved() {
    let (_k, me, board) = start().await;
    let said = say(&me, &board, json!("oven"), "Say seven").await;

    // The dashboard moved on after the draft: it cannot be published over the newer version.
    let made = ok(&me, "dashboards.revision_draft", draft(&board, &said, "Heat at seven")).await;
    let newer = edit(&me, &board["id"], "/pages/0/widgets/1/title", json!("Counter")).await;
    assert_eq!(ok(&me, "dashboards.revision", at(&board, &made)).await["current"], false);
    assert_eq!(refused(&me, "dashboards.revision_publish", at(&board, &made)).await, Code::Conflict);
    assert_eq!(refused(&me, "dashboards.revision_draft", draft(&board, &said, "Late")).await, Code::Conflict);

    // The card is as it was, so a new draft from the newest version takes the place of the old one.
    let second = ok(&me, "dashboards.revision_draft", draft(&newer, &said, "Heat at eight")).await;
    assert_eq!(refused(&me, "dashboards.revision_publish", at(&board, &made)).await, Code::NotAllowedNow);
    assert_eq!(comment(&me, &board, &said["id"]).await["draft"], second["id"]);

    // Resolving on a screen that did not show the draft is refused. Otherwise it puts it aside.
    assert_eq!(refused(&me, "dashboards.comment_resolve", close(&board, &said, true)).await, Code::Conflict);
    let seen = comment(&me, &board, &said["id"]).await;
    let done = ok(&me, "dashboards.comment_resolve", close(&board, &seen, true)).await;
    assert_eq!(
        refused(&me, "dashboards.revision_draft", draft(&newer, &done, "No")).await,
        Code::NotAllowedNow
    );
    let open = ok(&me, "dashboards.comment_resolve", close(&board, &done, false)).await;
    assert!(open.get("draft").is_none());
    assert_eq!(refused(&me, "dashboards.revision_publish", at(&board, &second)).await, Code::NotAllowedNow);
    assert_eq!(refused(&me, "dashboards.revision_draft", draft(&newer, &said, "No")).await, Code::Conflict);

    // The card it speaks of changed.
    let changed = edit(&me, &board["id"], "/pages/0/widgets/0/title", json!("Ovens")).await;
    assert_eq!(refused(&me, "dashboards.revision_draft", draft(&changed, &open, "No")).await, Code::Conflict);
    assert_eq!(ok(&me, "dashboards.get", json!({"id": board["id"]})).await["version"], 3);
}

#[tokio::test]
async fn a_draft_holds_only_changes_the_owner_is_shown() {
    let (_k, me, board) = start().await;
    let said = say(&me, &board, json!("oven"), "Tidy up").await;
    let with = |at: &str, to: Value| {
        let mut input = draft(&board, &said, "Heat at seven");
        *input.pointer_mut(at).unwrap() = to;
        input
    };
    for (at, to) in [
        ("/pages/0/title", json!("Renamed page")),
        ("/pages/0/widgets/0/query", json!({"type": "customer"})),
        ("/pages/0/widgets/0/options", json!({"text": "Heat at seven", "hint": "hidden"})),
        ("/pages/0/widgets/0/id", json!("other")),
        ("/pages/0/widgets/0/kind", json!("bar")),
        ("/pages/0/widgets/1", json!({"id": "x", "kind": "text", "title": "Shop"})),
        ("/pages/0/widgets", json!([board["pages"][0]["widgets"][0]])),
        ("/pages", json!([board["pages"][0], board["pages"][0]])),
    ] {
        assert_eq!(refused(&me, "dashboards.revision_draft", with(at, to)).await, Code::InvalidInput, "{at}");
    }
    assert_eq!(
        refused(&me, "dashboards.revision_draft", draft(&board, &said, "Heat at six")).await,
        Code::InvalidInput,
        "a draft that changes nothing"
    );

    let mut input = with("/pages/0/widgets/0/title", json!("Ovens"));
    let layout = json!({"x": 0, "y": 3, "w": 12, "h": 2});
    let note = json!({"id": "next", "kind": "text", "title": "Next steps", "options": {"text": "Order flour"}, "layout": layout});
    input["pages"][0]["widgets"].as_array_mut().unwrap().push(note);
    let made = ok(&me, "dashboards.revision_draft", input).await;
    let fields: Vec<&str> =
        made["changes"].as_array().unwrap().iter().map(|c| c["field"].as_str().unwrap()).collect();
    assert_eq!(fields, ["title", "note", "add_note"]);
    ok(&me, "dashboards.revision_discard", at(&board, &made)).await;
    ok(&me, "dashboards.revision_discard", at(&board, &made)).await;
    let open = comment(&me, &board, &said["id"]).await;
    assert!(open["state"] == "open" && open.get("draft").is_none());
}

#[tokio::test]
async fn an_older_comment_can_be_closed_but_not_drafted_from() {
    let (k, me, board) = start().await;
    let ws = first_workspace(&k);
    // As the first layout wrote them: no version was kept.
    k.db()
        .write(|tx| {
            Ok(tx.execute(
                "INSERT INTO dashboard_comments(id, dashboard_id, workspace_id, widget_id, text, actor, at)
                 VALUES('cmt_old', ?, ?, 'oven', 'From before', 'owner', 1)",
                params![board["id"].as_str().unwrap(), ws],
            )?)
        })
        .unwrap();
    let old = comment(&me, &board, &json!("cmt_old")).await;
    assert!(old.get("version").is_none() && old["current"] == false && old["state"] == "open");
    assert_eq!(
        refused(&me, "dashboards.revision_draft", draft(&board, &old, "Heat at seven")).await,
        Code::Conflict
    );
    assert_eq!(ok(&me, "dashboards.comment_resolve", close(&board, &old, true)).await["state"], "resolved");
}

#[tokio::test]
async fn forgetting_a_person_reaches_a_waiting_draft() {
    const EMAIL: &str = "imaginary.baker@discussion.example";
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let me = owner(&k);
    let fields = json!({"name": "Imaginary Baker", "email": EMAIL});
    ok(&me, "objects.create", json!({"type": "customer", "fields": fields})).await;
    let input = json!({"title": "Calls", "pages": [{"title": "P", "widgets": [
        {"id": "note", "kind": "text", "title": "Who", "options": {"text": "Nobody yet"}}]}]});
    let board = ok(&me, "dashboards.save", input).await;
    let said = say(&me, &board, json!("note"), "Add the address").await;
    ok(&me, "dashboards.revision_draft", draft(&board, &said, &format!("Write to {EMAIL}"))).await;
    let kept = || -> i64 {
        k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM dashboard_revisions WHERE instr(doc, ?) > 0",
                    [EMAIL],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    };
    assert_eq!(kept(), 1);
    ok(&me, "privacy.forget", json!({"subject": EMAIL})).await;
    assert_eq!(kept(), 0);
}

#[tokio::test]
async fn the_two_lifecycles_are_sound() {
    let k = testkit::kernel(vec![Box::new(Dashboards)]).await;
    let all = k.machines();
    for name in ["dashboard comment", "dashboard draft"] {
        let machine =
            all.iter().find(|m| m.name == name).unwrap_or_else(|| panic!("{name} is not registered"));
        assert_eq!(machine.audit(), Vec::<String>::new());
    }
}
