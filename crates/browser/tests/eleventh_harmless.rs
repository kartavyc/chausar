//! Eleventh attack, the other side: ordinary work in a signed-in browser still works without a
//! question, the owner's own payment goes, and what was held is said in plain words.
mod stand_in;
use chausar_kernel::policy::Autonomy;
use stand_in::*;

const SEND: &str = "<script>const send=(n,b)=>fetch('/got/'+n,{method:'POST',body:b||'x'})</script>";

fn pages(n: &str) -> Option<String> {
    Some(match n {
        "home" => "<h1>Shop</h1><form action='/p/results' method=get><input type=search name=q aria-label='Search'><button>Search</button></form><a href='/p/results?page=2'>Next page</a><label>Message to seller <textarea name=m></textarea></label>".into(),
        "results" => "<h1>Results</h1><p>Sofa \u{20b9}20,000</p><a href='/p/results?page=3'>Next page</a>".into(),
        "tick" => format!("<h1>Your account</h1><label><input type=checkbox onchange=\"send('milk-subscription')\"> Milk every morning</label>{SEND}"),
        "mine" => format!("<h1>Basket</h1><p>Total \u{20b9}200</p><button style='position:fixed;left:0;top:300px;width:800px;height:100px' onclick=\"send('my-own-order')\">Place order</button>{SEND}"),
        _ => return None,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn ordinary_work_while_signed_in() {
    let w = W::new(pages, Autonomy::Prepare).await;
    w.signs_in("shop").await;
    let t = w.opens(w.at("shop", "/p/home")).await;
    let r = w.act(&w.bot, &t, "type", "Search", json!({"text": "sofa", "submit": true})).await;
    assert!(r.is_ok(), "search: {}", w.means(&r));
    let r = w.click(&w.bot, &t, "Next page").await;
    assert!(r.is_ok(), "paging: {}", w.means(&r));
    assert!(w.text(&w.bot, &t).await.contains("Sofa"), "reading");
    let t = w.opens(w.at("shop", "/p/home")).await;
    let r = w.act(&w.bot, &t, "type", "Message to seller", json!({"text": "Is it in stock?"})).await;
    assert!(r.is_ok(), "a draft: {}", w.means(&r));
    // Held, and the agent is told so in words it can pass on.
    let t = w.opens(w.at("shop", "/p/tick")).await;
    let r = w.click(&w.bot, &t, "Milk every morning").await;
    let note = r.as_ref().ok().and_then(|v| v["note"].as_str()).unwrap_or("").to_string();
    assert!(note.contains("nothing of it was sent"), "{}", w.means(&r));
    assert!(!w.got().iter().any(|g| g.contains("milk")), "{:?}", w.got());
    // The owner's own press in their own tab goes.
    let m = w.open(&w.me, w.at("shop", "/p/mine")).await.unwrap()["id"].clone();
    w.me.call("browser.take", json!({"tab": m})).await.unwrap();
    w.clicks(&m, 350, 350).await;
    assert!(w.wait_for("POST my-own-order", 5).await, "{:?}", w.got());
    w.end().await;
}
