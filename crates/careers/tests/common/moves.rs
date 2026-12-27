//! Bringing the old service's records in, as the owner would.

use super::hermes::Hermes;
use super::post::Post;
use super::{Make, World};
use serde_json::{Value, json};

pub async fn desk() -> (World, Post) {
    let post = Post::default();
    let w = Make { post: Some(post.clone()), ..Default::default() }.go().await;
    (w, post)
}
pub async fn check(w: &World, h: &Hermes) -> Value {
    w.ok("careers.import_check", json!({"folder": h.folder()})).await
}
/// Check and bring in, and give back the finished import.
pub async fn bring(w: &World, h: &Hermes) -> Value {
    let id = check(w, h).await["id"].clone();
    w.ok("careers.import_apply", json!({"id": id})).await;
    w.calm().await;
    let i = w.ok("careers.import", json!({"id": id})).await;
    assert_eq!(i["state"], "done", "{}", i["problem"]);
    i
}
pub fn table<'a>(i: &'a Value, name: &str) -> &'a Value {
    i["report"]["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["table"] == name)
        .unwrap_or_else(|| panic!("{name}"))
}
