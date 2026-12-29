//! IMAP on loopback, with real folder selection, checkpoints and workflow delivery.

use chausar_connect::{Connect, connection};
use chausar_kernel::{Actor, Code, Ctx, Kernel, Module, Role, Secret, testkit};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

#[path = "imap_folders/filing.rs"]
mod filing;

const LIST: &str = "connections.mail_folders";
const STATUS: &str = "connections.mail_folder_status";
const CHOOSE: &str = "connections.mail_choose_folder";
const QUOTES: &str = "Clients/Quotes";
const OTHER: &str = "Archive";
const INBOX: &str = "INBOX";

#[derive(Clone)]
struct Letter {
    mime: String,
    at: i64,
    flags: &'static str,
}

impl Letter {
    fn new(id: &str, at: i64, headers: &str) -> Self {
        Self {
            mime: format!(
                "From: Pat <pat@shop.test>\r\nTo: desk@shop.test\r\nSubject: Quote\r\nMessage-ID: <{id}@shop.test>\r\n\
                 Date: Mon, 5 Jan 2026 04:30:00 +0000\r\n{headers}\
                 Content-Type: multipart/mixed; boundary=parts\r\n\r\n\
                 --parts\r\nContent-Type: text/plain\r\n\r\nThe price is five.\r\n\
                 --parts\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=quote.pdf\r\n\r\n\
                 Synthetic attachment\r\n--parts--\r\n"
            ),
            at,
            flags: "",
        }
    }

    fn internal_date(&self) -> String {
        chrono::DateTime::from_timestamp_millis(self.at)
            .unwrap()
            .format("%e-%b-%Y %H:%M:%S +0000")
            .to_string()
    }
}

struct Folder {
    validity: u32,
    messages: Vec<Letter>,
}

#[derive(Default)]
struct Mailbox {
    filing: filing::Moves,
    folders: Mutex<BTreeMap<&'static str, Folder>>,
    requests: Mutex<Vec<String>>,
}

impl Mailbox {
    fn stage(&self, folder: &str, letters: impl IntoIterator<Item = Letter>) {
        self.folders.lock().unwrap().get_mut(folder).unwrap().messages.extend(letters);
    }

    fn examine(&self, folder: &str) -> String {
        let all = self.folders.lock().unwrap();
        let folder = &all[folder];
        format!(
            "* OK [UIDVALIDITY {}] fixture\r\n* OK [UIDNEXT {}] fixture\r\n",
            folder.validity,
            folder.messages.len() + 1
        )
    }

    fn fetch(&self, folder: &str, args: &str) -> String {
        let (uids, fields) = args.split_once(' ').unwrap();
        let uids: Vec<usize> = if let Some((first, last)) = uids.split_once(':') {
            (first.parse().unwrap()..=last.parse().unwrap()).collect()
        } else {
            uids.split(',').map(|uid| uid.parse().unwrap()).collect()
        };
        let all = self.folders.lock().unwrap();
        let mut response = String::new();
        for uid in uids {
            let Some(letter) = all[folder].messages.get(uid - 1) else { continue };
            if self.filing.moved(folder, uid) {
                continue;
            }
            let date = letter.internal_date();
            let bytes = letter.mime.len();
            match fields {
                "(UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])" => {
                    let mid = letter.mime.lines().find(|l| l.starts_with("Message-ID:")).unwrap();
                    let header = format!("{mid}\r\n\r\n");
                    response.push_str(&format!(
                        "* {uid} FETCH (UID {uid} FLAGS () BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n{header})\r\n",
                        header.len()
                    ));
                }
                "(UID RFC822.SIZE)" => {
                    response.push_str(&format!("* {uid} FETCH (UID {uid} RFC822.SIZE {bytes})\r\n"))
                }
                "(UID RFC822.SIZE FLAGS INTERNALDATE)" => response.push_str(&format!(
                    "* {uid} FETCH (UID {uid} FLAGS ({}) INTERNALDATE \"{date}\" RFC822.SIZE {bytes})\r\n",
                    letter.flags,
                )),
                _ if fields.starts_with("(UID INTERNALDATE BODY.PEEK[]<0.") => response.push_str(&format!(
                    "* {uid} FETCH (UID {uid} INTERNALDATE \"{date}\" BODY[]<0> {{{bytes}}}\r\n{})\r\n",
                    letter.mime,
                )),
                _ => panic!("unexpected IMAP FETCH {fields}"),
            }
        }
        response
    }
}

