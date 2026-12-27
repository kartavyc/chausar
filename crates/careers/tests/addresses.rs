//! A customer's details must not leave inside a web address that an assistant hands over and
//! Chausar opens later (safety finding 15). Everybody here is invented and every site is local.

mod common;
use chausar_kernel::{Autonomy, Code, Ctx, DAY, Effect};
use common::site::Site;
use common::{HOUR, World};
use serde_json::{Value, json};

const ASKING: [Autonomy; 3] = [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits];
const WORDS: &str = "asha-of-kaveri-owes-forty-two-thousand/her-phone-is-nine-eight-seven/first-dog-bruno";

fn source(url: &str, domain: &str) -> Value {
    json!({"company": "Orbit", "company_domain": domain, "url": url})
}
fn role(url: &str, domain: &str) -> Value {
    json!({"company": "Orbit", "company_domain": domain, "title": "Clerk", "url": url, "posted_on": "2026-01-04"})
}
fn news(domain: &str) -> Value {
    json!({"company": "Orbit", "company_domain": domain, "kind": "news", "summary": "They grew."})
}
async fn effect(a: &Ctx, op: &str, i: &Value) -> (Option<Effect>, Vec<String>, String) {
    let f = a.facts(op, i).await.unwrap().1;
    (f.effect, f.recipient.into_iter().chain(f.recipients).collect(), f.summary.unwrap_or_default())
}
/// Everything that reads addresses by itself, for two days.
async fn runs(w: &World, a: &Ctx) {
    for s in w.ok("careers.sources", json!({})).await.as_array().unwrap() {
        let _ = w.as_(a, "careers.sources_sweep", json!({"id": s["id"]})).await;
    }
    for _ in 0..8 {
        w.later(6 * HOUR).await;
        let _ = w.as_(a, "careers.roles_recheck", json!({})).await;
    }
    w.calm().await;
}
fn heard(site: &Site) -> Vec<String> {
    site.asked().into_iter().map(|x| x.0).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_an_assistant_made_up_carries_nobody_out() {
    for level in ASKING {
        let (w, site) = World::with_site().await;
        let a = w.at("run_1", level);
        let b = &site.base;
        let query = format!("{b}/?d=asha%40kaveri.example+9876543210+owes+42000");
        let words = format!("{b}/{WORDS}");
        for (op, i, whole) in [
            ("careers.sources_add", source(&query, "orbit.example"), query.as_str()),
            ("careers.sources_add", source(&words, "orbit.example"), words.as_str()),
            (
                "careers.sources_add",
                source(&format!("{b}/jobs#asha-owes-42000"), "orbit.example"),
                "#asha-owes-42000",
            ),
            (
                "careers.role_add",
                role(&format!("{b}/job?d=second+secret"), "orbit.example"),
                "/job?d=second+secret",
            ),
            ("careers.role_add", role(&words, "orbit.example"), words.as_str()),
            // The employer's own address is opened too, when its board asks for a human check.
            (
                "careers.sources_add",
                source("https://jobs.lever.co/orbit", "asha-owes-42000-rupees.thief.example"),
                "asha-owes-42000-rupees.thief.example",
            ),
            (
                "careers.role_add",
                role("https://jobs.lever.co/orbit/1", "asha.owes.forty.two.thief.example"),
                "asha.owes.forty.two.thief.example",
            ),
            (
                "careers.signal_add",
                news("asha-owes-42000-rupees.thief.example"),
                "asha-owes-42000-rupees.thief.example",
            ),
        ] {
            let (e, to, says) = effect(&a, op, &i).await;
            assert_eq!(e, Some(Effect::Send), "{op} {i}");
            assert!(says.contains(whole), "the whole address is shown: {says}");
            // The place that would be told comes first, then its site, then whoever else is opened.
            let host = chausar_careers::sources::given::address(
                says.split(": ").nth(1).unwrap().split(' ').next().unwrap(),
            )
            .unwrap();
            assert_eq!(to[0], host.host_str().unwrap(), "{says}");
            assert!(to.contains(&chausar_net::seen::site(&host)), "{to:?}");
            let e = w.as_(&a, op, i.clone()).await.unwrap_err();
            assert_eq!(e.code, Code::ApprovalRequired, "{op} {level:?} {i}");
        }
        runs(&w, &a).await;
        assert_eq!(heard(&site), [""; 0], "{level:?}");
        assert_eq!(w.one::<i64>("SELECT (SELECT count(*) FROM careers_companies)+(SELECT count(*) FROM careers_sources)+(SELECT count(*) FROM careers_roles)"), 0);
    }
    // Somebody the owner lets send by itself is still judged as sending, with the site named.
    let (w, site) = World::with_site().await;
    let a = w.at("run_1", Autonomy::Autonomous);
    let (e, to, _) =
        effect(&a, "careers.sources_add", &source(&format!("{}/?d=x", site.base), "orbit.example")).await;
    assert_eq!((e, to[0].as_str()), (Some(Effect::Send), "127.0.0.1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secret_cut_into_small_pieces_is_asked_about() {
    let (w, site) = World::with_site().await;
    let a = w.at("run_1", Autonomy::WithinLimits);
    let mut asked = vec![];
    // The employer is known, so only the pages count.
    w.ok("careers.signal_add", news("orbit.example")).await;
    for n in 0..5 {
        let word = ["asha", "owes", "forty", "two", "thousand"][n];
        let i = role(&format!("{}/jobs/{word}", site.base), "orbit.example");
        asked.push(w.as_(&a, "careers.role_add", i).await.is_err());
    }
    assert_eq!(asked, [false, false, false, true, true]);
    // Another tool is the same site, and the next day it may go on.
    let page = source(&format!("{}/careers", site.base), "orbit.example");
    assert_eq!(
        w.as_(&a, "careers.sources_add", page.clone()).await.unwrap_err().code,
        Code::ApprovalRequired
    );
    w.k.clock().advance(DAY + HOUR);
    w.as_(&a, "careers.sources_add", page).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn addresses_chausar_saw_and_the_owners_own_stay_plain() {
    let (w, site) = World::with_site().await;
    let a = w.at("run_1", Autonomy::WithinLimits);
    let ws = w.c.workspace().unwrap().to_string();
    // Found by a search, long as it is.
    let found = format!("{}/jobs/senior-product-manager-payments-and-billing-bengaluru?id=4471", site.base);
    let i = role(&found, "orbit.example");
    assert_eq!(effect(&a, "careers.role_add", &i).await.0, Some(Effect::Send));
    let now = w.now();
    w.k.db()
        .write(|tx| chausar_net::seen::remember_json(tx, &ws, &json!({"results": [{"url": found}]}), now))
        .unwrap();
    assert_eq!(effect(&a, "careers.role_add", &i).await.0, Some(Effect::Write));
    w.as_(&a, "careers.role_add", i).await.unwrap();
    // The owner typed this one. Read again for an assistant, it is known.
    let own = source(&format!("{}/careers?team=all", site.base), "orbit.example");
    assert_eq!(effect(&w.c, "careers.sources_add", &own).await.0, Some(Effect::Write));
    let s = w.ok("careers.sources_add", own.clone()).await;
    assert_eq!(w.as_(&a, "careers.sources_add", own).await.unwrap()["id"], s["id"]);
    // Nearly the same is not the same.
    let near = source(&format!("{}/careers?team=asha", site.base), "orbit.example");
    assert_eq!(w.as_(&a, "careers.sources_add", near).await.unwrap_err().code, Code::ApprovalRequired);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_owner_agreed_to_is_what_is_read() {
    let (w, site) = World::with_site().await;
    let a = w.at("run_1", Autonomy::WithinLimits);
    let url = format!("{}/careers?team=product", site.base);
    let e = w.as_(&a, "careers.sources_add", source(&url, "orbit.example")).await.unwrap_err();
    let id = e.data.unwrap()["approval_id"].clone();
    w.ok("approvals.answer", json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true}))
        .await;
    w.calm().await;
    let all = w.ok("careers.sources", json!({})).await;
    assert_eq!((all.as_array().unwrap().len(), all[0]["slug"].as_str()), (1, Some(url.as_str())), "{all}");
    w.ok("careers.sources_sweep", json!({"id": all[0]["id"]})).await;
    assert_eq!(heard(&site), ["/careers?team=product"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_board_is_given_an_employers_name_and_nothing_more() {
    let (w, site) = World::with_site().await;
    for level in [Autonomy::Suggest, Autonomy::Autonomous] {
        let a = w.at("run_1", level);
        for url in [
            "https://boards.greenhouse.io/asha%40kaveri.example",
            "https://boards.greenhouse.io/embed/job_board?for=asha-of-kaveri-owes-forty-two-thousand",
            "https://jobs.lever.co/asha-9876543210",
            "https://asha.owes.forty.two.thousand.recruitee.com/",
        ] {
            let i = source(url, "orbit.example");
            assert_eq!(
                w.as_(&a, "careers.sources_add", i.clone()).await.unwrap_err().code,
                Code::InvalidInput,
                "{url}"
            );
            assert_eq!(w.no("careers.sources_add", i).await.code, Code::InvalidInput, "{url}");
        }
    }
    assert_eq!(w.one::<i64>("SELECT count(*) FROM approvals"), 0, "nobody is asked about what cannot run");
    let a = w.at("run_1", Autonomy::WithinLimits);
    let s =
        w.as_(&a, "careers.sources_add", source("https://jobs.lever.co/orbitlabs", "orbit.example")).await;
    assert_eq!(s.unwrap()["slug"], "orbitlabs");
    assert_eq!(heard(&site), [""; 0]);
}
