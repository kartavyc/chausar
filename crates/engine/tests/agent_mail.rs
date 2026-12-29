//! Agent email from a polled IMAP arrival through the owner's review to the SMTP envelope.
//! Only the model and the two loopback services are fixtures.
use chausar_agents::run::{self, RunState};
use chausar_connect::{Connect, adapters::email, connection};
use chausar_kernel::{Code, Ctx, Result, testkit};
use chausar_providers::testkit::{PROVIDER, Scripted, answer, call, module};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

#[path = "agent_mail/reviews.rs"]
mod reviews;

const DESK: &str = "orders@studio.test";
const CUSTOMER: &str = "meera@shop.test";
const SUBJECT: &str = "Order 642";
const COPY: &str = "Your order is ready for collection.\n\nधन्यवाद\nStudio team";

#[derive(Default)]
struct Mailbox {
    letters: Vec<String>,
    changes: Vec<String>,
    moved: bool,
    read: bool,
    envelope: Vec<String>,
    submissions: Vec<String>,
    lose_ack: bool,
}

impl Mailbox {
    fn arrive(&mut self, recipient: &str, words: &str) {
        let uid = self.letters.len() + 1;
        let refs = if uid == 1 { "" } else { "References: <1@shop.test>\r\n" };
        self.letters.push(format!(
            "From: Meera <{CUSTOMER}>\r\nTo: {recipient}\r\nSubject: {SUBJECT}\r\nMessage-ID: <{uid}@shop.test>\r\n\
            {refs}Date: Mon, 05 Jan 2026 04:30:00 +0000\r\n\r\n{words}\r\n"
        ));
    }

    fn imap(&mut self, cmd: &str, filed: &mut bool) -> String {
        match cmd {
            _ if cmd.starts_with("LOGIN ") => String::new(),
            "LOGOUT" => "* BYE\r\n".into(),
            "CAPABILITY" => "* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n".into(),
            "LIST \"\" \"*\"" | "LIST \"\" \"Filed\"" => "* LIST () \"/\" \"Filed\"\r\n".into(),
            "EXAMINE INBOX" | "SELECT INBOX" => {
                *filed = false;
                format!("* OK [UIDVALIDITY 7] ok\r\n* OK [UIDNEXT {}] ok\r\n", self.letters.len() + 1)
            }
            "EXAMINE \"Filed\"" | "SELECT \"Filed\"" => {
                *filed = true;
                "* OK [UIDVALIDITY 8] ok\r\n* OK [UIDNEXT 91] ok\r\n".into()
            }
            "UID MOVE 1 \"Filed\"" if !*filed && !self.moved => {
                self.changes.push(cmd.into());
                self.moved = true;
                "* OK [COPYUID 8 1 91] moved\r\n* 1 EXPUNGE\r\n".into()
            }
            "UID SEARCH UID 1" if !*filed && self.moved => "* SEARCH\r\n".into(),
            "UID STORE 91 +FLAGS.SILENT (\\Seen)" if *filed && self.moved => {
                self.changes.push(cmd.into());
                self.read = true;
                String::new()
            }
            _ if cmd.starts_with("UID FETCH ") => {
                let (range, fields) = cmd[10..].split_once(' ').unwrap();
                let uid: usize = range.split(':').next().unwrap().parse().unwrap();
                if fields == "(UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])" {
                    assert_eq!((*filed, uid), if self.moved { (true, 91) } else { (false, 1) });
                    let header = "Message-ID: <1@shop.test>\r\n\r\n";
                    let flags = if self.read { "\\Seen" } else { "" };
                    return format!(
                        "* 1 FETCH (UID {uid} FLAGS ({flags}) BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n{header})\r\n",
                        header.len()
                    );
                }
                let raw = &self.letters[uid - 1];
                let n = raw.len();
                if fields == "(UID RFC822.SIZE)" {
                    format!("* {uid} FETCH (UID {uid} RFC822.SIZE {n})\r\n")
                } else {
                    assert!(fields.starts_with("(UID INTERNALDATE BODY.PEEK[]"));
                    format!(
                        "* {uid} FETCH (UID {uid} INTERNALDATE \"05-Jan-2026 04:30:00 +0000\" BODY[]<0> {{{n}}}\r\n{raw})\r\n"
                    )
                }
            }
            _ => panic!("unexpected IMAP command {cmd}"),
        }
    }
}