async fn imap() -> (u16, Arc<Mailbox>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mailbox = Arc::new(Mailbox::default());
    for folder in [INBOX, QUOTES, OTHER] {
        mailbox.folders.lock().unwrap().insert(folder, Folder { validity: 7, messages: vec![] });
    }
    let shared = mailbox.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let mailbox = shared.clone();
            tokio::spawn(async move {
                let (read, mut write) = socket.into_split();
                let mut lines = BufReader::new(read).lines();
                write.write_all(b"* OK synthetic IMAP\r\n").await.unwrap();
                let mut folder = String::new();
                while let Ok(Some(line)) = lines.next_line().await {
                    let (tag, cmd) = line.split_once(' ').unwrap();
                    // Never keep the credentials in the protocol transcript.
                    if cmd.contains("HEADER.FIELDS") {
                        mailbox.filing.before_move().await;
                    }
                    let answer = match cmd {
                        "CAPABILITY" => "* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n".into(),
                        "SELECT INBOX" => {
                            folder = INBOX.into();
                            mailbox.examine(INBOX)
                        }
                        _ if cmd.starts_with("LIST ") && !cmd.contains('*') => mailbox.list_destination(cmd),
                        _ if cmd.starts_with("UID MOVE ") => {
                            assert_eq!(folder, INBOX);
                            let Some(answer) = mailbox.move_once(cmd) else { break };
                            answer
                        }
                        _ if cmd.starts_with("UID SEARCH UID ") => mailbox.filing.search(cmd),
                        "LOGIN \"desk@shop.test\" \"synthetic-imap\"" | "LOGOUT" => String::new(),
                        "LIST \"\" \"*\"" => concat!(
                            "* LIST (\\Inbox) \"/\" INBOX\r\n",
                            "* LIST (\\NoSelect) \"/\" Clients\r\n",
                            "* LIST () \"/\" {14}\r\nClients/Quotes\r\n",
                            "* LIST (\\Archive) \"/\" Archive\r\n",
                            "* LIST (\\Sent) \"/\" \"Sent Mail\"\r\n",
                            "* LIST (\\Drafts) \"/\" \"My Drafts\"\r\n",
                            "* LIST () \"/\" Unselected\r\n",
                        )
                        .to_owned(),
                        _ if cmd.starts_with("EXAMINE ") => {
                            folder = cmd.trim_start_matches("EXAMINE ").trim_matches('"').into();
                            mailbox.examine(&folder)
                        }
                        _ if cmd.starts_with("UID FETCH ") => mailbox.fetch(&folder, &cmd[10..]),
                        _ => panic!("unexpected IMAP command"),
                    };
                    if !cmd.starts_with("LOGIN ") {
                        mailbox.requests.lock().unwrap().push(cmd.into());
                    }
                    write.write_all(format!("{answer}{tag} OK fixture\r\n").as_bytes()).await.unwrap();
                    if cmd == "LOGOUT" {
                        break;
                    }
                }
            });
        }
    });
    (port, mailbox)
}

fn modules() -> Vec<Box<dyn Module>> {
    vec![Box::new(chausar_server::ServerModule::default()), Box::new(Connect::default()), Box::new(Workflows)]
}

fn count(ctx: &Ctx, sql: &str) -> i64 {
    ctx.read(|db| Ok(db.query_row(sql, [], |r| r.get(0))?)).unwrap()
}

fn account() -> Value {
    json!({"connection_id":"con_imap","account_id":"desk@shop.test"})
}

fn choose(folder: &str) -> Value {
    json!({"connection_id":"con_imap","account_id":"desk@shop.test","folder_id":folder,"enabled":true})
}

