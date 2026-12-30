use super::*;
use chausar_kernel::{MINUTE, Ms, testkit::START};

fn calls(c: &Ctx, id: &str, method: &str) -> usize {
    fs::read_to_string(folder(c.k.home(), id).join("calls")).unwrap().lines().filter(|s| *s == method).count()
}

fn window(c: &Ctx, id: &str, used: u8, end: Ms) {
    let payload = json!({"rateLimits":{"primary":{
        "usedPercent":used,"windowDurationMins":300,"resetsAt":end/1000
    }}});
    fs::write(folder(c.k.home(), id).join("window"), payload.to_string()).unwrap();
}

async fn request(c: &Ctx, id: &str) -> Value {
    let p = account(c, id).await;
    json!({"id":id,"plan":{"automatic":true,"account_revision":p["continuity"]["account_revision"],"checked_at":p["checked_at"]}})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn desktop_windows_share_a_paced_check_for_each_authorized_login() {
    let (c, id) = start().await;
    let reads = |id| calls(&c, id, "account/rateLimits/read");
    let initial = (reads(MAIN), reads(&id));
    let check = request(&c, &id).await;
    let check_main = request(&c, MAIN).await;
    window(&c, &id, 96, START + 6 * MINUTE);
    c.k.clock().advance(5 * MINUTE - 1);
    c.call("providers.detect", check.clone()).await.unwrap();
    assert_eq!(reads(&id), initial.1);
    c.k.clock().advance(1);
    let (a, b) =
        tokio::join!(c.call("providers.detect", check.clone()), c.call("providers.detect", check.clone()));
    a.unwrap();
    b.unwrap();
    assert_eq!((reads(MAIN), reads(&id)), (initial.0, initial.1 + 1));
    assert_eq!(account(&c, &id).await["limits"][0]["used_percent"], 96.0);
    c.call("providers.detect", check_main).await.unwrap();
    assert_eq!(reads(MAIN), initial.0 + 1);
    let next = request(&c, &id).await;
    c.k.clock().advance(MINUTE);
    c.call("providers.detect", next).await.unwrap();
    c.call("providers.detect", request(&c, &id).await).await.unwrap();
    assert_eq!(reads(&id), initial.1 + 2, "one reset read even with an unchanged, elapsed window");
    c.call("providers.allow_work", json!({"id":id,"allowed":false})).await.unwrap();
    c.k.clock().advance(5 * MINUTE);
    assert!(c.call("providers.detect", request(&c, &id).await).await.is_err());
    assert!(c.call("providers.detect", check).await.is_err());
    assert_eq!(reads(&id), initial.1 + 2);
    assert_eq!(calls(&c, &id, "turn/start"), 1);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_expired_codex_hold_reads_again_before_the_same_task_returns() {
    let (c, other) = start().await;
    let other_reads = calls(&c, &other, "account/rateLimits/read");
    let folder = folder(c.k.home(), MAIN);
    fs::write(folder.join("mode"), "limited").unwrap();
    window(&c, MAIN, 100, START + MINUTE);
    let lead = c.call("agents.lead", json!({})).await.unwrap();
    c.call("agents.update", json!({"id":lead["id"],"autonomy":"suggest"})).await.unwrap();
    let task = c.call("tasks.create", json!({"title":"Review","agent_id":lead["id"]})).await.unwrap();
    let run = task["run_id"].as_str().unwrap();
    let current = || c.read(|db| run::get(db, run)).unwrap();
    let waiting = |at| {
        c.read(|db| Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE state='waiting' AND wait_for='provider-limit:codex' AND run_at=?)",
        [at], |r|r.get::<_,bool>(0))?)).unwrap()
    };
    testkit::eventually("first confirmed reset", || waiting(START + MINUTE)).await;
    let before = calls(&c, MAIN, "account/rateLimits/read");
    let first = current().waiting[0].id.clone();
    fs::write(folder.join("mode"), "recovered").unwrap();
    window(&c, MAIN, 100, START + 2 * MINUTE);
    c.k.clock().advance(MINUTE);
    testkit::eventually("fresh reading holds the original task", || waiting(START + 2 * MINUTE)).await;
    assert_eq!(current().waiting[0].id, first);
    assert_eq!(calls(&c, MAIN, "turn/start"), 2);
    window(&c, MAIN, 0, START + 3 * MINUTE);
    c.k.clock().advance(MINUTE);
    testkit::eventually("the same task resumes", || current().state == RunState::Done).await;
    assert_eq!(current().result.as_deref(), Some("Recovered"));
    assert_eq!(calls(&c, MAIN, "account/rateLimits/read"), before + 2);
    assert_eq!(calls(&c, MAIN, "turn/start"), 3);
    assert_eq!(calls(&c, &other, "account/rateLimits/read"), other_reads);
    c.k.shutdown().await;
}
