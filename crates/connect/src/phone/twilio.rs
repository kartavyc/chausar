//! Only fixed Twilio origins. Never follow redirects, retry a POST, or retain raw
//! replies (which may contain account details, URLs or untrusted error text).
mod post;

use super::{PhoneLine, changed, sid};
use crate::Hub;
use chausar_kernel::{Code, Ctx, Error, Money, Result, Secret, money::exponent};
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde_json::Value;
use std::time::Duration;

pub(super) use post::Submission;

pub(super) enum CallLookup {
    Found(Value),
    NotFound,
    Malformed,
}

pub(super) struct Api {
    http: Client,
    base: String,
    pricing: String,
    account: String,
    token: Secret,
}

fn unreadable() -> Error {
    Error::unavailable("Twilio did not return the expected call details.")
}

async fn read_json(r: Response) -> Result<Value> {
    if !r.status().is_success() {
        return Err(refused(r.status().as_u16()));
    }
    r.json().await.map_err(|_| unreadable())
}

impl Api {
    pub fn new(c: &Ctx, account: &str, token: Secret) -> Result<Self> {
        if !sid(account, "AC") {
            return Err(changed());
        }
        // Hub overrides come only from trusted Rust setup. Even there, allow just
        // a local simulator, never an address supplied by an operation.
        let local = c.k.ext::<Hub>().and_then(|h| h.base_override("twilio"));
        if let Some(url) = &local
            && !url::Url::parse(url).is_ok_and(|u| u.host_str() == Some("127.0.0.1") && u.scheme() == "http")
        {
            return Err(changed());
        }
        let origin = local.as_deref().unwrap_or("https://api.twilio.com");
        let pricing = local.as_deref().unwrap_or("https://pricing.twilio.com");
        let builder = Client::builder();
        let builder = if local.is_some() { builder.no_proxy() } else { builder };
        let http = builder
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .map_err(|_| unreadable())?;
        Ok(Self {
            http,
            base: format!("{origin}/2010-04-01/Accounts/{account}"),
            pricing: format!("{pricing}/v2/Voice/Numbers"),
            account: account.to_string(),
            token,
        })
    }

    fn auth(&self, req: RequestBuilder) -> Result<RequestBuilder> {
        let url = req.try_clone().ok_or_else(unreadable)?.build().map_err(|_| unreadable())?;
        chausar_net::secret::may_carry(url.url())?;
        Ok(req.basic_auth(&self.account, Some(self.token.expose())))
    }

    async fn get_response(&self, req: RequestBuilder) -> Result<Response> {
        self.auth(req)?.send().await.map_err(|_| unreadable())
    }

    async fn get(&self, req: RequestBuilder) -> Result<Value> {
        read_json(self.get_response(req).await?).await
    }

    pub async fn verify(&self, number: &str, incoming: bool) -> Result<String> {
        let req = self
            .http
            .get(format!("{}/IncomingPhoneNumbers.json", self.base))
            .query(&[("PhoneNumber", number)]);
        let rows = self.get(req).await?;
        let row = rows["incoming_phone_numbers"]
            .as_array()
            .and_then(|a| {
                a.iter().find(|v| {
                    v["account_sid"] == self.account
                        && v["phone_number"] == number
                        && (v["capabilities"]["voice"] == true || v["capabilities"]["Voice"] == true)
                })
            })
            .ok_or_else(|| Error::invalid("Choose a voice number owned by this Twilio account."))?;
        if incoming && row["voice_url"].as_str().is_none_or(|v| v.trim().is_empty()) {
            return Err(Error::invalid("Set up the incoming greeting in Twilio first."));
        }
        row["sid"].as_str().filter(|s| sid(s, "PN")).map(str::to_owned).ok_or_else(unreadable)
    }

