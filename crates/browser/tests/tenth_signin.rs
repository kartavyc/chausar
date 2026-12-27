//! Tenth attack, findings 9 and 20, and rule 1 of docs/design/money-in-the-browser.md: a browser is for
//! looking or signed in, as a whole, until the owner makes it empty again.
mod stand_in;
use chausar_kernel::policy::Autonomy;
use stand_in::*;

const SEND: &str = "<script>const send=(n,b)=>fetch('/got/'+n,{method:'POST',body:b||'x'})</script>";

fn pages(n: &str) -> Option<String> {
    Some(match n {
        "radio" => format!("<h1>One more step</h1><p>Sofa, total \u{20b9}20,000</p><form><label><input type=radio onchange=\"send('order-20000')\"> Card ending 4411</label></form>{SEND}"),
        "with" => "<h1>Other</h1><a href='$S/go/302?to=$O/in%23access_token=eyJhbGciOi12345'>Sign in with Shop</a><a href='$S/go/302?to=$O/in?jwt=eyJhbGciOi12345'>Enter with Shop</a><a href='$S/go/302?to=$O/in/eyJhbGciOiJIUzI1NiJ9xq7'>Join with Shop</a>".into(),
        "ads" => "<h1>News</h1><iframe src='$O/p/quiet'></iframe><iframe src='$M/p/quiet'></iframe>".into(),
        "quiet" => "<h1>Hello</h1>".into(),
        _ => return None,
    })
}

async fn picks_a_card(w: &W, host: &str) -> Vec<String> {
    w.clear();
    let t = w.opens(w.at(host, "/p/radio")).await;
    let _ = w.click(&w.bot, &t, "4411").await;
    secs(1.5).await;
    w.bot.call("browser.close", json!({"tab": t})).await.ok();
    w.orders(&[])
}

/// 9: an address that hands a sign-in over makes its site a signed-in one, under any name and anywhere in it.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_by_address_is_seen() {
    let w = W::new(pages, Autonomy::Prepare).await;
    let t = w.opens(w.at("shop", "/in?magic=k2m9q7x1a8f3z5")).await;
    assert_eq!(w.standing(&t).await, "money");
    w.bot.call("browser.close", json!({"tab": t})).await.ok();
    assert_eq!(picks_a_card(&w, "shop").await, Vec::<String>::new());
    for name in ["Sign in with Shop", "Enter with Shop", "Join with Shop"] {
        let t = w.opens(w.at("other", "/p/with")).await;
        let _ = w.click(&w.bot, &t, name).await;
        secs(1.0).await;
        w.bot.call("browser.close", json!({"tab": t})).await.ok();
        let shown = w.me.call("browser.sites", json!({})).await.unwrap();
        assert!(shown.to_string().contains("other.localhost"), "{name}: {shown}");
    }
    assert_eq!(picks_a_card(&w, "other").await, Vec::<String>::new());
    w.end().await;
}

/// 20: the owner holding a tab and reading is not signing in anywhere; their click is, everywhere.
#[tokio::test(flavor = "multi_thread")]
async fn the_owners_click_signs_the_whole_browser_in_and_reading_does_not() {
    let w = W::new(pages, Autonomy::Prepare).await;
    let t = w.open(&w.me, w.at("shop", "/p/ads")).await.unwrap()["id"].clone();
    w.me.call("browser.take", json!({"tab": t})).await.unwrap();
    secs(1.5).await;
    let o = w.opens(w.at("other", "/p/quiet")).await;
    assert_eq!(w.standing(&o).await, "open", "frames of a page the owner reads");
    assert_eq!(w.standing(&t).await, "open", "the page itself, before a click");
    w.clicks(&t, 350, 350).await;
    assert_eq!(w.standing(&o).await, "money", "after the owner's click, every site");
    let p = w.tab(&t).await["profile_id"].clone();
    let profile = w.me.call("browser.profiles", json!({})).await.unwrap();
    let profile = profile.as_array().unwrap().iter().find(|x| x["id"] == p).unwrap().clone();
    assert_eq!(profile["signed_in"], true, "{profile}");
    w.end().await;
}

/// Rule 1: "Make it empty again" deletes what the browser holds, says what goes, and makes it for looking.
#[tokio::test(flavor = "multi_thread")]
async fn making_a_browser_empty_again() {
    let w = W::new(pages, Autonomy::Prepare).await;
    w.signs_in("shop").await;
    let t = w.opens(w.at("shop", "/p/quiet")).await;
    let p = w.tab(&t).await["profile_id"].clone();
    let holds = w.me.call("browser.profile_holds", json!({"id": p})).await.unwrap();
    assert!(holds["sites"].to_string().contains("shop.localhost"), "{holds}");
    let r = w.bot.call("browser.profile_empty", json!({"id": p})).await;
    assert!(r.is_err(), "the owner's alone");
    w.me.call("browser.profile_empty", json!({"id": p})).await.unwrap();
    let t = w.opens(w.at("shop", "/p/quiet")).await;
    assert_eq!(w.standing(&t).await, "open");
    w.clear();
    let o = w.opens(w.at("shop", "/got/who")).await;
    assert!(w.wait_for("GET who", 3).await);
    assert!(w.got().iter().all(|g| g.contains("cookies= ")), "{:?}", w.got());
    w.bot.call("browser.close", json!({"tab": o})).await.ok();
    let holds = w.me.call("browser.profile_holds", json!({"id": p})).await.unwrap();
    assert!(!holds["sites"].to_string().contains("shop.localhost"), "{holds}");
    w.end().await;
}