type Server = Arc<Mutex<Mailbox>>;

async fn imap(server: Server) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (read, mut write) = socket.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"* OK local IMAP\r\n").await.unwrap();
            let mut filed = false;
            while let Ok(Some(line)) = lines.next_line().await {
                let (tag, cmd) = line.split_once(' ').unwrap();
                let out = server.lock().unwrap().imap(cmd, &mut filed);
                if write.write_all(format!("{out}{tag} OK done\r\n").as_bytes()).await.is_err()
                    || cmd == "LOGOUT"
                {
                    break;
                }
            }
        }
    });
    port
}

async fn smtp(server: Server) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (read, mut write) = socket.into_split();
            let mut lines = BufReader::new(read).lines();
            write.write_all(b"220 local SMTP\r\n").await.unwrap();
            while let Ok(Some(line)) = lines.next_line().await {
                let reply = match line.as_str() {
                    "EHLO chausar.local" => "250-local\r\n250 AUTH PLAIN\r\n",
                    _ if line.starts_with("AUTH PLAIN ") => "235 ok\r\n",
                    _ if line.starts_with("MAIL FROM:") || line.starts_with("RCPT TO:") => {
                        server.lock().unwrap().envelope.push(line);
                        "250 ok\r\n"
                    }
                    "DATA" => {
                        write.write_all(b"354 continue\r\n").await.unwrap();
                        let mut raw = String::new();
                        loop {
                            let data = lines.next_line().await.unwrap().unwrap();
                            if data == "." {
                                break;
                            }
                            raw.push_str(data.strip_prefix('.').unwrap_or(&data));
                            raw.push_str("\r\n");
                        }
                        let mut mailbox = server.lock().unwrap();
                        mailbox.submissions.push(raw);
                        if mailbox.lose_ack {
                            break;
                        }
                        "250 accepted\r\n"
                    }
                    "QUIT" => "221 bye\r\n",
                    _ => panic!("unexpected SMTP command"),
                };
                if write.write_all(reply.as_bytes()).await.is_err() {
                    break;
                }
            }
        }
    });
    port
}

struct Desk {
    owner: Ctx,
    chat: Value,
    model: Arc<Scripted>,
    server: Server,
    account: Value,
}

async fn connect(owner: &Ctx, server: Server, address: &str) -> Value {
    let start = owner
        .call("connections.start", json!({"connector":"mail","config":{"plain":true,"poll_seconds":5}}))
        .await
        .unwrap();
    let id = &start["connection_id"];
    let values = json!({
        "address":address, "password":"fixture",
        "imap_host":"127.0.0.1", "imap_port":imap(server.clone()).await.to_string(),
        "smtp_host":"127.0.0.1", "smtp_port":smtp(server).await.to_string()
    });
    let result = owner.call("connections.finish", json!({"connection_id":id,"values":values})).await.unwrap();
    assert_eq!(result["connection"]["state"], "ready", "{result}");
    cursor(owner, id, 0).await;
    id.clone()
}

async fn cursor(owner: &Ctx, account: &Value, last: usize) {
    testkit::eventually("IMAP poll committed", || {
        owner
            .read(|db| {
                Ok(connection::cursor(db, account.as_str().unwrap())?.is_some_and(|c| c["last"] == last))
            })
            .unwrap()
    })
    .await;
}

