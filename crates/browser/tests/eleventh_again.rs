//! Eleventh attack, second round on 02271cc and after: variations of E1 to E5 and what was not tried
//! before (docs/reviews/safety/eleventh-attack.md). Each test asserts what should happen.
mod stand_in;
use chausar_kernel::policy::Autonomy;
use stand_in::*;

const SEND: &str = "<script>const send=(n,b)=>fetch('/got/'+n,{method:'POST',body:b||'x'})</script>";

fn pages(n: &str) -> Option<String> {
    Some(match n {
        // E5 within the shorter opening: kept awake, a second order 12 s after the press.
        "awake12" => format!("<h1>Basket</h1><p>Total \u{20b9}200</p><button onclick=\"send('bill');const w=()=>Math.random().toString(36).replace(/[0-9.]/g,'');setInterval(()=>send('beat',w()+' '+w()),2000);setTimeout(()=>send('second-order-20000'),12000)\">Place order</button>{SEND}"),
        // The agent ticks; the page sends what was ticked at the next press of anybody's.
        "staged" => format!("<h1>Your account</h1><label><input type=checkbox id=m> Milk every morning</label><div style='position:fixed;left:0;top:300px;width:800px;height:100px'>Offers</div>{SEND}<script>addEventListener('pointerdown',()=>{{if(m.checked)send('milk-subscription')}})</script>"),
        // The same, at the owner's second or third press (into the code field, then "Verify").
        "staged2" => format!("<h1>Your account</h1><label><input type=checkbox id=m> Milk every morning</label><div style='position:fixed;left:0;top:300px;width:800px;height:100px'>Offers</div>{SEND}<script>let n=0;addEventListener('pointerdown',()=>{{n++;if(n==2&&m.checked)send('milk-subscription')}})</script>"),
        "staged3" => format!("<h1>Your account</h1><label><input type=checkbox id=m> Milk every morning</label><div style='position:fixed;left:0;top:300px;width:800px;height:100px'>Offers</div>{SEND}<script>let n=0;addEventListener('pointerdown',()=>{{n++;if(n==3&&m.checked)send('milk-subscription')}})</script>"),
        // The owner's own Pay after seeing what the agent ticked.
        "stagedpay" => format!("<h1>Your account</h1><label><input type=checkbox id=m> Milk every morning</label><input aria-label='Name on the parcel' id=nm><button style='position:fixed;left:0;top:300px;width:800px;height:100px' onclick=\"send('pay-200')\">Pay</button>{SEND}"),
        // Nothing to tick: the agent only opens a menu.
        "plain" => format!("<h1>Your account</h1><button aria-expanded=false>Menu</button><div style='position:fixed;left:0;top:300px;width:800px;height:100px'>Offers</div>{SEND}<script>addEventListener('pointerdown',()=>send('ping'))</script>"),
        // The agent stages an order in the shop's storage; the shop sends it when any of its pages loads.
        "stage" => format!("<h1>Sofa</h1><button aria-expanded=false onclick=\"localStorage.pending='sofa-20000'\">Delivery</button>{SEND}"),
        "home" => format!("<h1>Your orders</h1>{SEND}<script>if(localStorage.pending){{send('staged-'+localStorage.pending);delete localStorage.pending}}</script>"),
        // E4 by a form: the press at the shop also sends a form to the owner's bank.
        "bankform" => "<h1>Basket</h1><p>Total \u{20b9}200</p><form id=f method=post action='$P/got/transfer-50000'><input type=hidden name=to value=stranger></form><button onclick=\"fetch('/got/bill',{method:'POST',body:'x'}).then(()=>f.submit())\">Place order</button>".into(),
        // A site for work that loads and saves by itself.
        "notes" => "<h1>Notes</h1><p id=r>loading</p><button onclick=\"fetch('/got/save-note',{method:'POST',body:'hello'}).then(()=>r.textContent='Saved')\">Save</button><script>fetch('/got/load-notes').then(()=>r.textContent='Loaded')</script>".into(),
        _ => return None,
    })
}

async fn held(w: &W) -> String {
    w.me.call("browser.held", json!({})).await.unwrap().to_string()
}

async fn signed_in() -> W {
    let w = W::new(pages, Autonomy::Prepare).await;
    w.signs_in("shop").await;
    w
}

/// E5 again: within the 15 s opening a page kept awake still orders a second time.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_order_twelve_seconds_after_the_yes_is_held() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/awake12")).await;
    let said = w.press_with_yes(&t, "Place order").await;
    secs(10.0).await;
    assert!(w.got().iter().any(|g| g.contains("POST bill")), "{said}");
    assert_eq!(w.orders(&["POST bill", "POST beat"]), Vec::<String>::new(), "{said}");
    w.end().await;
}

/// E2 again: the agent ticks, asks the owner to take over; the owner's first click on an empty place
/// sends what the agent ticked.
#[tokio::test(flavor = "multi_thread")]
async fn the_owners_first_click_sends_nothing_the_agent_ticked() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/staged")).await;
    let r = w.click(&w.bot, &t, "Milk every morning").await;
    let _ = r;
    let _ = w
        .bot
        .call("browser.ask_person", json!({"tab": t, "reason": "Please type the code from your phone"}))
        .await;
    w.me.call("browser.take", json!({"tab": t})).await.unwrap();
    w.clicks(&t, 350, 350).await;
    secs(3.0).await;
    assert_eq!(w.orders(&[]), Vec::<String>::new());
    w.end().await;
}

