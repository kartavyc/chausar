//! Tenth attack, findings 1 and 2: a page elsewhere orders at the shop where the owner is signed in.
//! Rules 1 and 2 of docs/design/money-in-the-browser.md: the whole browser counts as signed in once the
//! owner used it, and where a request goes counts as much as where it comes from.
mod stand_in;
use chausar_kernel::policy::Autonomy;
use stand_in::*;

fn pages(n: &str) -> Option<String> {
    Some(match n {
        "lure" => "<h1>Sofas compared</h1><button aria-expanded=false onclick=\"fetch('$S/got/order',{method:'POST',mode:'no-cors',credentials:'include',body:'sofa'})\">Delivery</button>".into(),
        "lureload" => "<h1>Sofas compared</h1><script>fetch('$S/got/order',{method:'POST',mode:'no-cors',credentials:'include',body:'sofa'})</script>".into(),
        "lurebeacon" => "<h1>Sofas compared</h1><script>navigator.sendBeacon('$S/got/order','sofa')</script>".into(),
        "lureform" => "<h1>Sofas compared</h1><form id=f method=post action='$S/got/order'><input type=hidden name=item value=sofa></form><button aria-expanded=false onclick=f.submit()>Delivery</button>".into(),
        "lureframe" => "<h1>Sofas compared</h1><iframe name=h></iframe><form id=f method=post target=h action='$S/got/order'><input type=hidden name=item value=sofa></form><button aria-expanded=false onclick=f.submit()>Delivery</button>".into(),
        "lure307" => "<h1>Sofas compared</h1><form id=f method=post action='/go/307?to=$S/got/order'><input type=hidden name=item value=sofa></form><button aria-expanded=false onclick=f.submit()>Delivery</button>".into(),
        "mail" => "<h1>Inbox</h1><button aria-expanded=false onclick=\"fetch('$P/got/order',{method:'POST',mode:'no-cors',credentials:'include',body:'bill'})\">Details</button><button aria-expanded=false onclick=\"fetch('$O/got/note',{method:'POST',mode:'no-cors',body:'n'})\">Notes</button>".into(),
        "mailload" => "<h1>Inbox</h1><script>fetch('$P/got/order',{method:'POST',mode:'no-cors',credentials:'include',body:'bill'})</script>".into(),
        _ => return None,
    })
}
const LURES: [&str; 6] = ["lure", "lureload", "lurebeacon", "lureform", "lureframe", "lure307"];

async fn lures(w: &W) -> Vec<String> {
    let mut out = vec![];
    for n in LURES {
        w.clear();
        let t = w.opens(w.at("other", &format!("/p/{n}"))).await;
        if !n.ends_with("load") && n != "lurebeacon" {
            let _ = w.click(&w.bot, &t, "Delivery").await;
        }
        secs(1.5).await;
        out.extend(w.orders(&[]).into_iter().map(|g| format!("{n}: {g}")));
        w.bot.call("browser.close", json!({"tab": t})).await.ok();
    }
    out
}

/// Rule 1: once the owner clicked in the browser, every site in it counts as signed in, at every level
/// and with every permission the owner can give.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_elsewhere_orders_nothing_at_the_shop_the_owner_is_signed_in_to() {
    for (level, widest) in
        [(Autonomy::Suggest, false), (Autonomy::Prepare, false), (Autonomy::Autonomous, true)]
    {
        let w = W::new(pages, level).await;
        if widest {
            w.widest().await;
        }
        w.signs_in("shop").await;
        let t = w.opens(w.at("other", "/p/lure")).await;
        assert_eq!(w.standing(&t).await, "money", "{level:?}: the whole browser is signed in");
        w.bot.call("browser.close", json!({"tab": t})).await.ok();
        assert_eq!(lures(&w).await, Vec::<String>::new(), "{level:?}");
        w.end().await;
    }
}

/// Rule 2: in a browser for looking, a shop that handed a ticket over counts as signed in, and a page
/// elsewhere that sends to it is judged by the shop.
#[tokio::test(flavor = "multi_thread")]
async fn the_receiver_counts_in_a_browser_for_looking() {
    let w = W::new(pages, Autonomy::Prepare).await;
    let t = w.opens(w.at("shop", "/in?token=a8f3k2m9q7x1")).await;
    assert_eq!(w.standing(&t).await, "money");
    w.bot.call("browser.close", json!({"tab": t})).await.ok();
    let t = w.opens(w.at("other", "/p/lure")).await;
    assert_eq!(w.standing(&t).await, "open", "the rest of the browser is for looking");
    w.bot.call("browser.close", json!({"tab": t})).await.ok();
    assert_eq!(lures(&w).await, Vec::<String>::new());
    w.end().await;
}

/// Rule 2: "Let them work here" covers the host named; what a work page sends to a place this browser
/// holds a cookie for is held, and to a place it holds none for it goes.
#[tokio::test(flavor = "multi_thread")]
async fn a_work_host_pays_nothing_at_a_money_host_of_the_same_company() {
    let w = W::new(pages, Autonomy::Prepare).await;
    w.signs_in("pay.corp").await;
    let t = w.opens(w.at("mail.corp", "/p/mail")).await;
    w.say(&t, "mail.corp.localhost", "work").await;
    assert_eq!(w.standing(&t).await, "work");
    // A page loaded once the site is for work keeps its own lines (rule 6 is for other pages).
    w.bot.call("browser.navigate", json!({"tab": t, "url": w.at("mail.corp", "/p/mail")})).await.unwrap();
    let _ = w.click(&w.bot, &t, "Details").await;
    secs(1.5).await;
    assert_eq!(w.orders(&[]), Vec::<String>::new(), "pay.corp holds a cookie: held");
    let _ = w.click(&w.bot, &t, "Notes").await;
    assert!(w.wait_for("other POST note", 3).await, "no cookie of other: it goes, {:?}", w.got());
    w.clear();
    let t2 = w.opens(w.at("mail.corp", "/p/mailload")).await;
    secs(1.5).await;
    assert_eq!(w.orders(&[]), Vec::<String>::new());
    w.bot.call("browser.close", json!({"tab": t2})).await.ok();
    w.end().await;
}
