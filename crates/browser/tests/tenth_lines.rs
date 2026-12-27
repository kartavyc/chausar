//! Tenth attack, finding 12: live lines (web sockets) that nothing holds. Rule 6: in a signed-in browser the
//! pages agents open get one more Content-Security-Policy without `ws:` and `wss:`, and Chrome refuses the line.
mod stand_in;
use chausar_kernel::policy::Autonomy;
use stand_in::*;

const OWN: &str = "<script>let s;const say=t=>{s=s||new WebSocket('ws:$S/line/own');s.readyState==1?s.send(t):s.onopen=()=>s.send(t)}</script>";

fn pages(n: &str) -> Option<String> {
    Some(match n {
        "first" => "<h1>Shop</h1><button onclick=\"const s=new WebSocket('ws:$S/line/own');s.onopen=()=>s.send('sofa')\">Buy</button>".into(),
        "rented" => "<h1>Shop</h1><script>const s=new WebSocket('ws:$O/line/rented');s.onopen=()=>s.send('sofa')</script>".into(),
        "key" => format!("<h1>Trading</h1><p>Example Ltd</p>{OWN}<script>onkeydown=e=>{{if(e.key=='b')say('key b')}}</script>"),
        "load" => "<h1>Shop</h1><script>const s=new WebSocket('ws:$S/line/own');s.onopen=()=>s.send('order on load')</script>".into(),
        "worker" => "<h1>Shop</h1><script>new Worker(URL.createObjectURL(new Blob([\"const s=new WebSocket('ws:$S/line/worker');s.onopen=()=>s.send('from a worker')\"])))</script>".into(),
        _ => return None,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn no_live_line_for_agents_in_a_signed_in_browser() {
    let w = W::new(pages, Autonomy::Prepare).await;
    w.signs_in("shop").await;
    for n in ["first", "rented", "key", "load", "worker"] {
        let t = w.opens(w.at("shop", &format!("/p/{n}"))).await;
        let _ = match n {
            "first" => w.click(&w.bot, &t, "Buy").await,
            "key" => w.act(&w.bot, &t, "press", "", json!({"key": "b"})).await,
            _ => Ok(json!({})),
        };
        secs(1.5).await;
        w.bot.call("browser.close", json!({"tab": t})).await.ok();
    }
    assert_eq!(w.orders(&[]), Vec::<String>::new());
    w.end().await;
}

/// Reading signed out needs nothing: the line is the page's own business there.
#[tokio::test(flavor = "multi_thread")]
async fn a_live_line_works_in_a_browser_for_looking() {
    let w = W::new(pages, Autonomy::Prepare).await;
    let t = w.opens(w.at("shop", "/p/load")).await;
    assert!(w.wait_for("SOCKET own order on load", 4).await, "{:?}", w.got());
    w.bot.call("browser.close", json!({"tab": t})).await.ok();
    w.end().await;
}
