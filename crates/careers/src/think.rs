//! Putting a question to a model. This module asks as itself, so the answer comes back here whoever
//! started the work, and the model gets no tools: postings, CVs and replies are written by strangers.

use crate::db::{maybe, need};
use chausar_kernel::{Actor, Ctx, Error, Result};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub struct Question<'a> {
    /// What cannot be done without an answer, such as "Grading roles".
    pub what: &'a str,
    pub title: String,
    pub prompt: String,
    pub schema: Value,
    /// The candidate it is about. When they ask to be forgotten, so is this question.
    pub about: &'a str,
    /// The same key gives the same answer, so a restart does not pay twice.
    pub key: Option<String>,
}

pub async fn ask<T: DeserializeOwned>(c: &Ctx, q: Question<'_>) -> Result<T> {
    let c = c.clone().with_actor(Actor::system("careers"));
    // A question with nobody to answer it would wait for as long as the caller does.
    if let Some(all) = maybe(&c, "providers.list", json!({})).await?
        && !all.as_array().is_some_and(|a| a.iter().any(|p| p["connected"] == true))
    {
        return Err(Error::missing(
            "provider",
            format!("{} needs an AI provider, and none is connected.", q.what),
        )
        .recovery("Connect one in Settings, AI, then try again."));
    }
    let mut body = json!({"prompt": q.prompt, "output_schema": q.schema, "title": q.title, "tools": [], "about": {"type": "candidate", "id": q.about}});
    if let Some(k) = q.key {
        body["key"] = json!(k);
    }
    let a = need(&c, "agents.ask", q.what, body).await?;
    serde_json::from_value(a["data"].clone())
        .map_err(|e| Error::unavailable("The answer came back in the wrong form.").detail(e))
}
