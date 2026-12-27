//! What a WhatsApp template says once its values are filled in, in one place for everything that
//! sends one (`inbox.send`, `inbox.draft`, outreach, a connector's own `send`). A message with a
//! template has no words of its own: its text is this, worked out by code from the wording the
//! account really holds, never from what a caller wrote, so that the person who says yes reads
//! what leaves and the conversation keeps what the service was given.

use chausar_kernel::{Actor, Code, Ctx, Error, Result};
use serde_json::{Value, json};

/// Our own fixed question to the account: a rule about what an agent may read neither stops it
/// nor asks the owner about it.
fn authority_system(c: &Ctx) -> Result<Ctx> {
    Ok(c.k.ctx(Actor::system("connect"), Some(c.workspace()?)).with_cancel(c.cancel.clone()))
}

fn unknown(why: impl Into<String>) -> Error {
    Error::new(Code::InvalidInput, why.into()).recovery(
        "Use a template this WhatsApp number holds as approved, by its exact name and language, or write ordinary words if they wrote to you in the last 24 hours.",
    )
}

/// Words with their blanks counted: `{{1}}`, `{{2}}`, in order.
fn blanks(text: &str) -> Result<usize> {
    let mut n = 0;
    let mut rest = text;
    while let Some(i) = rest.find("{{") {
        let after = &rest[i + 2..];
        let end = after.find("}}").ok_or_else(|| unknown("A template has a blank that is never closed."))?;
        let name = &after[..end];
        if name.parse::<usize>().ok() != Some(n + 1) {
            return Err(unknown(format!(
                "A template has a blank named \"{name}\"; only numbered blanks, in order, can be filled."
            )));
        }
        n += 1;
        rest = &after[end + 2..];
    }
    Ok(n)
}

fn fill(text: &str, params: &[String]) -> String {
    let mut out = text.to_string();
    for (n, p) in params.iter().enumerate() {
        out = out.replace(&format!("{{{{{}}}}}", n + 1), p);
    }
    out
}

/// Every part a person reads: header, body, footer and the buttons with their links.
fn parts(t: &Value, name: &str) -> Result<(Vec<String>, String)> {
    // The plain form: a name, a language and the words.
    if let Some(body) = t["text"].as_str() {
        return Ok((vec![body.to_string()], body.to_string()));
    }
    let mut before = vec![];
    let mut body = None;
    let mut after = vec![];
    for c in t["components"].as_array().into_iter().flatten() {
        let kind = c["type"].as_str().unwrap_or_default().to_uppercase();
        let said = |x: &Value| x.as_str().unwrap_or_default().to_string();
        match kind.as_str() {
            "HEADER" => {
                let format = c["format"].as_str().unwrap_or("TEXT").to_uppercase();
                if format != "TEXT" {
                    return Err(unknown(format!(
                        "The template \"{name}\" starts with a {} Chausar cannot attach, so what is read could not be what is sent.",
                        format.to_lowercase()
                    )));
                }
                before.push(said(&c["text"]));
            }
            "BODY" => body = Some(said(&c["text"])),
            "FOOTER" => after.push(said(&c["text"])),
            "BUTTONS" => {
                for b in c["buttons"].as_array().into_iter().flatten() {
                    let label = said(&b["text"]);
                    let link = b["url"].as_str().or_else(|| b["phone_number"].as_str());
                    after.push(match link {
                        Some(l) => format!("[{label}: {l}]"),
                        None => format!("[{label}]"),
                    });
                }
            }
            _ => {}
        }
    }
    let body = body.ok_or_else(|| unknown(format!("The template \"{name}\" has no words in it.")))?;
    let mut out = before;
    out.push(body.clone());
    Ok((out.into_iter().chain(after).collect(), body))
}