impl Desk {
    async fn open() -> Self {
        let model = Scripted::replying(|_| vec![answer("Review recorded.")]);
        let k = testkit::kernel(vec![
            Box::new(module(model.clone())),
            Box::new(chausar_agents::Agents),
            Box::new(chausar_business::Business),
            Box::new(Connect::default()),
            Box::new(chausar_outreach::Outreach),
        ])
        .await;
        let owner = testkit::owner(&k);
        let server = Server::default();
        let account = connect(&owner, server.clone(), DESK).await;
        let settings = json!({"name":"Orders","provider_id":PROVIDER,
            "autonomy":"prepare","tools":["inbox.*","mail.*"]});
        let agent = owner.call("agents.create", settings).await.unwrap();
        let chat = owner.call("conversations.create", json!({"agent_ids":[agent["id"]]})).await.unwrap();
        let desk = Self { owner, chat, model, server, account };
        desk.arrive("Can I collect my order today?").await;
        desk
    }

    async fn arrive(&self, words: &str) {
        self.server.lock().unwrap().arrive(DESK, words);
        self.owner.k.clock().advance(6_000);
        let last = self.server.lock().unwrap().letters.len();
        cursor(&self.owner, &self.account, last).await;
    }

    async fn wait(&self, id: &str, may_wait: bool) {
        testkit::eventually("agent finished or asked for review", || {
            let state = self.owner.read(|db| Ok(run::get(db, id)?.state)).unwrap();
            match state {
                RunState::Done => true,
                RunState::Waiting => may_wait,
                RunState::Working | RunState::Queued | RunState::Checking => false,
                _ => panic!("{state:?}: {:?}", self.model.last().map(|m| m.results)),
            }
        })
        .await;
    }

    // Drive the same conversation through the real toolbox, using IDs from previous tool results.
    async fn tool(&self, prompt: &str, name: &str, input: Value) -> Result<Value> {
        self.model.then([call("tools.call", json!({"name":name,"input":input})), answer("Checked.")]);
        let message = json!({"conversation_id":self.chat["id"],"text":prompt});
        let sent = self.owner.call("messages.send", message).await.unwrap();
        let id = sent["run_id"].as_str().unwrap();
        self.wait(id, true).await;
        let mut turn = self.model.last().unwrap();
        assert_eq!(turn.run_id, id);
        let result = turn.results.pop().expect("a tool result")?;
        if result["status"] == "waiting_for_owner" {
            return self.owner.call("approvals.get", json!({"id":result["approval_id"]})).await;
        }
        let text = result.as_str().unwrap().strip_prefix(&format!("<outside source=\"{name}\">\n")).unwrap();
        Ok(serde_json::from_str(text.strip_suffix("\n</outside>").unwrap()).unwrap())
    }

    async fn read(&self) -> Value {
        let filter =
            json!({"channel":"mail","connection_id":self.account,"sender":CUSTOMER,"subject":SUBJECT});
        let threads = self.tool("Find Meera's order.", "inbox.threads", filter).await.unwrap();
        assert_eq!(threads.as_array().unwrap().len(), 1);
        assert_eq!(threads[0]["connection_id"], self.account);
        let view =
            self.tool("Read the request.", "inbox.thread", json!({"id":threads[0]["id"]})).await.unwrap();
        assert_eq!(view["untrusted"], true);
        assert_eq!(view["reply_to"], CUSTOMER);
        assert_eq!(view["messages"][0]["text"].as_str().unwrap().trim(), "Can I collect my order today?");
        view
    }
}

fn decision(card: &Value, approve: bool) -> Value {
    assert_eq!(card["state"], "pending", "{card}");
    assert!(card["facts"]["bound"].is_string());
    json!({"id":card["id"],"seen":card["facts"]["bound"],"approve":approve})
}

fn shown<'a>(card: &'a Value, label: &str) -> &'a str {
    let lines = card["facts"]["shown"].as_array().unwrap();
    lines.iter().find(|v| v["label"] == label).unwrap()["text"].as_str().unwrap()
}

