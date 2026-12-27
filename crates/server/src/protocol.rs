//! The wire version changes independently of the application version.
//! A client without an offer uses the original protocol and its exact welcome.
use chausar_kernel::{Code, Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

const REASON: &str = "protocol";
const MIN: u32 = 1;
const MAX: u32 = 2;

#[derive(Deserialize)]
struct Offer {
    min: u32,
    max: u32,
    #[serde(default)]
    features: Vec<String>,
}

pub(super) struct Agreement {
    pub hello: Value,
    pub probe: bool,
}

pub(super) fn select(offer: Option<Value>, seq: i64) -> Result<Agreement> {
    let mut hello = json!({ "version": chausar_kernel::VERSION, "seq": seq });
    let Some(value) = offer else { return Ok(Agreement { hello, probe: false }) };
    let incompatible = || {
        Error::new(Code::Conflict, "These versions of Chausar cannot connect. Update the app and server.")
            .data(json!({"reason": REASON, "min": MIN, "max": MAX}))
    };
    let offer: Offer = serde_json::from_value(value).map_err(|_| incompatible())?;
    let revision = MAX.min(offer.max);
    if offer.min == 0 || revision < MIN.max(offer.min) || offer.features.len() > 64 {
        return Err(incompatible());
    }
    let probe = revision >= 2 && offer.features.iter().any(|name| name == "probe");
    let features = if probe { vec!["probe"] } else { vec![] };
    hello["protocol"] = json!({"revision": revision, "features": features});
    Ok(Agreement { hello, probe })
}
