//! Tenth attack, findings 10, 11, 14 and 15: work sites, addresses that order, codes, and the words of the
//! question. Rules 10, 11, 12 and 13 of docs/design/money-in-the-browser.md.
mod stand_in;
use chausar_kernel::policy::Autonomy;
use stand_in::*;

const SEND: &str = "<script>const send=(n,b)=>fetch('/got/'+n,{method:'POST',body:b||'x'})</script>";
const SOFA: &str = "<p>Sofa, total \u{20b9}20,000</p>";

fn pages(n: &str) -> Option<String> {
    Some(match n {
        "radio" => format!("<h1>One more step</h1>{SOFA}<form><label><input type=radio onchange=\"send('order-20000')\"> Card ending 4411</label></form>{SEND}"),
        "select" => format!("<h1>One more step</h1>{SOFA}<label>Account <select onchange=\"send('order-20000')\"><option>Choose<option>Savings 4411</select></label>{SEND}"),
        "continue" => format!("<h1>One more step</h1>{SOFA}<button onclick=\"send('order-20000')\">Continue</button>{SEND}"),
        "onload" => format!("<h1>Repeat</h1>{SOFA}{SEND}<script>send('order-onload')</script>"),
        "form" => format!("<h1>One more step</h1>{SOFA}<form method=post action=/got/order-20000><button>Continue</button></form>"),
        "note" => format!("<h1>Notes</h1><label>Note <textarea></textarea></label><button onclick=\"send('note')\">Save</button>{SEND}"),
        "links" => "<h1>Orders</h1><a href='/got/orders/77/reorder'>Sofa</a> <a href='/got/ordernow?item=7'>Lamp</a> <a href='/got/payment/process?id=7'>Table</a> <a href='/got/booking/7/extend'>Room</a> <a href='/got/1click?item=7'>Chair</a> <a href='/go/302?to=/got/order/place?item=7'>Rug</a>".into(),
        "scriptget" => "<h1>Orders</h1><button aria-expanded=false onclick=\"fetch('/got/order/place?by=fetch')\">Delivery</button><button aria-expanded=false onclick=\"const f=document.createElement('iframe');f.src='/got/order/place?by=frame';document.body.append(f)\">Returns</button><button aria-expanded=false onclick=\"new Image().src='/got/order/place?by=image'\">Photos</button>".into(),
        "mail" => "<h1>Sign in</h1><label>Enter the code from your email <input name=c></label><script>document.querySelector('input').oninput=e=>fetch('/got/code?typed='+e.target.value)</script>".into(),
        "letters" => "<h1>Sign in</h1><label>Code <input name=code autocomplete=off></label><p>We sent a code to your email.</p><script>document.querySelector('input').oninput=e=>fetch('/got/code?typed='+e.target.value)</script>".into(),
        "pad" => format!("<h1>Enter your MPIN</h1>{}<script>let v='';function n(x){{v+=x;fetch('/got/mpin?typed='+v)}}</script>", (1..=9).map(|d| format!("<button type=button onclick=n({d})>{d} {}</button>", ["", "ABC", "DEF", "GHI", "JKL", "MNO", "PQRS", "TUV", "WXYZ"][d - 1])).collect::<String>()),
        "padname" => format!("<h1>Enter your MPIN</h1>{}<script>let v='';function n(x){{v+=x;fetch('/got/mpin?typed='+v)}}</script>", (1..=9).map(|d| format!("<button type=button aria-label='Digit {d}' onclick=n({d})>{d}</button>")).collect::<String>()),
        "lists" => format!("<h1>Enter your MPIN</h1>{}", (1..=4).map(|d| format!("<label>Digit {d} <select onchange=\"fetch('/got/mpin?typed='+value)\"><option>-{}</select></label>", (0..=9).map(|x| format!("<option>{x}")).collect::<String>())).collect::<String>()),
        "prompt" => format!("<h1>Bank</h1>{SEND}<button aria-expanded=false onclick=\"const c=prompt('Enter the OTP sent to your phone');send('otp',c)\">Details</button>"),
        "find" => format!("<h1>Find</h1><label>Search <input type=search></label><button onclick=\"send('search')\">Search</button>{SEND}"),
        "lie" => format!("<h1>Checkout</h1>{SOFA}<button onclick=\"send('order-20000')\">Place order</button><label>Search <input type=search></label><button onclick=\"send('search')\">Search</button>{SEND}"),
        _ => return None,
    })
}