async fn fixture() -> (Kernel, Arc<Mailbox>) {
    let (port, mailbox) = imap().await;
    let k = testkit::kernel(modules()).await;
    let ctx = testkit::owner(&k);
    let ws = ctx.workspace().unwrap();
    ctx.write(|tx| {
        tx.execute(
            "INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,account,created_at,updated_at)
             VALUES('con_imap',?,'mail','Quotes','password','ready','[]',?,?,0,0)",
            [ws, &json!({"address":"desk@shop.test","imap_host":"127.0.0.1","imap_port":port,
                "smtp_host":"127.0.0.1","plain":true,"poll_seconds":5}).to_string(),
                &json!({"id":"desk@shop.test","name":"Desk","email":"desk@shop.test"}).to_string()],
        )?;
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES('dev_mail_test','Phone','member','hash',0,?)",
            [json!([ws]).to_string()],
        )?;
        k.vault().put(tx, &connection::secret_name("con_imap", "password"), &Secret::new("synthetic-imap"))?;
        Ok(())
    }).unwrap();
    (k, mailbox)
}

async fn publish(ctx: &Ctx, folder: &str, owner: Value) {
    let saved = ctx.call("workflows.save", json!({"title":"Sort quotes","definition":{
        "nodes":[
            {"id":"start","kind":"trigger","config":{"on":"message","channel":"any_email",
                "mailbox":owner,"folder_id":folder,"sender":"@shop.test","subject":"Quote","has_files":true}},
            {"id":"finish","kind":"end","config":{"result":"{{ trigger.text }}"}}
        ],
        "edges":[{"from":"start","to":"finish"}]
    }})).await.unwrap();
    ctx.call("workflows.publish", json!({"id":saved["id"],"hash":saved["hash"]})).await.unwrap();
}

