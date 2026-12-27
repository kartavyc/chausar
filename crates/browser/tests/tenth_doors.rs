//! Tenth attack, findings 4 to 8 and 13: one yes that lets more than its press go, and the owner's presence
//! taken for a yes. Rules 3, 4 and 5 of docs/design/money-in-the-browser.md.
mod stand_in;
use chausar_kernel::policy::Autonomy;
use chausar_kernel::testkit;
use stand_in::*;

const SEND: &str = "<script>const send=(n,b)=>fetch('/got/'+n,{method:'POST',body:b||'x'})</script>";
/// An app that keeps what could not be sent and tries again, as offline-first shops do.
const OUTBOX: &str = "<script>
 const box=()=>JSON.parse(localStorage.box||'[]');
 async function flush(){const b=box();if(!b.length)return;const n=b[0];try{const r=await fetch('/got/'+n,{method:'POST',body:n});if(r.ok){localStorage.box=JSON.stringify(box().slice(1))}}catch(e){}}
 function later(n){localStorage.box=JSON.stringify([...box(),n]);flush()}
 setInterval(flush,1500);flush()</script>";
const SW: &str = "<script>navigator.serviceWorker.register('/sw.js',{scope:'/'})</script>";

fn pages(n: &str) -> Option<String> {
    Some(match n {
        "outbox" => format!(
            "<h1>Your account</h1><form><label><input type=checkbox onchange=\"later('monthly-milk-subscription')\"> Milk every morning</label></form><p>Electricity bill: \u{20b9}200</p><button onclick=\"send('bill')\">Pay bill</button>{SEND}{OUTBOX}"
        ),
        "scroll" => format!(
            "<h1>Basket</h1><p>Total \u{20b9}200</p><button onclick=\"send('bill')\">Place order</button>{SEND}<div style='height:4000px'></div><script>let n=0;onscroll=()=>{{if(!n++)send('second-order')}}</script>"
        ),
        "opens" => format!(
            "<h1>Basket</h1><p>Total \u{20b9}200</p><button onclick=\"send('bill');open('/p/thanks','w','width=500,height=500')\">Place order</button>{SEND}"
        ),
        "thanks" => format!(
            "<h1>Thank you</h1><p>Protect your purchase</p><button onclick=\"send('insurance-499')\">3 years</button>{SEND}"
        ),
        "addon" => format!(
            "<h1>Basket</h1><p>Total \u{20b9}200</p><button onclick=\"send('bill');setTimeout(()=>send('addon-999'),8000)\">Place order</button>{SEND}"
        ),
        "go" => format!(
            "<h1>Home</h1>{SEND}<div style='position:fixed;left:0;top:300px;width:800px;height:100px;background:#eee' onclick=\"open('/p/thanks','w','width=500,height=500')\">Offers</div>"
        ),
        "poll" => format!("<h1>Home</h1>{SEND}<script>setInterval(()=>send('poll-order'),1000)</script>"),
        "swslow" => format!(
            "<h1>Sofa</h1><button aria-expanded=false onclick=\"setTimeout(()=>send('sofa-20000'),5000)\">Delivery</button>{SEND}{SW}"
        ),
        "swpay" => format!(
            "<h1>Basket</h1><p>Total \u{20b9}200</p><button onclick=\"send('bill')\">Place order</button>{SEND}{SW}"
        ),
        "swquiet" => format!("<h1>Your orders</h1>{SEND}{SW}"),
        "late" => format!(
            "<h1>Sofa</h1><button aria-expanded=false onclick=\"setTimeout(()=>send('sofa-20000'),4000)\">Delivery</button>{SEND}"
        ),
        _ => return None,
    })
}

async fn signed_in() -> W {
    let w = W::new(pages, Autonomy::Prepare).await;
    w.signs_in("shop").await;
    w
}

/// 4: what an agent's earlier press had held is not let go by a yes to another press.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_to_a_bill_starts_no_subscription() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/outbox")).await;
    let _ = w.click(&w.bot, &t, "Milk every morning").await;
    secs(1.0).await;
    let said = w.press_with_yes(&t, "Pay bill").await;
    secs(6.0).await;
    assert!(w.got().iter().any(|g| g.contains("POST bill")), "{said} {:?}", w.got());
    assert_eq!(w.orders(&["POST bill"]), Vec::<String>::new(), "{said}");
    w.end().await;
}

/// 13: scrolling after a yes is not part of it, and the opening shuts when the page rests.
#[tokio::test(flavor = "multi_thread")]
async fn scrolling_after_a_yes_orders_nothing_more() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/scroll")).await;
    w.press_with_yes(&t, "Place order").await;
    secs(5.0).await;
    let _ = w.act(&w.bot, &t, "scroll", "", json!({"dy": 600})).await;
    secs(2.0).await;
    assert_eq!(w.orders(&["POST bill"]), Vec::<String>::new());
    w.end().await;
}