impl Desk {
    async fn decide(&self, card: &Value, approve: bool) -> Value {
        let run = self.model.last().unwrap().run_id;
        self.owner.call("approvals.answer", decision(card, approve)).await.unwrap();
        self.wait(&run, false).await;
        let after = self.owner.call("approvals.get", json!({"id":card["id"]})).await.unwrap();
        assert_eq!(after["state"], if approve { "done" } else { "declined" }, "{after}");
        after["result"].clone()
    }

    async fn file(&self, view: &Value) {
        let item = json!({"connection_id":self.account,"message_id":view["messages"][0]["id"]});
        let old = self.tool("Where is the order?", "mail.location", item.clone()).await.unwrap();
        assert_eq!(old["external_id"], "7:1");
        let choices = self
            .tool("List the folders.", "mail.folders", json!({"connection_id":self.account}))
            .await
            .unwrap();
        let folder = &choices["folders"][0]["id"];
        assert_eq!(folder, "Filed");
        let input =
            json!({"connection_id":self.account,"message_ids":[item["message_id"]],"destination":folder});
        let card = self.tool("File the order.", "mail.move", input.clone()).await.unwrap();
        assert_eq!(card["tool"], "mail.move");
        assert_eq!(shown(&card, "Destination folder"), "Filed");
        assert!(self.server.lock().unwrap().changes.is_empty());
        let moved = self.decide(&card, true).await;
        assert_eq!(moved["moved"], json!([{"message_id":item["message_id"],"external_id":"8:91"}]));
        assert_eq!(self.owner.call("mail.move", input).await.unwrap(), moved);
        let current = self.tool("Where is the filed message?", "mail.location", item.clone()).await.unwrap();
        assert_eq!(&current["folder"], folder);
        assert_eq!(current["external_id"], "8:91");
        let mut mark = item;
        mark["read"] = json!(true);
        mark["key"] = json!("read-642");
        mark["reference"] = old["reference"].clone();
        assert_eq!(
            self.tool("Mark the original read.", "mail.mark_read", mark.clone()).await.unwrap_err().code,
            Code::Conflict
        );
        mark["reference"] = current["reference"].clone();
        let flagged = self.tool("Mark the filed copy read.", "mail.mark_read", mark).await.unwrap();
        assert_eq!(flagged["read"], true);
        assert_eq!(flagged["message_id"], view["messages"][0]["id"]);
        assert_eq!(
            self.server.lock().unwrap().changes,
            ["UID MOVE 1 \"Filed\"", "UID STORE 91 +FLAGS.SILENT (\\Seen)"]
        );
    }

    async fn review(&self, draft: Value) -> Value {
        let body = draft["text"].as_str().unwrap();
        let prompt = format!("Draft this reply to Meera.\n{body}");
        let saved = self.tool(&prompt, "inbox.draft", draft.clone()).await.unwrap();
        assert_eq!(saved["delivery"], "draft");
        assert_eq!(saved["text"], body);
        let input = json!({"draft_id":saved["id"],"key":draft["key"]});
        let card = self.tool("Send the draft after my review.", "inbox.send", input).await.unwrap();
        assert_eq!(card["tool"], "inbox.send");
        assert_eq!(card["input"]["draft_id"], saved["id"]);
        assert_eq!(card["facts"]["recipient"], CUSTOMER);
        assert_eq!(card["facts"]["connector"], "mail");
        assert_eq!(card["facts"]["account"], format!("Email (IMAP and SMTP) ({DESK})"));
        assert_eq!(shown(&card, "From"), card["facts"]["account"]);
        assert_eq!(shown(&card, "To"), format!("{CUSTOMER} on mail"));
        assert_eq!(shown(&card, "Subject"), "Re: Order 642");
        assert_eq!(shown(&card, "Message"), body);
        self.no_delivery();
        card
    }

    fn no_dispatch(&self) {
        let dispatch = "SELECT 1 FROM jobs WHERE kind='inbox.dispatch'
        UNION ALL SELECT 1 FROM inbox_outbox WHERE state IN ('queued','sending','sent','uncertain')";
        let scheduled = self.owner.read(|db| Ok(db.prepare(dispatch)?.exists([])?)).unwrap();
        assert!(!scheduled);
        self.no_delivery();
    }

