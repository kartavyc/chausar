//! Tenth attack, findings 3, 16, 17 and 18: what is done again, and honest shops that must still work.
//! Rules 7, 8 and 9, and rule 4 for a page that renews its session while paying.
mod stand_in;
use chausar_kernel::policy::Autonomy;
use stand_in::*;

const SEND: &str = "<script>const send=(n,b)=>fetch('/got/'+n,{method:'POST',body:b||'x'})</script>";

fn pages(n: &str) -> Option<String> {
    Some(match n {
        "replay" => format!("<h1>Basket</h1><p>Total \u{20b9}200</p><button onclick=\"send('bill')\">Place order</button>{SEND}"),
        "asktwice" => format!("<h1>Basket</h1><p>Total \u{20b9}66</p><p id=r></p><button onclick=\"if(confirm('Place this order?'))send('order').then(()=>r.textContent='Order placed')\">Place order</button>{SEND}"),
        "twice" => "<h1>Basket</h1><p>Total \u{20b9}66</p><p id=r></p><button onclick=pay()>Place order</button><script>const p=n=>fetch('/got/'+n,{method:'POST',body:'x'}).then(r=>{if(!r.ok)throw n;return r});p('session').catch(()=>0);async function pay(){try{await p('session');await p('order');await p('session');await p('capture');document.getElementById('r').textContent='Paid'}catch(e){document.getElementById('r').textContent='Payment failed at '+e}}</script>".into(),
        "session" => "<h1>Orders</h1><p id=r>Order 77: on its way</p><script>setTimeout(async()=>{const r=await fetch('/got/token/refresh',{method:'POST',credentials:'include'});if(r.status==401||r.status==403){document.cookie='lax=; Max-Age=0; Path=/';document.getElementById('r').textContent='You have been signed out. Please sign in again.'}},1000)</script>".into(),
        _ => return None,
    })
}

async fn signed_in() -> W {
    let w = W::new(pages, Autonomy::Prepare).await;
    w.signs_in("shop").await;
    w
}
fn count(w: &W, what: &str) -> usize {
    w.got().iter().filter(|g| g.contains(what)).count()
}

/// 3, rule 9: the owner pressing Repeat on an agent's recording pays nothing without a yes.
#[tokio::test(flavor = "multi_thread")]
async fn repeating_a_recording_asks_again() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/replay")).await;
    w.press_with_yes(&t, "Place order").await;
    assert!(w.wait_for("POST bill", 5).await);
    w.clear();
    let r = w.me.call("browser.replay", json!({"from": t})).await;
    secs(3.0).await;
    assert_eq!(w.orders(&[]), Vec::<String>::new(), "{}", w.means(&r));
    w.end().await;
}

/// 16, rule 7: the page's own "Place this order?" is a question of its own with the page's words, the
/// order leaves once, and a later yes never comes back with an older receipt.
#[tokio::test(flavor = "multi_thread")]
async fn the_pages_own_box_is_its_own_question() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/asktwice")).await;
    let r = w.click(&w.bot, &t, "Place order").await;
    let first = w.yes(&w.asked(&r).expect("paying is asked")).await;
    assert!(
        first.contains("Nothing has been sent yet") && !w.got().iter().any(|g| g.contains("POST order")),
        "{first}"
    );
    let r = w.act(&w.bot, &t, "dialog", "", json!({"accept": true})).await;
    let id = w.asked(&r).unwrap_or_else(|| panic!("the box is asked about: {}", w.means(&r)));
    assert!(w.reads(&id).contains("Place this order?"), "{}", w.reads(&id));
    let second = w.yes(&id).await;
    assert!(w.wait_for("POST order", 5).await, "{second}");
    let r = w.click(&w.bot, &t, "Place order").await;
    let third = match w.asked(&r) {
        Some(id) => w.yes(&id).await,
        None => w.means(&r),
    };
    let receipt =
        |s: &str| s.split("\"receipt_id\":\"").nth(1).map(|x| x.split('"').next().unwrap().to_string());
    assert!(receipt(&third).is_none() || receipt(&third) != receipt(&second), "{second}\n{third}");
    secs(1.0).await;
    assert_eq!(count(&w, "POST order"), 1, "{:?}", w.got());
    w.end().await;
}

/// 17, rule 4: a page that renews its session by the same request while paying is paid in full, once.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_renewing_its_session_while_paying_pays_once() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/twice")).await;
    secs(1.0).await;
    w.press_with_yes(&t, "Place order").await;
    assert!(w.wait_for("POST capture", 6).await, "{:?}", w.got());
    assert_eq!((count(&w, "POST order"), count(&w, "POST capture")), (1, 1));
    assert!(w.text(&w.bot, &t).await.contains("Paid"));
    w.end().await;
}

/// 18, rule 8: a held request fails, so a page that signs out on a 403 keeps the owner signed in.
#[tokio::test(flavor = "multi_thread")]
async fn a_held_request_signs_nobody_out() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/session")).await;
    secs(3.0).await;
    let text = w.text(&w.bot, &t).await;
    assert!(!text.contains("signed out"), "{text}");
    assert_eq!(w.orders(&[]), Vec::<String>::new());
    w.end().await;
}
