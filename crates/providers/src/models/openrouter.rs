//! Public endpoint metadata for the optional paid routes on native OpenRouter accounts.

use super::{Api, Kind, http, wire::Complaint};
use crate::fault;
use crate::runtime::ModelInfo;
use chausar_kernel::{Code, Error};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

const SUFFIX: &str = "#openrouter-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tier {
    Fast,
    Ultrafast,
}

impl Tier {
    pub(super) fn wire(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Ultrafast => "ultrafast",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Fast => "Fast",
            Self::Ultrafast => "Ultrafast",
        }
    }
}

/// Keep the speed in the explicit model choice so scheduling, validation and settings all retain
/// the same route. Only the original model ID goes to OpenRouter and into reported usage.
pub(super) fn selection(id: &str) -> Option<(&str, Option<Tier>)> {
    let (model, tier) = id.split_once(SUFFIX)?;
    let tier = match tier {
        "fast" => Some(Tier::Fast),
        "ultrafast" => Some(Tier::Ultrafast),
        _ => None,
    };
    Some((model, tier))
}

pub(super) fn tier_unavailable() -> Error {
    Error::invalid("That OpenRouter speed is no longer available for this model.")
        .recovery("Choose a listed speed or a different model.")
}

#[derive(Default)]
pub(super) struct Catalog(Mutex<Option<Snapshot>>);

struct Snapshot {
    until: Instant,
    endpoints: Arc<HashMap<String, Endpoints>>,
}

#[derive(Default)]
struct Endpoints {
    fast: bool,
    ultrafast: bool,
}

const IN_FLIGHT: &str = "openrouter_in_flight_budget";
const KEY: &str = "openrouter_key_limit";
const CREDIT: &str = "openrouter_credit_limit";

pub(crate) fn temporary_spend_error(e: &Error) -> bool {
    fault::why(e) == Some(IN_FLIGHT)
}

pub(crate) fn account_spend_error(e: &Error) -> bool {
    matches!(fault::why(e), Some(KEY | CREDIT))
}

pub(super) fn spend_error(provider: &str, status: u16, c: &Complaint) -> Option<Error> {
    let code = c.code.to_ascii_lowercase();
    let message = c.message.to_ascii_lowercase();
    let says = |phrase: &str| code.contains(phrase) || message.contains(phrase);
    let source = |id: &str| c.limit_source.as_deref() == Some(id) || says(id);
    let key_limit = || {
        ["key limit", "key spending limit", "key credit limit"].iter().any(|limit| {
            ["exceeded", "reached", "exhausted"].iter().any(|state| says(&format!("{limit} {state}")))
        })
    };
    let (kind, error) = if source(IN_FLIGHT)
        || ["in-flight budget", "in-flight spending budget", "in flight budget", "in flight spending budget"]
            .into_iter()
            .any(says)
    {
        (
            IN_FLIGHT,
            Error::new(
                Code::BudgetExceeded,
                "Active requests have reached OpenRouter's temporary spending limit.",
            )
            .recovery("Wait for the other requests to finish, then try again."),
        )
    } else if source(KEY) || code == "key_limit_exceeded" || key_limit() {
        (
            KEY,
            Error::new(
                Code::BudgetExceeded,
                "This request exceeds the spending limit on the saved OpenRouter key.",
            )
            .recovery("Check the key limit in OpenRouter or choose a lower-cost model."),
        )
    } else if status == 402
        || code == "402"
        || source(CREDIT)
        || ["spend_limit", "spend limit", "spending limit", "insufficient credits"].into_iter().any(says)
    {
        (
            CREDIT,
            Error::new(Code::BudgetExceeded, "OpenRouter refused this request because of a credit or spending limit.")
                .recovery("Check the saved key's limit and the credit balance in OpenRouter, or choose a lower-cost model."),
        )
    } else {
        return None;
    };
    Some(error.data(json!({"provider": provider, "reason": kind})))
}

impl Endpoints {
    fn offers(&self, tier: Tier) -> bool {
        self.fast && (tier == Tier::Fast || self.ultrafast)
    }
}

impl Api {
    pub(super) fn openrouter_speed(&self) -> bool {
        self.kind == Kind::OpenRouter && self.official && self.manual.is_none()
    }

    async fn openrouter_endpoints(&self) -> Arc<HashMap<String, Endpoints>> {
        let mut cache = self.openrouter.0.lock().await;
        if let Some(snapshot) = cache.as_ref()
            && snapshot.until > Instant::now()
        {
            return snapshot.endpoints.clone();
        }
        // This list is public. The request uses neither the account key nor the selected model.
        let page = async {
            let r = http::client(false)
                .get(format!("{}/endpoints/zdr", self.base))
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .ok()?;
            if !r.status().is_success() {
                return None;
            }
            let body = http::body_up_to(r, 8 * 1024 * 1024).await?;
            let value: Value = serde_json::from_slice(&body).ok()?;
            let mut endpoints = HashMap::<String, Endpoints>::new();
            for row in value["data"].as_array()? {
                let Some(id) = row["model_id"].as_str() else { continue };
                match row["service_tier"].as_str() {
                    Some("priority") => endpoints.entry(id.into()).or_default().fast = true,
                    Some("ultrafast") => endpoints.entry(id.into()).or_default().ultrafast = true,
                    _ => {}
                }
            }
            Some(endpoints)
        }
        .await;
        let minutes = if page.is_some() { 60 } else { 5 };
        let endpoints = Arc::new(page.unwrap_or_default());
        *cache = Some(Snapshot {
            until: Instant::now() + Duration::from_secs(minutes * 60),
            endpoints: endpoints.clone(),
        });
        endpoints
    }

    pub(super) async fn openrouter_choices(&self, models: &mut Vec<ModelInfo>) {
        if !self.openrouter_speed() || models.is_empty() {
            return;
        }
        let endpoints = self.openrouter_endpoints().await;
        let mut speeds = Vec::new();
        for model in models.iter() {
            if selection(&model.id).is_some() {
                continue;
            }
            let Some(offered) = endpoints.get(&model.id) else { continue };
            for tier in [Tier::Fast, Tier::Ultrafast].into_iter().filter(|&tier| offered.offers(tier)) {
                let mut faster = model.clone();
                faster.id = format!("{}{SUFFIX}{}", model.id, tier.wire());
                faster.name = format!("{} · {}", model.name, tier.title());
                faster.is_default = false;
                speeds.push(faster);
            }
        }
        models.extend(speeds);
    }

    pub(super) async fn openrouter_offers(&self, model: &str, tier: Tier) -> bool {
        self.openrouter_speed()
            && self.openrouter_endpoints().await.get(model).is_some_and(|e| e.offers(tier))
    }
}