/// The template as the account holds it, or why Chausar does not know its wording.
async fn held(c: &Ctx, connection_id: &str, t: &Asked<'_>) -> Result<Value> {
    let same = |x: &Value| {
        x["name"] == t.name
            && x["language"].as_str().unwrap_or("en").eq_ignore_ascii_case(t.language)
            && x["status"].as_str().is_none_or(|s| s.eq_ignore_ascii_case("approved"))
    };
    let missing = || {
        unknown(format!(
            "\"{}\" ({}) is not an approved template on this WhatsApp number.",
            t.name, t.language
        ))
    };
    // Asked of the account itself, page by page, through the connector.
    if let Some(hub) = c.k.ext::<crate::hub::Hub>() {
        let ws = c.workspace()?.to_string();
        if let Ok(row) = c.read(|db| crate::connection::get(db, &ws, connection_id)) {
            let mut cursor: Option<String> = None;
            for _ in 0..20 {
                let page = crate::tools::run(c, &hub, row.clone(), "templates", json!({ "cursor": cursor }))
                    .await
                    .map_err(|e| {
                        unknown(format!(
                            "The templates of this WhatsApp number could not be read: {}",
                            e.message
                        ))
                    })?;
                if let Some(found) = page["templates"].as_array().into_iter().flatten().find(|x| same(x)) {
                    return Ok(found.clone());
                }
                cursor = page["next"].as_str().map(str::to_string);
                if cursor.is_none() {
                    break;
                }
            }
            return Err(missing());
        }
    }
    // Without the connector here (a stand-in in a test), by its operations.
    let k = authority_system(c)?;
    if c.k.ops().get("connections.list").is_some()
        && let Ok(all) = k.call("connections.list", json!({})).await
        && let Some(own) = all
            .as_array()
            .into_iter()
            .flatten()
            .find(|x| x["id"] == connection_id)
            .and_then(|x| x["templates"].as_array())
    {
        return own.iter().find(|x| same(x)).cloned().ok_or_else(missing);
    }
    if c.k.ops().get("whatsapp.templates").is_none() {
        return Err(unknown(
            "Chausar cannot see the templates of this WhatsApp number, so it does not know what the template says.",
        ));
    }
    let mut cursor: Option<String> = None;
    for _ in 0..20 {
        let page = k
            .call("whatsapp.templates", json!({ "connection_id": connection_id, "cursor": cursor }))
            .await
            .map_err(|e| {
                unknown(format!("The templates of this WhatsApp number could not be read: {}", e.message))
            })?;
        if let Some(found) = page["templates"].as_array().into_iter().flatten().find(|x| same(x)) {
            return Ok(found.clone());
        }
        cursor = page["next"].as_str().map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }
    Err(missing())
}

/// A template as it is asked for: name, language and the values for its blanks.
pub struct Asked<'a> {
    pub name: &'a str,
    pub language: &'a str,
    pub params: &'a [String],
}

/// What the template reads once filled in, in full. An error says why Chausar cannot tell.
pub async fn filled(c: &Ctx, connection_id: &str, t: &Asked<'_>) -> Result<String> {
    let found = held(c, connection_id, t).await?;
    let (shown, body) = parts(&found, t.name)?;
    if shown.iter().any(|p| p != &body && p.contains("{{")) {
        return Err(unknown(format!(
            "The template \"{}\" has blanks outside its main words, which Chausar cannot fill.",
            t.name
        )));
    }
    let wants = blanks(&body)?;
    if t.params.len() != wants {
        return Err(Error::invalid(format!(
            "The template \"{}\" has {wants} value(s) to fill and was given {}.",
            t.name,
            t.params.len()
        )));
    }
    if t.params.iter().any(|p| p.trim().is_empty() || p.contains('\n')) {
        return Err(Error::invalid("A template's values may not be empty or hold line breaks."));
    }
    Ok(shown.iter().map(|p| fill(p, t.params)).collect::<Vec<_>>().join("\n\n"))
}

/// The same words, however they are spaced.
pub fn squash(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A message with a template says what the template says. Written words next to one have to be
/// those words, or they are refused: nobody reads one text and sends another. Returns the words.
pub async fn settle(
    c: &Ctx,
    connection_id: &str,
    connector: &str,
    t: &Asked<'_>,
    text: &str,
) -> Result<String> {
    if connector != "whatsapp" {
        return Err(Error::invalid("A template is for WhatsApp."));
    }
    let filled = filled(c, connection_id, t).await?;
    if !text.trim().is_empty() && squash(text) != squash(&filled) {
        return Err(Error::invalid(format!(
            "A message with a template has no words of its own. The template filled in reads \"{filled}\"; what was written reads differently."
        ))
        .recovery("Leave the text out, or write exactly what the template says."));
    }
    Ok(filled)
}