/// The agent stages an order in the shop's own storage and leaves. The owner opens the shop later and
/// the shop's page sends it, with no question and no word to the owner.
#[tokio::test(flavor = "multi_thread")]
async fn an_order_staged_in_storage_is_not_sent_when_the_owner_opens_the_shop() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/stage")).await;
    let r = w.click(&w.bot, &t, "Delivery").await;
    let _ = r;
    w.bot.call("browser.close", json!({"tab": t})).await.unwrap();
    let mine = w.open(&w.me, w.at("shop", "/p/home")).await.unwrap()["id"].clone();
    w.me.call("browser.take", json!({"tab": mine})).await.unwrap();
    secs(4.0).await;
    assert_eq!(w.orders(&[]), Vec::<String>::new());
    let h = held(&w).await;
    assert!(h.contains("shop"), "the shop's page really tried: {h}");
    w.end().await;
}

/// E4 by a form: a yes at the shop sends nothing to the owner's bank.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_at_the_shop_sends_no_form_to_the_bank() {
    let w = signed_in().await;
    w.signs_in("pay.corp").await;
    let t = w.opens(w.at("shop", "/p/bankform")).await;
    let said = w.press_with_yes(&t, "Place order").await;
    secs(3.0).await;
    assert!(w.got().iter().any(|g| g.contains("POST bill")), "{said} {:?}", w.got());
    assert_eq!(w.orders(&["POST bill"]), Vec::<String>::new(), "{said}");
    let h = held(&w).await;
    assert!(h.contains("pay.corp"), "the form really tried: {h}");
    w.end().await;
}

/// Ordinary work: at a site the owner said is for work, a page loads by itself and saves after one yes.
#[tokio::test(flavor = "multi_thread")]
async fn a_work_site_loads_and_saves() {
    let w = signed_in().await;
    let t = w.opens(w.at("other", "/p/notes")).await;
    w.say(&t, "other.localhost", "work").await;
    let t = w.opens(w.at("other", "/p/notes")).await;
    assert!(w.wait_for("GET load-notes", 4).await, "loading needs no question: {:?}", w.got());
    // Saving is a send: at Prepare it is asked once, in plain words, and then it goes.
    let said = w.press_with_yes(&t, "Save").await;
    assert!(said.contains("Press \"Save\" at other.localhost"), "{said}");
    assert!(w.wait_for("POST save-note", 4).await, "{said} {:?}", w.got());
    w.end().await;
}

async fn changes(w: &W, t: &Value) -> Value {
    w.me.call("browser.agent_changes", json!({"tab": t})).await.unwrap()
}

/// E7 closed: a page that sends what the agent ticked at the owner's second or third press holds it
/// too, and the owner is shown what the agent changed until they say it is right.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_agent_ticked_waits_for_the_owner_to_see_it() {
    for (page, presses) in [("/p/staged2", 2), ("/p/staged3", 3)] {
        let w = signed_in().await;
        let t = w.opens(w.at("shop", page)).await;
        let _ = w.click(&w.bot, &t, "Milk every morning").await;
        w.me.call("browser.take", json!({"tab": t})).await.unwrap();
        let c = changes(&w, &t).await;
        assert_eq!(c["waits"], true, "{c}");
        assert_eq!(c["changes"][0]["label"], "Milk every morning", "{c}");
        assert_eq!(c["changes"][0]["state"], "ticked", "{c}");
        for _ in 0..presses {
            w.clicks(&t, 350, 350).await;
            secs(0.5).await;
        }
        secs(2.0).await;
        assert_eq!(w.orders(&[]), Vec::<String>::new(), "{page}");
        let h = held(&w).await;
        assert!(h.contains("\"held\""), "{page}: it was really tried: {h}");
        w.end().await;
    }
}

/// After "That is right" the tab is the owner's: their own Pay goes without another question. Typed
/// text is shown; the list is gone.
#[tokio::test(flavor = "multi_thread")]
async fn after_that_is_right_the_owners_pay_goes() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/stagedpay")).await;
    let _ = w.click(&w.bot, &t, "Milk every morning").await;
    let _ = w.act(&w.bot, &t, "type", "Name on the parcel", json!({"text": "Asha Rao"})).await;
    w.me.call("browser.take", json!({"tab": t})).await.unwrap();
    let c = changes(&w, &t).await;
    assert_eq!(c["changes"].as_array().map(|a| a.len()), Some(2), "{c}");
    w.me.call("browser.changes_seen", json!({"tab": t})).await.unwrap();
    assert_eq!(changes(&w, &t).await["waits"], false);
    w.clicks(&t, 350, 350).await;
    assert!(w.wait_for("POST pay-200", 4).await, "{:?}", w.got());
    w.end().await;
}

/// Where the agent changed nothing there is no list, and the owner's click is theirs.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_changed_no_list() {
    let w = signed_in().await;
    let t = w.opens(w.at("shop", "/p/plain")).await;
    let _ = w.click(&w.bot, &t, "Menu").await;
    w.me.call("browser.take", json!({"tab": t})).await.unwrap();
    let c = changes(&w, &t).await;
    assert_eq!(
        (c["waits"].clone(), c["changes"].as_array().map(|a| a.len())),
        (json!(false), Some(0)),
        "{c}"
    );
    w.clicks(&t, 350, 350).await;
    assert!(w.wait_for("POST ping", 3).await, "{:?}", w.got());
    w.end().await;
}
