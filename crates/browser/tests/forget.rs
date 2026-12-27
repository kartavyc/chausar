//! Forgetting a person clears the browser's records of them and lists the owner's files instead.

use chausar_kernel::{Forget, testkit};
use rusqlite::params;
use serde_json::json;

#[tokio::test]
async fn forgetting_clears_tabs_history_steps_notes_and_downloads() {
    let k = testkit::kernel(vec![
        Box::new(chausar_files::FilesModule::default()),
        Box::new(chausar_browser::BrowserModule),
        Box::new(chausar_computer::ComputerModule),
    ])
    .await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let file =
        owner.call("files.write", json!({"path": "Downloads/invoice.pdf", "text": "x"})).await.unwrap();
    let file_id = file["id"].as_str().unwrap().to_string();
    let url = "https://crm.example/people/asha-rao?email=asha@example.in";
    k.db()
        .write(|tx| {
            tx.execute("INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,reason,created_at,updated_at) VALUES('tab_1',?1,'bprof_1',?2,'Asha Rao | CRM','asked','Sign in to see Asha Rao',0,0)", params![ws, url])?;
            tx.execute("INSERT INTO browser_history(tab_id,workspace_id,url,title,at) VALUES('tab_1',?1,?2,'Asha Rao | CRM',0)", params![ws, url])?;
            tx.execute("INSERT INTO browser_steps(tab_id,workspace_id,action,url,actor,at) VALUES('tab_1',?1,?2,?3,'agent',0)", params![ws, json!({"op": "browser.type", "input": {"text": "Asha Rao"}}).to_string(), url])?;
            tx.execute("INSERT INTO browser_annotations(id,tab_id,workspace_id,note,url,image_file,by,created_at) VALUES('ann_1','tab_1',?1,'Asha Rao owes us',?2,?3,'owner',0)", params![ws, url, file_id])?;
            tx.execute("INSERT INTO browser_downloads(id,tab_id,workspace_id,url,name,file_id,state,created_at,updated_at) VALUES('dl_1','tab_1',?1,?2,'invoice.pdf',?3,'saved',0,0)", params![ws, url, file_id])?;
            tx.execute("INSERT INTO computer_actions(workspace_id,actor,app,action,outcome,at) VALUES(?1,'agent:a','Notes',?2,'done',0)", params![ws, json!({"do": "type", "label": "Send to Asha Rao"}).to_string()])?;
            Ok(())
        })
        .unwrap();

    let f = Forget {
        workspace_id: ws.clone(),
        record_id: "obj_asha".into(),
        addresses: vec!["asha@example.in".into()],
        names: vec!["Asha Rao".into(), "asha-rao".into()],
        ..Default::default()
    };
    let out = k.forget("owner", &f).unwrap();
    let kept: Vec<&str> = out.kept.iter().map(|x| x.what.as_str()).collect();
    assert!(kept.iter().any(|w| w.contains("Downloads/invoice.pdf")), "{kept:?}");
    assert!(kept.iter().any(|w| w.contains("Chrome") || w.contains("browser's own history")), "{kept:?}");

    let left: String = k
        .db()
        .read(|c| {
            let mut all = String::new();
            for sql in [
                "SELECT group_concat(url || title || coalesce(reason,'')) FROM browser_tabs",
                "SELECT group_concat(url || title) FROM browser_history",
                "SELECT group_concat(action || url) FROM browser_steps",
                "SELECT group_concat(note || url) FROM browser_annotations",
                "SELECT group_concat(url || name) FROM browser_downloads",
                "SELECT group_concat(action) FROM computer_actions",
            ] {
                all.push_str(&c.query_row(sql, [], |r| r.get::<_, Option<String>>(0))?.unwrap_or_default());
            }
            Ok(all)
        })
        .unwrap();
    assert!(!left.to_lowercase().contains("asha"), "{left}");
    assert!(left.contains("[forgotten]"));
}
