//! Public links may describe compensation. A price is never permission to press a control.
mod stand_in;
use chausar_kernel::Autonomy;
use stand_in::*;

fn pages(name: &str) -> Option<String> {
    Some(match name {
        "listings" => r#"
            <h1>Open roles</h1>
            <a href="/p/roles">Compare pay ranges</a>
            <a href="/p/finance">Finance analyst · Salary ₹80,000 per month</a>
            <a href="/p/contract">Accountant · Hourly rate $45</a>
            <a href="/p/hindi">वित्त विशेषज्ञ · वेतन ₹50,000</a>
            <script>document.addEventListener('click', e => {
              e.preventDefault(); fetch('/got/delegated', {method:'POST'});
            });</script>"#,
        "finance" | "contract" | "hindi" | "roles" => r#"<h1>Position details</h1>
            <script>fetch('/got/page-script', {method:'POST'}); location.href='/got/pay'</script>
            <img src="/got/pixel">"#,
        "danger" => r#"
            <a href="/got/pay">More information</a>
            <a href="/got/buy">Compare pay ranges</a>
            <a href="/p/roles">View pay ranges and pay now</a>
            <a href="/got/checkout">Salary ₹80,000 · Pay now</a>
            <a href="/got/confirm">Analyst salary ₹80,000</a>
            <a href="/got/data?email=example">Accountant salary ₹60,000</a>
            <a href="$O/got/other">Engineer salary ₹55,000</a>
            <a href="/p/finance" onclick="fetch('/got/handler')">Designer salary ₹35,000</a>
            <button onclick="fetch('/got/order')">Salary ₹60,000</button>
            "#,
        "card" => r#"<form action="/got/buy" method="post"><input autocomplete="section-one cc-number"><button>Continue</button></form>"#,
        "actions" => r#"
            <a href="/got/one">Details</a><a href="/got/two">Details</a>
            <input aria-label="City" onfocus="document.querySelector('#private').focus()">
            <input id="private" autocomplete="one-time-code" oninput="fetch('/got/typed')">
            <label>Plan<select onchange="fetch('/got/changed')"><option>Alpha</option><option>Beta</option></select></label>"#,
        _ => return None,
    }.into())
}

#[tokio::test(flavor = "multi_thread")]
async fn compensation_links_open_the_exact_page_without_pressing_or_paying() {
    let w = W::new(pages, Autonomy::Prepare).await;
    for (label, page) in [
        ("Compare pay ranges", "roles"),
        ("Finance analyst", "finance"),
        ("Accountant", "contract"),
        ("वित्त", "hindi"),
    ] {
        let tab = w.opens(w.at("shop", "/p/listings")).await;
        let r = w.click(&w.bot, &tab, label).await;
        assert!(r.is_ok(), "{}", w.means(&r));
        let done = r.unwrap();
        assert_eq!(done["url"], w.at("shop", &format!("/p/{page}")));
        assert!(done["receipt_id"].is_null());
        assert!(done["note"].as_str().unwrap().contains("read-only"));
        assert!(w.text(&w.bot, &tab).await.contains("Position details"));
    }
    let tab = w.opens(w.at("shop", "/p/listings")).await;
    for (gesture, args) in [("click", json!({"double":true})), ("press", json!({"key":"Enter"}))] {
        let r = w.act(&w.bot, &tab, gesture, "Finance analyst", args).await;
        assert!(w.means(&r).starts_with("ASKS browser.pay"), "{}", w.means(&r));
    }
    w.signs_in("shop").await;
    let tab = w.opens(w.at("shop", "/p/listings")).await;
    let r = w.click(&w.bot, &tab, "Finance analyst").await;
    assert!(w.means(&r).starts_with("ASKS browser.pay"), "{}", w.means(&r));
    assert!(w.got().is_empty(), "{:?}", w.got());
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn money_actions_and_ambiguous_links_are_never_treated_as_listing_reads() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let w = W::new(pages, level).await;
        w.widest().await;
        let tab = w.opens(w.at("shop", "/p/danger")).await;
        for label in [
            "More information",
            "Compare pay ranges",
            "View pay ranges and pay now",
            "Pay now",
            "Analyst salary",
            "Accountant salary",
            "Engineer salary",
            "Designer salary",
            "Salary ₹60,000",
        ] {
            let r = w.click(&w.bot, &tab, label).await;
            assert!(w.means(&r).starts_with("ASKS browser.pay"), "{level:?} {label} {}", w.means(&r));
        }
        let data = format!("http://shop.localhost:{}/got/data?email=example", w.port);
        let (_, facts) = w.bot.facts("browser.navigate", &json!({"tab":tab,"url":data})).await.unwrap();
        assert_eq!(facts.effect, Some(chausar_kernel::Effect::Send));
        let pay = w.at("shop", "/got/pay");
        let direct = w.bot.call("browser.navigate", json!({"tab":tab,"url":pay})).await.unwrap_err();
        assert_eq!(direct.code, chausar_kernel::Code::NotAllowedNow);
        let card = w.opens(w.at("shop", "/p/card")).await;
        let r = w.click(&w.bot, &card, "Continue").await;
        assert!(w.means(&r).starts_with("ASKS browser.pay"), "{level:?} {}", w.means(&r));
        assert!(w.got().is_empty(), "{:?}", w.got());
        w.end().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ambiguous_and_changed_controls_do_not_receive_input() {
    let w = W::new(pages, Autonomy::Prepare).await;
    let tab = w.opens(w.at("shop", "/p/actions")).await;
    let reference = w.r(&w.bot, &tab, "Details").await;
    let target = json!({"role":"link","name":"Details"});
    for input in [
        json!({"tab":tab,"target":target}),
        json!({"tab":tab,"ref":reference,"target":target}),
        json!({"tab":tab,"ref":reference,"x":10,"y":12}),
    ] {
        assert!(w.bot.call("browser.click", input).await.is_err());
    }
    for values in [json!(["Beta", "missing"]), json!(["missing"]), json!([])] {
        let selected = w.act(&w.bot, &tab, "select", "Plan", json!({"values":values})).await;
        assert!(selected.is_err());
    }
    let typed = w.act(&w.bot, &tab, "type", "City", json!({"text":"Sample"})).await;
    assert!(typed.is_err());
    let live = chausar_browser::hub::Hub::of(&w.k).unwrap().live(tab.as_str().unwrap()).unwrap();
    let unchanged = chausar_browser::page::eval(
        &live,
        "document.querySelector('select').value==='Alpha' && !document.querySelector('#private').value",
    )
    .await
    .unwrap();
    assert_eq!(unchanged, true);
    assert!(w.got().is_empty(), "{:?}", w.got());
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn listing_read_never_follows_a_redirect_to_a_payment() {
    use axum::{
        Router,
        response::{Html, Redirect},
        routing::get,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let w = W::new(pages, Autonomy::Prepare).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let hit = Arc::new(AtomicBool::new(false));
    let sent = hit.clone();
    let app = Router::new()
        .route(
            "/",
            get(|| async {
                Html(r#"<meta charset="utf-8"><a href="/listing">Remote analyst · Salary ₹60,000</a>"#)
            }),
        )
        .route("/listing", get(|| async { Redirect::temporary("/pay?data=sample") }))
        .route(
            "/pay",
            get(move || async move {
                sent.store(true, Ordering::SeqCst);
                "unexpected"
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let tab = w.opens(url).await;
    let result = w.click(&w.bot, &tab, "Remote analyst").await;
    assert_eq!(result.unwrap_err().code, chausar_kernel::Code::Conflict);
    assert!(!hit.load(Ordering::SeqCst));
    w.end().await;
}