async fn checkpoint(ctx: &Ctx, folder: &str, validity: u32, last: u32) {
    testkit::eventually("the selected IMAP folder checkpoint", || {
        ctx.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM mail_folder_sync WHERE folder_id=?1 AND delayed=0
             AND json_extract(cursor,'$.validity')=?2 AND json_extract(cursor,'$.last')=?3)",
                chausar_kernel::rusqlite::params![folder, validity, last],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn selects_real_imap_folders_and_runs_only_for_new_mail_from_the_bound_folder() {
    let (k, mailbox) = fixture().await;
    let ctx = testkit::owner(&k);
    let ws = ctx.workspace().unwrap();
    let member = k.ctx(Actor::Person { device_id: "dev_mail_test".into(), role: Role::Member }, Some(ws));
    assert_eq!(member.call(CHOOSE, choose(QUOTES)).await.unwrap_err().code, Code::Denied);
    let mut wrong = choose(QUOTES);
    wrong["account_id"] = json!("someone-else@shop.test");
    assert_eq!(ctx.call(CHOOSE, wrong).await.unwrap_err().code, Code::Conflict);
    assert!(mailbox.requests.lock().unwrap().is_empty());

    let choices = ctx.call(LIST, account()).await.unwrap();
    assert_eq!(
        choices,
        json!([
            {"id":OTHER,"name":OTHER,"path":[OTHER]},
            {"id":QUOTES,"name":"Quotes","path":["Clients","Quotes"]},
            {"id":"Unselected","name":"Unselected","path":["Unselected"]},
        ])
    );
    for rejected in ["Clients", "Sent Mail", "My Drafts", "INBOX", "Unknown"] {
        assert_eq!(ctx.call(CHOOSE, choose(rejected)).await.unwrap_err().code, Code::InvalidInput);
    }
    for folder in [QUOTES, INBOX] {
        publish(&ctx, folder, account()).await;
    }
    let mut replaced = account();
    replaced["account_id"] = json!("other@shop.test");
    publish(&ctx, QUOTES, replaced).await;

    let now = k.now();
    let historical = Letter::new("historical", now - 120_000, "");
    mailbox.stage(QUOTES, [historical]);
    ctx.call(CHOOSE, choose(QUOTES)).await.unwrap();
    ctx.call(CHOOSE, choose(OTHER)).await.unwrap();
    checkpoint(&ctx, QUOTES, 7, 1).await;
    checkpoint(&ctx, OTHER, 7, 0).await;
    ctx.write(|tx| chausar_connect::poll::enqueue(tx, &connection::get(tx, ws, "con_imap")?)).unwrap();
    testkit::eventually("Inbox checkpoint remains separate", || {
        ctx.read(|db| Ok(connection::cursor(db, "con_imap")?.is_some_and(|v| v["last"] == 0))).unwrap()
    })
    .await;
    assert_eq!(count(&ctx, "SELECT count(*) FROM inbox_messages"), 0);

    let quotes = Letter::new("quote", now + 1000, "");
    let inbox = Letter::new("inbox", now + 1000, "");
    let mut draft = Letter::new("draft", now + 1000, "");
    draft.flags = "\\Draft";
    mailbox.stage(
        QUOTES,
        [
            quotes.clone(),
            Letter::new("automatic", now + 1000, "Auto-Submitted: no\r\nAuto-Submitted: auto-replied\r\n"),
            Letter::new("moved-old", now - 240_000, ""),
            draft,
        ],
    );
    mailbox.stage(INBOX, [inbox.clone()]);
    mailbox.stage(OTHER, [Letter::new("archive", now + 1000, "")]);
    k.clock().advance(5_000);
    checkpoint(&ctx, QUOTES, 7, 5).await;
    checkpoint(&ctx, OTHER, 7, 1).await;
    testkit::eventually("the folder and existing Inbox routes each run once", || {
        count(&ctx, "SELECT count(*) FROM workflow_runs WHERE state='done'") == 2
    })
    .await;
    assert_eq!(count(&ctx, "SELECT count(*) FROM inbox_messages"), 4);
    assert_eq!(count(&ctx, "SELECT count(*) FROM inbox_messages WHERE external_id='7:1'"), 1);
    let input: String = ctx.read(|db| Ok(db.query_row(
        "SELECT input FROM workflow_runs WHERE json_extract(input,'$.event.rfc_message_id')='<quote@shop.test>'",
        [], |r| r.get(0),
    )?)).unwrap();
    let trigger: Value = serde_json::from_str(&input).unwrap();
    assert_eq!(trigger["folder_ids"], json!([QUOTES]));
    assert_eq!(trigger["event"]["reply_route"].as_str().map(str::len), Some(64));
    assert_eq!(trigger["attachments"][0]["name"], "quote.pdf");
    assert!(trigger["text"].as_str().unwrap().contains("The price is five."));

    mailbox.stage(QUOTES, [inbox]);
    mailbox.stage(INBOX, [quotes.clone()]);
    k.clock().advance(5_000);
    checkpoint(&ctx, QUOTES, 7, 6).await;
    testkit::eventually("both cross-folder copies share their original inbox record", || {
        count(&ctx, "SELECT count(*) FROM inbox_seen WHERE message_id IN
            (SELECT id FROM inbox_messages WHERE json_extract(meta,'$.message_id') IN ('<quote@shop.test>','<inbox@shop.test>'))") == 4
    }).await;
    assert_eq!(count(&ctx, "SELECT count(*) FROM inbox_messages"), 4);

    // A folder recreation establishes a new baseline, then sees only subsequent arrivals.
    mailbox.folders.lock().unwrap().insert(
        QUOTES,
        Folder { validity: 8, messages: vec![Letter::new("recreated-history", now + 1000, "")] },
    );
    k.clock().advance(5_000);
    checkpoint(&ctx, QUOTES, 8, 1).await;
    mailbox.stage(QUOTES, [quotes, Letter::new("new-folder-mail", now + 1000, "")]);
    k.clock().advance(5_000);
    checkpoint(&ctx, QUOTES, 8, 3).await;
    testkit::eventually("fresh mail after UIDVALIDITY change", || {
        count(&ctx, "SELECT count(*) FROM workflow_runs WHERE state='done'") == 3
    })
    .await;
    assert_eq!(count(&ctx, "SELECT count(*) FROM inbox_messages"), 5);
    assert_eq!(ctx.call(STATUS, account()).await.unwrap().as_array().unwrap().len(), 2);
    assert!(!mailbox.requests.lock().unwrap().iter().any(|line| line.contains("EXAMINE \"Unselected\"")));
    k.shutdown().await;
}
