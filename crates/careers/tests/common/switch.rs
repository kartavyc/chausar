//! The owner going through the move, step by step.

use super::hermes::Hermes;
use super::moves::bring;
use super::steady::week;
use super::{HOUR, World};
use serde_json::{Value, json};

pub async fn see(w: &World, cut: &Value) -> Value {
    w.ok("careers.cutover", json!({"id": cut})).await
}
/// Agree to the step it is at, confirming everything that is asked.
pub fn yes(x: &Value, more: Value) -> Value {
    let codes: Vec<&Value> = x["next"]["confirm"].as_array().unwrap().iter().map(|a| &a["code"]).collect();
    let mut i = json!({"id": x["id"], "step": x["state"], "approve": true, "confirmed": codes});
    i.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    i
}
pub async fn next(w: &World, cut: &Value, more: Value) -> Value {
    let x = see(w, cut).await;
    // Some questions only come up once the folder has been looked at.
    let mut i = yes(&x, more);
    if let Err(e) = w.as_(&w.c, "careers.cutover_decide", i.clone()).await {
        let asked = e.data.as_ref().map(|d| d["next"]["confirm"].clone()).unwrap_or_default();
        i["confirmed"] = asked.as_array().into_iter().flatten().map(|a| a["code"].clone()).collect();
        return w.ok("careers.cutover_decide", i).await;
    }
    see(w, cut).await
}
/// A good week, the old service stopped, copied and brought in. The test person is in.
pub async fn moved_in(w: &World) -> (Hermes, Value, String) {
    let (h, _) = week(w).await;
    let me = w
        .ok(
            "careers.candidate_create",
            json!({"name": "Test Person", "phone": "+447700900199", "is_test": true}),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let cut = w.ok("careers.cutover_start", json!({})).await["id"].clone();
    next(w, &cut, json!({})).await;
    w.later(HOUR).await;
    next(w, &cut, json!({"folder": h.folder()})).await;
    bring(w, &h).await;
    let x = next(w, &cut, json!({})).await;
    assert_eq!(x["state"], "imported", "{x:#}");
    (h, cut, me)
}
/// All the way to the point where people are turned on.
pub async fn ready(w: &World) -> (Hermes, Value, String) {
    let (h, cut, me) = moved_in(w).await;
    for _ in 0..3 {
        next(w, &cut, json!({})).await;
    }
    let f = w.ok("careers.cutover_test_alert", json!({"id": cut})).await;
    w.ok("careers.flag_decide", json!({"id": f["id"], "decision": "seen"})).await;
    next(w, &cut, json!({})).await;
    next(w, &cut, json!({})).await;
    let fresh = h.copy();
    let x = next(w, &cut, json!({"folder": fresh.folder()})).await;
    assert_eq!(x["state"], "enabling", "{x:#}");
    (h, cut, me)
}
/// Everybody looked after from here, and sending switched on.
pub async fn live(w: &World) -> (Hermes, Value) {
    let (h, cut, me) = ready(w).await;
    w.ok("careers.cutover_enable", json!({"id": cut, "candidate_ids": [me]})).await;
    w.ok("outreach.switch_on", json!({})).await;
    let all = see(w, &cut).await["still_to_enable"].clone();
    w.ok("careers.cutover_enable", json!({"id": cut, "candidate_ids": all, "tested": true})).await;
    let x = next(w, &cut, json!({})).await;
    assert_eq!(x["state"], "live", "{x:#}");
    (h, cut)
}