    pub async fn price(&self, line: &PhoneLine, peer: &str, incoming: bool) -> Result<(String, Money)> {
        let (from, to) = if incoming { (peer, line.number.as_str()) } else { (line.number.as_str(), peer) };
        let req = self.http.get(format!("{}/{to}", self.pricing)).query(&[("OriginationNumber", from)]);
        let v = self.get(req).await?;
        let no_rate = || Error::unavailable("Twilio did not quote a voice rate for this call.");
        if v["destination_number"] != to || v["origination_number"] != from {
            return Err(no_rate());
        }
        let rate = if incoming {
            &v["inbound_call_price"]["current_price"]
        } else {
            // A number pair must resolve to one price. Don't guess a rate by country.
            let rows = v["outbound_call_prices"].as_array().filter(|a| a.len() == 1).ok_or_else(no_rate)?;
            &rows[0]["current_price"]
        };
        let rate = rate.as_str().ok_or_else(no_rate)?;
        let unit = v["price_unit"].as_str().ok_or_else(no_rate)?;
        let estimate = rounded_up(rate, unit).filter(|m| m.minor > 0).ok_or_else(no_rate)?;
        Ok((rate.to_owned(), estimate))
    }

    pub async fn list(&self, field: &str, number: &str) -> Result<Vec<Value>> {
        let req =
            self.http.get(format!("{}/Calls.json", self.base)).query(&[(field, number), ("PageSize", "20")]);
        let mut v = self.get(req).await?;
        serde_json::from_value(v["calls"].take()).map_err(|_| unreadable())
    }

    pub async fn fetch(&self, id: &str) -> Result<Value> {
        match self.find_call(id).await? {
            CallLookup::Found(row) => Ok(row),
            CallLookup::NotFound => Err(refused(404)),
            CallLookup::Malformed => Err(unreadable()),
        }
    }

    pub async fn find_call(&self, id: &str) -> Result<CallLookup> {
        if !sid(id, "CA") {
            return Err(changed());
        }
        let r = self.get_response(self.http.get(format!("{}/Calls/{id}.json", self.base))).await?;
        if r.status() == StatusCode::NOT_FOUND {
            return Ok(CallLookup::NotFound);
        }
        if !r.status().is_success() {
            return Err(refused(r.status().as_u16()));
        }
        // A transport interruption may be temporary. Only a complete successful
        // response can be evidence that the provider returned unusable proof.
        let body = r.bytes().await.map_err(|_| unreadable())?;
        Ok(match serde_json::from_slice(&body) {
            Ok(row) => CallLookup::Found(row),
            Err(_) => CallLookup::Malformed,
        })
    }

    pub fn post(&self, id: Option<&str>, form: &[(&str, &str)]) -> Result<reqwest::Request> {
        let path = match id {
            Some(id) if sid(id, "CA") => format!("Calls/{id}"),
            Some(_) => return Err(changed()),
            None => "Calls".to_string(),
        };
        self.auth(self.http.post(format!("{}/{path}.json", self.base)).form(form))?
            .build()
            .map_err(|_| unreadable())
    }
}

pub(super) fn refused(status: u16) -> Error {
    match status {
        401 | 403 => Error::new(Code::AuthRequired, "Check the Twilio credentials and voice permissions."),
        429 => Error::new(Code::RateLimited, "Twilio asked us to wait before checking again."),
        _ => Error::unavailable("Twilio refused the request. Check the number and account in Twilio."),
    }
}

/// Voice rates can be fractions of a minor unit. Keep the exact decimal for
/// display and round the one-minute estimate upwards for money and permissions.
pub(super) fn rounded_up(rate: &str, unit: &str) -> Option<Money> {
    if rate.len() > 24 || unit.len() != 3 || !unit.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let (whole, frac) = rate.split_once('.').unwrap_or((rate, ""));
    if whole.is_empty() || !whole.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits = exponent(unit) as usize;
    let mut minor: i64 = whole.parse().ok()?;
    for i in 0..digits {
        let d = frac.as_bytes().get(i).copied().unwrap_or(b'0') - b'0';
        minor = minor.checked_mul(10)?.checked_add(i64::from(d))?;
    }
    if frac.bytes().skip(digits).any(|b| b != b'0') {
        minor = minor.checked_add(1)?;
    }
    Money::new(minor, unit).ok()
}
