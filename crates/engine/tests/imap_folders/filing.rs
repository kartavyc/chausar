use super::*;
use chausar_kernel::{Autonomy, Clock, Setup};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Notify;

const RULES: &str = "connections.mail_rules";
const REVIEW: &str = "connections.mail_rule_review";
const APPLY: &str = "connections.mail_rule_apply";

#[derive(Default)]
pub(super) struct Moves {
    moved: Mutex<Vec<(usize, String)>>,
    pause: AtomicBool,
    reached: Notify,
    resume: Notify,
    lose: AtomicBool,
}

impl Moves {
    pub(super) fn moved(&self, folder: &str, uid: usize) -> bool {
        folder == INBOX && self.moved.lock().unwrap().iter().any(|(n, _)| *n == uid)
    }
    pub(super) fn search(&self, cmd: &str) -> String {
        let uid = cmd.trim_start_matches("UID SEARCH UID ").parse().unwrap();
        if self.moved(INBOX, uid) { "* SEARCH\r\n".into() } else { format!("* SEARCH {uid}\r\n") }
    }
    pub(super) async fn before_move(&self) {
        if self.pause.swap(false, Ordering::SeqCst) {
            self.reached.notify_one();
            self.resume.notified().await;
        }
    }
}

impl Mailbox {
    pub(super) fn list_destination(&self, cmd: &str) -> String {
        let folder = cmd.strip_prefix("LIST \"\" \"").unwrap().trim_end_matches('"');
        if folder == "Discard" {
            return "* LIST (\\Trash) \"/\" Discard\r\n".into();
        }
        if self.folders.lock().unwrap().contains_key(folder) {
            format!("* LIST () \"/\" \"{folder}\"\r\n")
        } else {
            String::new()
        }
    }
    pub(super) fn move_once(&self, cmd: &str) -> Option<String> {
        let (uid, folder) = cmd.trim_start_matches("UID MOVE ").split_once(' ').unwrap();
        let uid: usize = uid.parse().unwrap();
        let folder = folder.trim_matches('"');
        let mut all = self.folders.lock().unwrap();
        let letter = all[INBOX].messages[uid - 1].clone();
        let dest = all.get_mut(folder).unwrap();
        self.filing.moved.lock().unwrap().push((uid, folder.into()));
        dest.messages.push(letter);
        (!self.filing.lose.load(Ordering::SeqCst))
            .then(|| format!("* OK [COPYUID {} {uid} {}] moved\r\n", dest.validity, dest.messages.len()))
    }
}

async fn review(ctx: &Ctx, sender: &str, destination: Option<&str>) -> Value {
    let mut change = account();
    change["revision"] = ctx.call(RULES, account()).await.unwrap()["revision"].clone();
    change["sender"] = json!(sender);
    change["destination"] = json!(destination);
    let shown = ctx.call(REVIEW, change.clone()).await.unwrap();
    assert_eq!(shown["sender"], sender.to_lowercase());
    assert_eq!(shown["destination"], json!(destination));
    json!({"change":change,"review":shown["review"]})
}

async fn set(ctx: &Ctx, sender: &str, destination: Option<&str>) {
    let input = review(ctx, sender, destination).await;
    ctx.call(APPLY, input).await.unwrap();
}

fn letter(id: &str, from: &str) -> Letter {
    let mut letter = Letter::new(id, testkit::START, "");
    letter.mime = letter.mime.replace("pat@shop.test", from);
    letter
}

async fn start(ctx: &Ctx) {
    ctx.write(|tx| chausar_connect::poll::enqueue(tx, &connection::get(tx, ctx.workspace()?, "con_imap")?))
        .unwrap();
    testkit::eventually("initial Inbox poll", || {
        count(ctx, "SELECT count(*) FROM connections WHERE last_ok_at IS NOT NULL") == 1
    })
    .await;
}