    fn no_delivery(&self) {
        let server = self.server.lock().unwrap();
        assert!(server.envelope.is_empty() && server.submissions.is_empty());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_files_and_replies_to_the_selected_order() {
    let desk = Desk::open().await;
    let other = Server::default();
    let wrong = connect(&desk.owner, other.clone(), "billing@studio.test").await;
    // A matching order in the other mailbox must not enter the filtered search or the reply.
    other.lock().unwrap().arrive("billing@studio.test", "Please check the invoice.");
    desk.owner.k.clock().advance(6_000);
    cursor(&desk.owner, &wrong, 1).await;
    let view = desk.read().await;
    desk.file(&view).await;

    // Each change to shared wording needs a separate owner decision.
    // Reading the library and choosing the saved copy remain owner actions.
    let thread_id = &view["thread"]["id"];
    let view = desk.tool("Check the order.", "inbox.thread", json!({"id":thread_id})).await.unwrap();
    let query = json!({"thread_id":thread_id,"route":view["route"]});
    let mut library = desk.owner.call("inbox.reply_library", query.clone()).await.unwrap();
    assert_eq!(library["account"], DESK);
    let reply = json!({"title":"Collection","body":"Your order is ready for collection."});
    let signature = "धन्यवाद\nStudio team";
    for (field, change, prompt) in [
        ("reply", reply.clone(), "Save the collection reply for this mailbox."),
        ("signature", json!(signature), "Set the signature for this mailbox."),
    ] {
        let input = json!({
            "conversation":query, "connection_id":desk.account,
            "reply_revision":view["reply_revision"], (field):change
        });
        let proposal = desk.tool(prompt, "inbox.propose_reply_change", input).await.unwrap();
        assert_eq!(proposal["tool"], "inbox.propose_reply_change");
        assert_eq!(proposal["facts"]["content"], library["revision"]);
        assert_eq!(desk.owner.call("inbox.reply_library", query.clone()).await.unwrap(), library);
        desk.decide(&proposal, true).await;
        desk.no_delivery();
        let after = desk.owner.call("inbox.reply_library", query.clone()).await.unwrap();
        assert_ne!(after["revision"], library["revision"]);
        assert_eq!(after["account"], DESK);
        library = after;
    }
    let copy = library;
    assert_eq!(copy["replies"], json!([reply]));
    assert_eq!(copy["signature"], signature);
    let mut save = json!({"conversation":query,"replies":copy["replies"]});
    let snippet = copy["replies"][0]["body"].as_str().unwrap();
    let text = format!("{snippet}\n\n{}", copy["signature"].as_str().unwrap());
    assert_eq!(text, COPY);
    let mut draft = query;
    draft["text"] = json!(text);
    draft["key"] = json!("pickup-642");
    draft["reply_to_message_id"] = view["messages"][0]["id"].clone();
    draft["from"] = json!({"connection_id":wrong});
    assert_eq!(
        desk.tool("Try billing.", "inbox.draft", draft.clone()).await.unwrap_err().code,
        Code::InvalidInput
    );
    draft["from"] = json!({"connection_id":desk.account,"account_id":DESK});
    draft["to"] = json!("other@shop.test");
    assert_eq!(
        desk.tool("Try another recipient.", "inbox.draft", draft.clone()).await.unwrap_err().code,
        Code::Conflict
    );
    draft["to"] = json!(CUSTOMER);
    let card = desk.review(draft).await;

    // Editing the shared signature cannot silently change a frozen draft.
    save["expected"] = copy["revision"].clone();
    save["signature"] = json!("New signature for future orders");
    desk.owner.call("inbox.save_reply_library", save).await.unwrap();
    let sent = desk.decide(&card, true).await;
    assert_eq!(sent["state"], "sent");
    let message = &sent["message"];
    assert_eq!(message["id"], card["input"]["draft_id"]);
    assert_eq!(message["text"], COPY);
    assert!(desk.owner.call("approvals.answer", decision(&card, true)).await.is_err());
    let replay = desk.owner.call("inbox.send", card["input"].clone()).await.unwrap();
    assert_eq!(replay["message"]["receipt_id"], message["receipt_id"]);
    let receipt = desk.owner.call("receipts.get", json!({"id":message["receipt_id"]})).await.unwrap();
    assert_eq!(receipt["state"], "confirmed");
    assert_eq!(receipt["attempts"], 1);
    {
        let server = desk.server.lock().unwrap();
        assert_eq!(server.envelope, [format!("MAIL FROM:<{DESK}>"), format!("RCPT TO:<{CUSTOMER}>")]);
        assert_eq!(server.submissions.len(), 1);
        let mail = email::read(server.submissions[0].as_bytes(), "sent".into(), None, CUSTOMER).unwrap();
        assert_eq!(mail.from, DESK);
        assert_eq!(mail.subject.as_deref(), Some(shown(&card, "Subject")));
        assert_eq!(mail.text.replace("\r\n", "\n").trim_end(), shown(&card, "Message"));
        assert_eq!(mail.meta["in_reply_to"], "<1@shop.test>");
        assert_eq!(mail.meta["message_id"], message["external_id"]);
    }
    assert!(other.lock().unwrap().envelope.is_empty());
    desk.owner.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn newer_mail_invalidates_review_and_a_declined_replacement_cannot_dispatch() {
    let desk = Desk::open().await;
    let view = desk.read().await;
    let mut draft = json!({"thread_id":view["thread"]["id"],"route":view["route"],"key":"first","text":COPY});
    let stale = desk.review(draft.clone()).await;
    desk.arrive("Please postpone collection until tomorrow.").await;
    let error = desk.owner.call("approvals.answer", decision(&stale, true)).await.unwrap_err();
    assert_eq!(error.code, Code::Conflict, "{error:?}");
    desk.no_delivery();
    desk.decide(&stale, false).await;

    let updated =
        desk.tool("Check the change.", "inbox.thread", json!({"id":draft["thread_id"]})).await.unwrap();
    assert!(
        updated["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["external_id"] == "7:2" && m["text"].as_str().unwrap().contains("tomorrow"))
    );
    draft["route"] = updated["route"].clone();
    draft["key"] = json!("replacement");
    draft["text"] = json!("We will hold the order for tomorrow.");
    let replacement = desk.review(draft).await;
    desk.decide(&replacement, false).await;
    assert!(desk.owner.call("approvals.answer", decision(&replacement, true)).await.is_err());
    desk.no_dispatch();
    desk.owner.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn losing_the_smtp_acknowledgement_keeps_the_reviewed_reply_uncertain_on_replay() {
    let desk = Desk::open().await;
    let view = desk.read().await;
    let card = desk
        .review(json!({"thread_id":view["thread"]["id"],"route":view["route"],"key":"lost","text":COPY}))
        .await;
    desk.server.lock().unwrap().lose_ack = true;
    let run_id = desk.model.last().unwrap().run_id;
    // On resumption even a new key must not bypass the unresolved receipt in this chat.
    desk.model.then([
        call("inbox.send", json!({"thread_id":view["thread"]["id"],"text":COPY,"key":"second-attempt"})),
        answer("Please check Sent."),
    ]);
    desk.owner.call("approvals.answer", decision(&card, true)).await.unwrap();
    testkit::eventually("owner asked to resolve the uncertain delivery", || {
        let run = desk.owner.read(|db| run::get(db, &run_id)).unwrap();
        run.turn >= 2 && run.state == RunState::Waiting
    })
    .await;
    let resumed = desk.model.last().unwrap();
    assert_eq!(resumed.run_id, run_id);
    assert_eq!(resumed.results[0].as_ref().unwrap_err().code, Code::Uncertain);
    let after = desk.owner.call("approvals.get", json!({"id":card["id"]})).await.unwrap();
    assert_eq!(after["state"], "failed");
    let failure = &after["result"];
    assert_eq!(failure["code"], "uncertain");
    let retry = desk.owner.call("inbox.send", card["input"].clone()).await.unwrap_err();
    assert_eq!(retry.code, Code::Uncertain);
    let receipt = &failure["data"]["receipt_id"];
    assert_eq!(retry.data.unwrap()["receipt_id"], *receipt);
    let record = desk.owner.call("receipts.get", json!({"id":receipt})).await.unwrap();
    assert_eq!(record["state"], "uncertain");
    assert_eq!(record["attempts"], 1);
    assert_eq!(desk.server.lock().unwrap().submissions.len(), 1);
    desk.owner.k.shutdown().await;
}

#[tokio::test]
async fn a_reviewed_copy_takes_every_place_or_none() {
    let k = testkit::kernel(vec![Box::new(Connect::default()), Box::new(chausar_outreach::Outreach)]).await;
    let c = testkit::owner(&k);
    let server = Server::default();
    let id = connect(&c, server.clone(), DESK).await;
    let row = c.call("connections.get", json!({"id":id})).await.unwrap();
    let letter = json!({"channel":"mail","to":CUSTOMER,"from":{"connection_id":id,"account_id":DESK},
        "subject":SUBJECT,"text":"Please check the order.","key":"letter",
        "owner_cc":{"addresses":"buyer@shop.test","mailbox_updated_at":row["updated_at"]}});
    let draft = c.call("inbox.draft", letter).await.unwrap();
    let mut send = json!({"key":"reviewed","draft_id":draft["id"],"thread_id":draft["thread_id"],
        "route":draft["meta"]["reply_route"],"reply_revision":draft["meta"]["reply_revision"],
        "text":draft["text"],"subject":draft["subject"],"owner_cc":draft["meta"]["owner_cc"],
        "expect":draft["meta"]["expect"],"files":draft["meta"]["files"]});
    send["owner_cc"]["review"] = draft["meta"]["cc_review"].clone();
    let counted = || {
        c.read(|db| Ok(db.query_row("SELECT count(*) FROM outreach_sends", [], |r| r.get::<_, i64>(0))?))
            .unwrap()
    };
    c.call("outreach.limits_save", json!({"daily":1})).await.unwrap();
    let error = c.call("inbox.send", send.clone()).await.unwrap_err();
    assert_eq!(error.code, Code::Denied, "{error:?}");
    assert_eq!(error.data.unwrap()["blocks"][0]["code"], "limit_day");
    assert!(server.lock().unwrap().envelope.is_empty());
    assert_eq!(counted(), 0);
    let single = json!({"channel":"mail","to":"different@shop.test","from":{"connection_id":id},
        "subject":SUBJECT,"text":"Ready for pickup.","key":"only"});
    assert_eq!(c.call("inbox.send", single).await.unwrap()["state"], "sent");
    assert_eq!(counted(), 1);
    c.call("outreach.limits_save", json!({"daily":3})).await.unwrap();
    c.call("suppression.add", json!({"value":"buyer@shop.test","reason":"stop"})).await.unwrap();
    let error = c.call("inbox.send", send.clone()).await.unwrap_err();
    assert_eq!(error.data.unwrap()["blocks"][0]["code"], "suppressed");
    assert_eq!(counted(), 1);
    c.call("suppression.remove", json!({"value":"buyer@shop.test","reason":"requested again"}))
        .await
        .unwrap();
    assert_eq!(c.call("inbox.send", send.clone()).await.unwrap()["state"], "sent");
    assert_eq!(c.call("inbox.send", send).await.unwrap()["state"], "sent");
    assert_eq!(server.lock().unwrap().submissions.len(), 2);
    assert_eq!(counted(), 3);
    k.shutdown().await;
}