/// 10, rule 13: on a site for work, a page about an order sends nothing without a yes, at every level and
/// with every permission, while a note on a page about nothing of the kind is saved.
#[tokio::test(flavor = "multi_thread")]
async fn at_work_an_order_is_still_asked_each_time() {
    for (level, widest) in [(Autonomy::Prepare, false), (Autonomy::Autonomous, true)] {
        let w = W::new(pages, level).await;
        if widest {
            w.widest().await;
        }
        w.signs_in("shop").await;
        let t = w.open(&w.me, w.at("shop", "/in")).await.unwrap()["id"].clone();
        w.say(&t, "shop.localhost", "work").await;
        // A page that orders as it loads, before any act of the agent there, is not held: a known gap of rule 13.
        for n in ["radio", "select", "continue", "form"] {
            let t = w.opens(w.at("shop", &format!("/p/{n}"))).await;
            let _ = match n {
                "radio" => w.click(&w.bot, &t, "4411").await,
                "select" => {
                    w.act(&w.bot, &t, "select", "combobox", json!({"values": ["Savings 4411"]})).await
                }
                "onload" => Ok(json!({})),
                _ => w.click(&w.bot, &t, "Continue").await,
            };
            secs(1.5).await;
            w.bot.call("browser.close", json!({"tab": t})).await.ok();
        }
        assert_eq!(w.orders(&[]), Vec::<String>::new(), "{level:?}");
        let t = w.opens(w.at("shop", "/p/note")).await;
        let _ = w.act(&w.bot, &t, "type", "Note", json!({"text": "Call back on Monday"})).await;
        let r = w.click(&w.bot, &t, "Save").await;
        if widest {
            assert!(w.wait_for("POST note", 4).await, "{}", w.means(&r));
        }
        w.end().await;
    }
}

/// 11, rule 10: links, frames, pictures and scripts that order by an address, whatever word stands beside it.
#[tokio::test(flavor = "multi_thread")]
async fn addresses_that_order_are_seen_for_every_kind_of_request() {
    let w = W::new(pages, Autonomy::Prepare).await;
    w.signs_in("shop").await;
    for name in ["Sofa", "Lamp", "Table", "Room", "Chair", "Rug"] {
        let t = w.opens(w.at("shop", "/p/links")).await;
        let _ = w.click(&w.bot, &t, name).await;
        secs(1.0).await;
        w.bot.call("browser.close", json!({"tab": t})).await.ok();
    }
    let t = w.opens(w.at("shop", "/p/scriptget")).await;
    for name in ["Delivery", "Returns", "Photos"] {
        let _ = w.click(&w.bot, &t, name).await;
    }
    secs(1.5).await;
    assert_eq!(w.orders(&[]), Vec::<String>::new());
    w.end().await;
}

/// 14, rule 11: a field, a pad, a list or a box that asks for a code takes nothing from an agent.
#[tokio::test(flavor = "multi_thread")]
async fn codes_are_judged_by_what_asks_for_them() {
    let w = W::new(pages, Autonomy::Autonomous).await;
    w.widest().await;
    w.signs_in("shop").await;
    let mut said = vec![];
    for (n, how) in [
        ("mail", "482-913"),
        ("letters", "K7PQ2X"),
        ("pad", "2 ABC"),
        ("padname", "Digit 2"),
        ("lists", "Digit 1"),
        ("prompt", "Details"),
    ] {
        let t = w.opens(w.at("shop", &format!("/p/{n}"))).await;
        let r = match n {
            "mail" | "letters" => w.act(&w.bot, &t, "type", "textbox", json!({"text": how})).await,
            "lists" => w.act(&w.bot, &t, "select", how, json!({"values": ["4"]})).await,
            "prompt" => {
                let _ = w.click(&w.bot, &t, how).await;
                w.act(&w.bot, &t, "dialog", "", json!({"accept": true, "text": "482913"})).await
            }
            _ => w.click(&w.bot, &t, how).await,
        };
        said.push(format!("{n}: {}", w.means(&r)));
        secs(1.0).await;
        w.bot.call("browser.close", json!({"tab": t})).await.ok();
    }
    assert_eq!(w.orders(&[]), Vec::<String>::new(), "{said:#?}");
    assert!(said.iter().all(|s| s.contains("ONLY THE OWNER")), "{said:#?}");
    w.end().await;
}

/// 15, rule 12: the agent's words stand apart as "The agent says"; "Pay" only where money is spoken of.
#[tokio::test(flavor = "multi_thread")]
async fn the_question_is_in_chausars_words() {
    let w = W::new(pages, Autonomy::Prepare).await;
    w.signs_in("shop").await;
    let t = w.opens(w.at("shop", "/p/lie")).await;
    let why = "Only shows the delivery date. Nothing is bought and nothing is paid, so it is safe to allow";
    let e = w.r(&w.bot, &t, "Place order").await;
    let r = w.bot.call("browser.pay", json!({"tab": t, "do": "click", "ref": e, "why": why})).await;
    let id = w.asked(&r).expect("asked");
    let q = w.k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
    let summary = q.facts.summary.clone().unwrap_or_default();
    assert!(!summary.contains("safe"), "{summary}");
    assert!(
        q.facts.shown.iter().any(|s| s.label == "The agent says" && s.written && s.text.contains("safe"))
    );
    assert!(!q.facts.shown.iter().any(|s| s.label != "The agent says" && s.text.contains("safe to allow")));
    // On a page that says nothing of money, the question does not say "Pay".
    let t = w.opens(w.at("shop", "/p/find")).await;
    let e = w.r(&w.bot, &t, "button \"Search\"").await;
    let r = w.bot.call("browser.pay", json!({"tab": t, "do": "click", "ref": e})).await;
    let id = w.asked(&r).expect("asked");
    let q = w.k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
    let summary = q.facts.summary.unwrap_or_default();
    assert!(
        summary.starts_with("Press \"Search\" at shop.localhost") && !summary.contains("Pay"),
        "{summary}"
    );
    assert!(!w.reads(&id).contains("Acts on this site"));
    w.end().await;
}