async fn settled(ctx: &Ctx, n: i64) {
    testkit::eventually("filing jobs settled", || {
        count(ctx, "SELECT count(*) FROM jobs WHERE kind='connect.file_mail' AND state IN ('done','failed')")
            == n
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_new_mail_moves_once_and_workflows_still_see_the_arrival() {
    let (k, mail) = fixture().await;
    let ctx = testkit::owner(&k);
    start(&ctx).await;
    publish(&ctx, INBOX, account()).await;
    mail.stage(INBOX, [letter("waiting", "pat@shop.test")]);
    let grant = review(&ctx, "@SHOP.test", Some(QUOTES)).await;
    mail.stage(INBOX, [letter("during", "pat@shop.test")]);
    assert_eq!(ctx.call(RULES, account()).await.unwrap()["rules"], json!([]));
    ctx.call(APPLY, grant.clone()).await.unwrap();
    assert_eq!(ctx.call(APPLY, grant).await.unwrap_err().code, Code::Conflict);
    set(&ctx, "@orders.shop.test", Some(OTHER)).await;
    set(&ctx, "PAT@orders.shop.test", Some(QUOTES)).await;
    let mut auto = Letter::new("auto", k.now(), "Auto-Submitted: auto-replied\r\n");
    auto.mime = auto.mime.replace("pat@shop.test", "auto@shop.test");
    mail.stage(
        INBOX,
        [
            letter("exact", "Pat@Orders.Shop.Test"),
            letter("child", "other@east.orders.shop.test"),
            letter("parent", "pat@shop.test"),
            letter("attack", "pat@badshop.test"),
            letter("suffix", "pat@shop.test.invalid"),
            letter("own", "desk@shop.test"),
            auto,
            Letter::new("many", k.now(), "From: other@shop.test\r\n"),
        ],
    );
    k.clock().advance(5000);
    settled(&ctx, 3).await;
    let expected = vec![(3, QUOTES.to_string()), (4, OTHER.to_string()), (5, QUOTES.to_string())];
    assert_eq!(*mail.filing.moved.lock().unwrap(), expected);
    assert_eq!(count(&ctx, "SELECT count(*) FROM receipts WHERE tool='mail.move' AND state='confirmed'"), 3);
    testkit::eventually("workflow receives original Inbox folder",|| count(&ctx,
        "SELECT count(*) FROM workflow_runs WHERE state='done' AND json_extract(input,'$.event.external_id')='7:5'")==1).await;
    let id: String = ctx
        .read(|db| {
            Ok(db.query_row("SELECT id FROM inbox_messages WHERE external_id='7:5'", [], |r| r.get(0))?)
        })
        .unwrap();
    let location = ctx
        .call(
            "tools.call",
            json!({"name":"mail.location","input":{"connection_id":"con_imap","message_id":id}}),
        )
        .await
        .unwrap();
    assert_eq!(location["folder"], QUOTES);
    // Replay a saved job payload independently of the step journal.
    replay(&ctx);
    settled(&ctx, 4).await;
    let home = k.home().clone();
    k.shutdown().await;
    let restarted = testkit::open(home, Clock::manual(testkit::START + 15_000), modules());
    mail.stage(INBOX, [letter("restart", "other@orders.shop.test")]);
    restarted.start().await.unwrap();
    let ctx = testkit::owner(&restarted);
    settled(&ctx, 5).await;
    assert_eq!(mail.filing.moved.lock().unwrap().len(), 4);
    assert_eq!(mail.filing.moved.lock().unwrap().last(), Some(&(11, OTHER.to_string())));
    restarted.shutdown().await;
}

fn replay(ctx: &Ctx) {
    ctx.write(|tx| {
        let payload: String = tx.query_row(
            "SELECT payload FROM jobs WHERE kind='connect.file_mail' ORDER BY rowid LIMIT 1",
            [],
            |r| r.get(0),
        )?;
        tx.enqueue(
            chausar_kernel::NewJob::new(
                ctx.workspace()?,
                "connect.file_mail",
                serde_json::from_str(&payload)?,
            )
            .attempts(1),
        )?;
        Ok(())
    })
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_or_stopping_during_imap_checks_cancels_the_old_move() {
    for next in [Some(OTHER), None] {
        let (k, mail) = fixture().await;
        let ctx = testkit::owner(&k);
        start(&ctx).await;
        set(&ctx, "@shop.test", Some(QUOTES)).await;
        mail.filing.pause.store(true, Ordering::SeqCst);
        mail.stage(INBOX, [letter("one", "pat@shop.test")]);
        k.clock().advance(5000);
        tokio::time::timeout(std::time::Duration::from_secs(15), mail.filing.reached.notified())
            .await
            .unwrap();
        set(&ctx, "@shop.test", next).await;
        mail.filing.resume.notify_one();
        settled(&ctx, 1).await;
        assert!(mail.filing.moved.lock().unwrap().is_empty());
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_or_recreated_folder_never_inherits_the_move() {
    let (k, mail) = fixture().await;
    let ctx = testkit::owner(&k);
    start(&ctx).await;
    set(&ctx, "@shop.test", Some(OTHER)).await;
    set(&ctx, "pat@shop.test", Some(QUOTES)).await;
    let changed = review(&ctx, "pat@shop.test", Some(QUOTES)).await;
    mail.folders.lock().unwrap().get_mut(QUOTES).unwrap().validity = 101;
    assert_eq!(ctx.call(APPLY, changed).await.unwrap_err().code, Code::Conflict);
    mail.stage(INBOX, [letter("one", "pat@shop.test")]);
    k.clock().advance(5000);
    settled(&ctx, 1).await;
    mail.folders.lock().unwrap().remove(QUOTES);
    mail.stage(INBOX, [letter("two", "pat@shop.test")]);
    k.clock().advance(5000);
    settled(&ctx, 2).await;
    set(&ctx, "pat@shop.test", None).await;
    assert!(mail.filing.moved.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn uncertain_move_is_never_repeated() {
    let (k, mail) = fixture().await;
    let ctx = testkit::owner(&k);
    start(&ctx).await;
    set(&ctx, "@shop.test", Some(QUOTES)).await;
    mail.filing.lose.store(true, Ordering::SeqCst);
    mail.stage(INBOX, [letter("lost", "pat@shop.test")]);
    k.clock().advance(5000);
    settled(&ctx, 1).await;
    replay(&ctx);
    settled(&ctx, 2).await;
    assert_eq!(count(&ctx, "SELECT count(*) FROM receipts WHERE state='uncertain' AND tool='mail.move'"), 1);
    assert_eq!(mail.filing.moved.lock().unwrap().len(), 1);
    k.shutdown().await;
}

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "filing-level"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_owner_on_the_reviewed_account_can_grant_filing() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(Connect::default()), Box::new(Level(level))]).await;
        let agent = testkit::agent(&k, "other");
        let workflow = k.ctx(
            Actor::Workflow { workflow_id: "flow".into(), run_id: "run".into(), step: None, reach: None },
            Some(agent.workspace().unwrap()),
        );
        let change = json!({"connection_id":"con_imap","account_id":"desk@shop.test","sender":"@shop.test","destination":QUOTES,"revision":"stale"});
        for actor in [agent, workflow] {
            for (name, input) in [
                (RULES, account()),
                (REVIEW, change.clone()),
                (APPLY, json!({"change":change,"review":"stale"})),
            ] {
                assert_eq!(actor.call(name, input).await.unwrap_err().code, Code::Denied);
            }
        }
        k.shutdown().await;
    }
    let (k, mail) = fixture().await;
    let ctx = testkit::owner(&k);
    let member = k.ctx(
        Actor::Person { device_id: "dev_mail_test".into(), role: Role::Member },
        Some(ctx.workspace().unwrap()),
    );
    assert_eq!(member.call(RULES, account()).await.unwrap_err().code, Code::Denied);
    let mut wrong = account();
    wrong["account_id"] = json!("another@shop.test");
    assert_eq!(ctx.call(RULES, wrong).await.unwrap_err().code, Code::Conflict);
    assert!(mail.requests.lock().unwrap().is_empty());
    let grant = review(&ctx, "@shop.test", Some(QUOTES)).await;
    for invalid in ["@*.shop.test", "pat@shop.test,pat@else.test", "@test", "@bad..test"] {
        let mut change = grant["change"].clone();
        change["sender"] = json!(invalid);
        assert!(ctx.call(REVIEW, change).await.is_err());
    }
    let mut edited = grant.clone();
    edited["change"]["destination"] = json!(OTHER);
    assert_eq!(ctx.call(APPLY, edited).await.unwrap_err().code, Code::Conflict);
    let mut trash = grant["change"].clone();
    trash["destination"] = json!("Discard");
    assert_eq!(ctx.call(REVIEW, trash).await.unwrap_err().code, Code::InvalidInput);
    ctx.write(|tx| {
        k.vault().put(tx, &connection::secret_name("con_imap", "password"), &Secret::new("replacement"))
    })
    .unwrap();
    assert_eq!(ctx.call(APPLY, grant).await.unwrap_err().code, Code::Conflict);
    k.shutdown().await;
}
