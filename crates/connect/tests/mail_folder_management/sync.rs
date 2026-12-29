use super::*;

#[tokio::test]
async fn utf8_folder_workflow_keeps_the_wire_name_and_refuses_ambiguous_listings() {
    let (port, state) = imap().await;
    state.lock().unwrap().rev2 = true;
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let account = add_account(&k, "orders@example.test", port);
    let create = edit(account.clone(), json!({"kind":"create","parent":"Orders","name":"ग्राहक &- १"}));
    let review = owner.call(REVIEW, create.clone()).await.unwrap();
    let wire = "Orders/ग्राहक &- १";
    assert_eq!(review["destination"], wire);
    let created = owner.call(CHANGE, apply(create, review, "create-utf8")).await.unwrap();
    assert_eq!(created["destination"], wire);
    let catalog = owner.call(CATALOG, account.clone()).await.unwrap();
    let folder = catalog.as_array().unwrap().iter().find(|f| f["id"] == wire).unwrap();
    assert_eq!(folder["path"], json!(["Orders", "ग्राहक &- १"]));
    let mut choose = account.clone();
    choose["folder_id"] = json!(wire);
    choose["enabled"] = json!(true);
    let selected = owner.call("connections.mail_choose_folder", choose.clone()).await.unwrap();
    assert_eq!(selected[0]["path"], folder["path"]);
    assert_eq!(selected[0]["id"], wire);
    testkit::eventually("selected folder was examined by its original name", || {
        state.lock().unwrap().commands.contains(&format!("EXAMINE \"{wire}\""))
    })
    .await;
    state.lock().unwrap().extra_list = format!("* LIST (\\Drafts) \"/\" \"{wire}\"\r\n");
    assert_eq!(
        owner.call("connections.mail_choose_folder", choose).await.unwrap_err().code,
        Code::InvalidInput
    );
    let folders = owner.call("connections.mail_folders", account.clone()).await.unwrap();
    assert!(!folders.as_array().unwrap().iter().any(|f| f["id"] == wire));
    state.lock().unwrap().extra_list.clear();
    let invalid = edit(account, json!({"kind":"create","name":"नया\u{202e}txt"}));
    assert_eq!(owner.call(REVIEW, invalid).await.unwrap_err().code, Code::InvalidInput);
    k.shutdown().await;
}

pub(super) fn fetch(cmd: &str) -> String {
    let letter = "From: Pat <pat@example.test>\r\nTo: orders@example.test\r\nSubject: Quote\r\nMessage-ID: <order@example.test>\r\n\r\nPlease quote.\r\n";
    if cmd == "UID FETCH 1:1 (UID RFC822.SIZE FLAGS INTERNALDATE)" {
        let date = chrono::DateTime::from_timestamp_millis(testkit::START + 60000)
            .unwrap()
            .format("%e-%b-%Y %H:%M:%S +0000");
        format!("* 1 FETCH (UID 1 FLAGS () INTERNALDATE \"{date}\" RFC822.SIZE {})\r\n", letter.len())
    } else {
        assert!(cmd.starts_with("UID FETCH 1 (UID INTERNALDATE BODY.PEEK[]<0."));
        format!("* 1 FETCH (UID 1 BODY[]<0> {{{}}}\r\n{letter})\r\n", letter.len())
    }
}

#[tokio::test]
async fn a_backward_checkpoint_delays_sync_and_reselecting_cannot_restore_an_old_review() {
    let (port, state) = imap().await;
    state.lock().unwrap().uid_next = 1;
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let mut selection = add_account(&k, "orders@example.test", port);
    selection["folder_id"] = json!("Orders");
    selection["enabled"] = json!(true);
    let choose = "connections.mail_choose_folder";
    let cursor = |last: i64, delayed: bool| {
        owner
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM mail_folder_sync WHERE folder_id='Orders'
           AND json_extract(cursor,'$.last')=? AND delayed=?)",
                    chausar_kernel::rusqlite::params![last, delayed],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
    };
    owner.call(choose, selection.clone()).await.unwrap();
    testkit::eventually("folder baseline", || cursor(0, false)).await;
    state.lock().unwrap().uid_next = 2;
    k.clock().advance(61000);
    testkit::eventually("new order arrived", || cursor(1, false)).await;
    let threads = owner.call("inbox.threads", json!({"channel":"mail"})).await.unwrap();
    let thread = &threads[0]["id"];
    let reply = json!({"thread_id":thread,"text":"Order quote","key":"order"});
    owner.call("inbox.draft", reply).await.unwrap();
    state.lock().unwrap().uid_next = 1;
    k.clock().advance(61000);
    testkit::eventually("no progress on backward UIDNEXT", || cursor(1, true)).await;
    selection["enabled"] = json!(false);
    owner.call(choose, selection.clone()).await.unwrap();
    state.lock().unwrap().uid_next = 2;
    selection["enabled"] = json!(true);
    owner.call(choose, selection).await.unwrap();
    testkit::eventually("same name, new selection", || cursor(1, false)).await;
    let stale = json!({"thread_id":thread,"text":"Use the earlier order","key":"retry"});
    assert_eq!(owner.call("inbox.draft", stale).await.unwrap_err().code, Code::Conflict);
    k.shutdown().await;
}

#[tokio::test]
async fn selecting_after_inbox_started_and_resuming_an_older_job_keep_both_checks_running() {
    let (port, state) = imap().await;
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let mut selection = add_account(&k, "orders@example.test", port);
    let id = selection["connection_id"].as_str().unwrap().to_owned();
    let resume = || {
        owner
            .write(|tx| {
                let row = connection::get(tx, owner.workspace()?, &id)?;
                chausar_connect::poll::enqueue(tx, &row)
            })
            .unwrap()
    };
    resume();
    testkit::eventually("Inbox baseline", || {
        owner.read(|db| Ok(connection::cursor(db, &id)?.is_some())).unwrap()
    })
    .await;
    k.clock().advance(1000);
    selection["folder_id"] = json!("Orders");
    selection["enabled"] = json!(true);
    owner.call("connections.mail_choose_folder", selection).await.unwrap();
    let checks =
        || state.lock().unwrap().commands.iter().filter(|c| c.as_str() == "EXAMINE \"Orders\"").count();
    testkit::eventually("folder checked while Inbox sleeps", || {
        owner.read(|db| Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM mail_folder_sync WHERE folder_id='Orders' AND checked_at IS NOT NULL)",
            [], |r| r.get::<_, bool>(0),
        )?)).unwrap()
    }).await;
    assert_eq!(checks(), 1);
    owner
        .write(|tx| {
            tx.execute("UPDATE jobs SET lane=? WHERE kind='connect.imap_folder'", [format!("poll:{id}")])?;
            Ok(())
        })
        .unwrap();
    resume();
    k.clock().advance(61000);
    testkit::eventually("old job moved to its own lane", || checks() == 2).await;
    k.shutdown().await;
}
