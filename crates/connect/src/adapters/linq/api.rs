use super::*;
use chausar_kernel::{Dispatch, Tx};
use std::sync::LazyLock;

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .expect("Linq HTTP client")
});

pub(super) fn pair(chat: &Value, line: &str, to: &str) -> bool {
    let Some(handles) = chat["handles"].as_array() else { return false };
    let has = |me: bool, expected: &str| {
        handles
            .iter()
            .any(|h| h["is_me"] == me && h["handle"].as_str().and_then(phone).as_deref() == Some(expected))
    };
    handles.len() == 2 && has(true, line) && has(false, to)
}

fn url(ctx: &Ctx, row: &Connection, chat: &str) -> Result<String> {
    if identifier(&json!(chat)).is_none() {
        return Err(changed());
    }
    let mut address = base(row.config["base_url"].as_str().ok_or_else(changed)?)?.to_owned();
    if let Some(local) = ctx.k.ext::<crate::hub::Hub>().and_then(|h| h.base_override(ID)) {
        let url = url::Url::parse(&local).map_err(|_| changed())?;
        if !chausar_net::secret::this_computer(&url) {
            return Err(changed());
        }
        chausar_net::secret::may_carry(&url)?;
        address = format!("{local}/v3");
    }
    Ok(format!("{address}/chats/{chat}"))
}

pub(crate) fn prepare(
    ctx: &Ctx,
    tx: &Tx,
    row: &Connection,
    chat: &str,
    text: &str,
    id: &str,
) -> Result<(reqwest::RequestBuilder, reqwest::RequestBuilder)> {
    let key = ctx.k.vault().get_in(tx, &connection::secret_name(&row.id, KEY))?.ok_or_else(changed)?;
    let url = url(ctx, row, chat)?;
    let read = HTTP.get(&url).bearer_auth(key.expose());
    let send = HTTP.post(format!("{url}/messages")).bearer_auth(key.expose()).json(&json!({
        "message":{"idempotency_key":id,"parts":[{"type":"text","value":text}]}
    }));
    Ok((read, send))
}

// A signed webhook proves the original destination. Also check the live chat
// before dispatch, so changed membership or a key for another line fails closed.
pub(crate) async fn verify_chat(
    read: reqwest::RequestBuilder,
    chat: &str,
    line: &str,
    to: &str,
) -> Result<()> {
    let response = read.send().await.map_err(|e| crate::http::transport("Linq", e.without_url()))?;
    if !response.status().is_success() {
        return Err(crate::http::status("Linq", ID, response.status().as_u16(), "", None));
    }
    let v = response.json::<Value>().await.map_err(|_| changed())?;
    if v["id"] != chat || v["is_group"] != false || v["is_archived"] == true || !pair(&v, line, to) {
        return Err(changed());
    }
    Ok(())
}

pub(crate) async fn post(send: reqwest::RequestBuilder, chat: &str) -> Dispatch {
    let unknown = || {
        Dispatch::Unknown(
            "Check the conversation in Linq and settle the receipt in Activity before sending again.".into(),
        )
    };
    let response = match send.send().await {
        Ok(r) => r,
        Err(e) if e.is_connect() || e.is_builder() => {
            return Dispatch::Rejected(crate::http::transport("Linq", e.without_url()));
        }
        Err(_) => return unknown(),
    };
    let code = response.status();
    if code.is_client_error() && !matches!(code.as_u16(), 408 | 409) {
        return Dispatch::Rejected(crate::http::status("Linq", ID, code.as_u16(), "", None));
    }
    if !code.is_success() {
        return unknown();
    }
    let Ok(v) = response.json::<Value>().await else { return unknown() };
    if v["chat_id"] != chat {
        return unknown();
    }
    let Some(id) = identifier(&v["message"]["id"]) else { return unknown() };
    Dispatch::Confirmed(json!({"id":id}))
}
