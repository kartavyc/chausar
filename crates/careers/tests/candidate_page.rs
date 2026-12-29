//! Submit the forms from the candidate's private page over loopback.
#[allow(dead_code)]
#[path = "common/apply.rs"]
mod apply;
mod common;
use apply::{booked, on_board, pack, slot};
use chausar_kernel::Dispatch;
use common::{World, world};
use serde_json::{Value, json};

struct Browser {
    base: String,
    http: reqwest::Client,
}
impl Browser {
    async fn open(w: &World, locale: &'static str) -> Browser {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("accept-language", locale.parse().unwrap());
        use chausar_server::Routes;
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let app = chausar_careers::Pages.routes(&w.k);
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        Browser {
            base,
            http: reqwest::Client::builder()
                .default_headers(headers)
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
        }
    }
    async fn get(&self, token: &str) -> (u16, String, reqwest::header::HeaderMap) {
        let r = self.http.get(format!("{}/c/{token}", self.base)).send().await.unwrap();
        let (s, h) = (r.status().as_u16(), r.headers().clone());
        (s, r.text().await.unwrap(), h)
    }
    async fn tap(&self, token: &str, item: &Value, action: &str, words: &str) -> u16 {
        let f = [
            ("item", item["id"].as_str().unwrap()),
            ("version", item["version"].as_str().unwrap()),
            ("action", action),
            ("words", words),
        ];
        self.http
            .post(format!("{}/c/{token}/answer", self.base))
            .form(&f)
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }
}
async fn link(w: &World, id: &str) -> String {
    w.ok("careers.page_link", json!({"candidate_id": id})).await["url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .into()
}

// Use the version from the form the candidate actually sees.
fn form(html: &str, action: &str) -> Value {
    let form =
        html.split("<form ").find(|f| f.contains(&format!(r#"name="action" value="{action}""#))).unwrap();
    let field = |name: &str| {
        form.split_once(&format!(r#"name="{name}" value=""#)).unwrap().1.split('"').next().unwrap()
    };
    json!({"id": field("item"), "version": field("version")})
}

#[tokio::test(flavor = "multi_thread")]
async fn hindi_private_page_explains_undo_and_respects_a_review_in_progress() {
    let w = world().await;
    let p = w.ready("Mira Example", "+447700900081").await;
    let role = w.chosen(&p, "Orbit Labs").await;
    let token = link(&w, &p.id).await;
    let b = Browser::open(&w, "hi-IN, en;q=0.5").await;
    let (_, html, headers) = b.get(&token).await;
    assert_eq!(headers["cache-control"], "no-store");
    assert!(html.contains(r#"<html lang="hi">"#) && html.contains("नमस्ते Mira"));
    assert!(html.contains("Orbit Labs में Product Manager") && html.contains("आपने आगे बढ़ने"));
    assert!(html.contains("जवाब वापस लें") && html.contains("कोई आवेदन वापस नहीं होगा"));
    assert!(html.contains("लिंक किसी से साझा न करें") && html.contains("नौकरी का विज्ञापन खोलें"));
    assert!(!html.contains("You said") && !html.contains("Undo") && !html.contains("Example"));
    let undo = form(&html, "undo");
    assert_eq!(b.tap(&token, &undo, "undo", "").await, 303);
    assert_eq!(b.tap(&token, &undo, "undo", "").await, 409);
    let shown = b.get(&token).await.1;
    assert!(shown.contains("सवाल पूछें") && shown.contains("शहर सही नहीं है"));
    assert!(shown.contains("You managed billing for three years."));
    assert_eq!(b.tap(&token, &form(&shown, "accept"), "accept", "").await, 303);
    let previous = form(&b.get(&token).await.1, "undo");
    pack(&w, &p, &role).await;
    let review = b.get(&token).await.1;
    assert!(review.contains("अपना आवेदन जाँचें") && review.contains("Notice period: 60 days"));
    assert!(review.contains("आवेदन की प्रक्रिया शुरू") && !review.contains(r#"value="undo""#));
    assert_eq!(b.tap(&token, &previous, "undo", "").await, 409);
    w.ok("careers.candidate_pause", json!({"id":p.id,"why":"Hold"})).await;
    let paused = b.get(&token).await.1;
    assert!(paused.contains("तलाश रुकी हुई है") && !paused.contains("<form "));
    w.ok("careers.page_revoke", json!({"candidate_id":p.id})).await;
    let (status, gone, _) = b.get(&token).await;
    assert_eq!(status, 404);
    assert!(gone.contains("नया लिंक") && !gone.contains("Mira"));
}

#[tokio::test(flavor = "multi_thread")]
async fn hindi_private_page_keeps_a_confirmed_interview_in_the_candidates_zone() {
    let (w, _, a) = on_board(|| Dispatch::Confirmed(json!({"reference":"APP-354"})), true).await;
    let done = w.ok("careers.application_submit", json!({"id":a["id"],"fingerprint":a["fingerprint"]})).await;
    let who = a["candidate_id"].as_str().unwrap();
    let role = a["opportunity_id"].as_str().unwrap();
    let token = link(&w, who).await;
    let b = Browser::open(&w, "hi-IN, en;q=0.5").await;
    // 7 January at 20:00 UTC is already the next day in India.
    let slot = slot(&w, 2, 20);
    w.ok("careers.interview_propose", json!({"opportunity_id":role,"slots":[slot]})).await;
    let choices = b.get(&token).await.1;
    let when = "गुरुवार, 8 जनवरी 2026, 01:30 IST (Asia/Kolkata · UTC+05:30)";
    assert!(choices.contains(when) && choices.contains("कौन सा समय"));
    assert_eq!(b.tap(&token, &form(&choices, "option_0"), "option_0", "").await, 303);
    let meeting = booked(&w, role, &slot, "private-invitation@example.invalid").await;
    let invite = b.get(&token).await.1;
    assert!(invite.contains("Orbit Labs के साथ इंटरव्यू") && invite.contains("यह समय मेरे लिए ठीक है"));
    assert!(invite.contains(when) && invite.contains("Video call"));
    assert!(!invite.contains("private-invitation") && !invite.contains(done["receipt_id"].as_str().unwrap()));
    let confirm = form(&invite, "confirm");
    assert_eq!(b.tap(&token, &confirm, "confirm", "").await, 303);
    let confirmed = b.get(&token).await.1;
    assert!(confirmed.contains("पुष्टि हो गई है") && confirmed.contains(when));
    assert!(confirmed.contains("आवेदन का संदर्भ नंबर: APP-354"));
    assert!(!confirmed.contains(r#"value="confirm""#) && !confirmed.contains(r#"value="cannot""#));
    assert_eq!(b.tap(&token, &confirm, "confirm", "").await, 409);
    w.o.answers(|_| Ok(json!({"strengths":[],"topics":["own billing and payments"]})));
    w.ok("careers.interview_prep", json!({"id":meeting["id"]})).await;
    w.calm().await;
    let w = w.restart().await;
    let b = Browser::open(&w, "hi-IN").await;
    let fresh = b.get(&token).await.1;
    assert!(fresh.contains(when) && fresh.contains("APP-354"));
    assert!(fresh.contains("इंटरव्यू की तैयारी") && fresh.contains("own billing and payments"));
    assert!(!fresh.contains("private-invitation") && !fresh.contains("evt_"));
    let en = Browser::open(&w, "en-IN").await.get(&token).await.1;
    assert!(en.contains("Confirmed interview with Orbit Labs") && en.contains("Thu 8 Jan 2026, 01:30 IST"));
    w.ok("careers.candidate_contact_set", json!({"id":who,"timezone":"America/New_York"})).await;
    assert!(b.get(&token).await.1.contains("बुधवार, 7 जनवरी 2026, 15:00 EST (America/New_York · UTC-05:00)"));
    w.ok("careers.interview_cancel", json!({"id":meeting["id"], "why":"Cancelled"})).await;
    let cancelled = b.get(&token).await.1;
    assert!(!cancelled.contains("APP-354") && !cancelled.contains("इंटरव्यू"));
}