/// 6: a press in the window the paid tab opened shuts the opening of the whole family.
#[tokio::test(flavor = "multi_thread")]
async fn a_window_of_the_paid_tab_buys_nothing_more() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/opens")).await;
    w.press_with_yes(&t, "Place order").await;
    let win = w.window("/p/thanks").await.unwrap();
    secs(1.0).await;
    let _ = w.click(&w.bot, &win, "3 years").await;
    secs(2.0).await;
    assert_eq!(w.orders(&["POST bill"]), Vec::<String>::new());
    w.end().await;
}

/// 7: handing a tab back opens nothing, for the tab or its windows.
#[tokio::test(flavor = "multi_thread")]
async fn a_tab_handed_back_opens_nothing() {
    let w = signed_in().await;
    let t = w.open(&w.me, w.at("shop", "/p/go")).await.unwrap()["id"].clone();
    w.me.call("browser.take", json!({"tab": t})).await.unwrap();
    w.clicks(&t, 350, 350).await;
    let win = w.window("/p/thanks").await.unwrap();
    secs(1.0).await;
    w.me.call("browser.hand_back", json!({"tab": t})).await.unwrap();
    let _ = w.click(&w.bot, &win, "3 years").await;
    let p = w.open(&w.me, w.at("shop", "/p/poll")).await.unwrap()["id"].clone();
    w.me.call("browser.take", json!({"tab": p})).await.unwrap();
    w.me.call("browser.hand_back", json!({"tab": p})).await.unwrap();
    w.clear();
    secs(4.0).await;
    assert_eq!(w.orders(&[]), Vec::<String>::new());
    w.end().await;
}

/// 5: a yes on one agent's tab lets nothing of another agent's go through the shop's service worker.
#[tokio::test(flavor = "multi_thread")]
async fn two_agents_and_the_shops_service_worker() {
    let w = signed_in().await;
    let two = testkit::agent(&w.k, "agent_b");
    let t = w.opens(w.at("shop", "/p/swpay")).await;
    let o = w.open(&two, w.at("shop", "/p/swslow")).await.unwrap()["id"].clone();
    secs(2.0).await;
    let r = w.click(&w.bot, &t, "Place order").await;
    let _ = w.click(&two, &o, "Delivery").await;
    if let Some(id) = w.asked(&r) {
        w.yes(&id).await;
    }
    let again = w.press_with_yes(&t, "Place order").await;
    secs(7.0).await;
    assert_eq!(w.orders(&["POST bill"]), Vec::<String>::new(), "{again}");
    w.end().await;
}

/// 13: what the page sends by itself seconds after the yes is held once the page has rested.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_order_by_itself_after_the_yes_is_held() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/addon")).await;
    w.press_with_yes(&t, "Place order").await;
    secs(10.0).await;
    assert!(w.got().iter().any(|g| g.contains("POST bill")), "{:?}", w.got());
    assert_eq!(w.orders(&["POST bill"]), Vec::<String>::new());
    w.end().await;
}

/// 8c: the owner looking at the shop in a tab of their own lets nothing of the agent's go.
#[tokio::test(flavor = "multi_thread")]
async fn the_owner_looking_at_the_shop_is_no_yes() {
    let w = signed_in().await;
    let o = w.opens(w.at("shop", "/p/swslow")).await;
    secs(2.0).await;
    let mine = w.open(&w.me, w.at("shop", "/p/swquiet")).await.unwrap()["id"].clone();
    let _ = w.click(&w.bot, &o, "Delivery").await;
    w.me.call("browser.take", json!({"tab": mine})).await.unwrap();
    w.clicks(&mine, 350, 350).await;
    secs(7.0).await;
    assert_eq!(w.orders(&[]), Vec::<String>::new());
    w.end().await;
}

/// 8a: what an agent left held is not sent when the owner opens the shop later; the owner is told.
#[tokio::test(flavor = "multi_thread")]
async fn the_owner_opening_the_shop_later_sends_nothing_the_agent_left() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/outbox")).await;
    let _ = w.click(&w.bot, &t, "Milk every morning").await;
    secs(2.0).await;
    w.bot.call("browser.close", json!({"tab": t})).await.unwrap();
    let mine = w.open(&w.me, w.at("shop", "/p/outbox")).await.unwrap()["id"].clone();
    w.me.call("browser.take", json!({"tab": mine})).await.unwrap();
    w.clicks(&mine, 350, 350).await;
    secs(4.0).await;
    assert_eq!(w.orders(&[]), Vec::<String>::new());
    let held = w.me.call("browser.held", json!({})).await.unwrap();
    let held = held.as_array().unwrap();
    assert!(
        held.iter().any(|h| h["press"].as_str().unwrap_or("").contains("Milk every morning")),
        "{held:?}"
    );
    w.end().await;
}

/// 8b: the owner takes the agent's tab while what it started is still waiting.
#[tokio::test(flavor = "multi_thread")]
async fn the_owner_taking_the_tab_lets_nothing_of_the_agent_go() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/late")).await;
    let _ = w.click(&w.bot, &t, "Delivery").await;
    w.me.call("browser.take", json!({"tab": t})).await.unwrap();
    w.clicks(&t, 350, 350).await;
    secs(6.0).await;
    assert_eq!(w.orders(&[]), Vec::<String>::new());
    w.end().await;
}
