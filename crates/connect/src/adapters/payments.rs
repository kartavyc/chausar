//! Payment links with Razorpay and Stripe. Amounts are integer minor units. Each create carries
//! the action key so a repeat returns the same link instead of a second one.

use super::*;
use chausar_kernel::Money;

#[derive(Deserialize, JsonSchema)]
pub struct Link {
    pub amount: Money,
    /// What the payment is for, shown to the customer.
    pub description: String,
    #[serde(default)]
    pub customer_name: Option<String>,
    #[serde(default)]
    pub customer_email: Option<String>,
    #[serde(default)]
    pub customer_phone: Option<String>,
    /// Let the provider message the customer as well (Razorpay only; default no).
    #[serde(default)]
    pub notify: bool,
    /// Business record it is for (invoice, order).
    #[serde(default)]
    pub reference: Option<String>,
    pub key: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct Status {
    pub id: String,
    /// Read refund and dispute information for the underlying payment as well.
    #[serde(default)]
    pub verify: bool,
}

fn link_verbs(name: &str) -> Vec<Verb> {
    vec![
        verb::<Link>(
            "create_link",
            &format!("Create a {name} payment link"),
            Effect::Send,
            "Create a link the customer opens to pay. Share it in a message.",
        )
        .amount("amount")
        .recipient("customer_email,customer_phone"),
        verb::<Status>(
            "link_status",
            &format!("Check a {name} payment link"),
            Effect::Fetch,
            "Whether the link has been paid, with the amount, currency and account the provider reports.",
        ),
    ]
}

fn short_key(key: &str) -> String {
    use sha2::Digest;
    hex::encode(&sha2::Sha256::digest(key.as_bytes())[..12])
}

/// The one item that satisfies `f`. Two payments on one link are never folded into one.
fn only(items: Option<&Value>, f: impl Fn(&Value) -> bool) -> Option<&Value> {
    let mut all = items.and_then(Value::as_array)?.iter().filter(|v| f(v));
    all.next().filter(|_| all.next().is_none())
}
fn upper(v: &Value) -> Option<String> {
    v.as_str().map(str::to_uppercase)
}

// A link can still say paid after a refund. Require the actual payment before
// claiming that the full amount still stands. An ambiguous answer is never a refund.
fn settlement(p: &Value, amount: &Value) -> &'static str {
    let (Some(total), Some(returned)) = (amount.as_i64(), p["amount_refunded"].as_i64()) else {
        return "unknown";
    };
    if total <= 0 || !(0..=total).contains(&returned) {
        return "unknown";
    }
    if p["disputed"] == true || p["status"] == "disputed" {
        "disputed"
    } else if returned == total {
        "reversed"
    } else if returned > 0 {
        "partial_refund"
    } else if p["captured"] == true
        && matches!(p["status"].as_str(), Some("captured" | "succeeded"))
        && p["refunded"] != true
        && p["refund_status"].is_null()
    {
        "confirmed"
    } else {
        "unknown"
    }
}

fn provider_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 255 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

// ---------- Razorpay ----------

pub struct Razorpay(Manifest);

impl Razorpay {
    pub fn new() -> Self {
        Razorpay(Manifest {
            id: "razorpay".into(),
            name: "Razorpay".into(),
            enables: "Send customers payment links for UPI, cards and netbanking in India.".into(),
            category: "payments".into(),
            sign_in: vec![key_sign_in(
                SignInKind::ApiKey,
                "API keys",
                vec![
                    Field::text(
                        "key_id",
                        "Key ID",
                        "Razorpay Dashboard, Account and settings, API keys. Use a test key (rzp_test_) to try it.",
                    ),
                    Field::secret("key_secret", "Key secret", "Shown once when you generate the key."),
                ],
            )],
            scopes: vec![],
            cost: "Razorpay charges a fee per successful payment, about 2% for most methods. No monthly fee."
                .into(),
            setup: strings(&[
                "Sign in to dashboard.razorpay.com.",
                "Generate API keys under Account and settings.",
                "Paste the key ID and secret here. Test keys create links that take no real money.",
            ]),
            capabilities: strings(&[
                "payment link",
                "collect payment",
                "upi",
                "take payment",
                "invoice payment",
            ]),
            triggers: vec![],
            alternatives: strings(&["stripe"]),
            keywords: strings(&[
                "razorpay",
                "payment",
                "payment link",
                "upi",
                "collect money",
                "india",
                "invoice",
            ]),
            verification: Verification::Documented,
            verification_note: None,
            docs_url: "https://razorpay.com/docs/api/payments/payment-links/".into(),
            base_url: "https://api.razorpay.com".into(),
            verbs: link_verbs("Razorpay"),
        })
    }
}

#[async_trait::async_trait]
impl Connector for Razorpay {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let id = c.config_str("key_id").ok_or_else(|| Error::invalid("Paste the key ID."))?;
        let secret = c.secret("key_secret")?;
        // Any authenticated read proves the keys work.
        c.send(
            c.http()
                .get(format!("{}/v1/payment_links", c.base()))
                .basic_auth(&id, Some(secret.expose()))
                .query(&[("count", "1")]),
        )
        .await?;
        Ok(Identity {
            id: id.clone(),
            name: if id.starts_with("rzp_test_") { "Razorpay test mode".into() } else { "Razorpay".into() },
            ..Default::default()
        })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        let id = c.config_str("key_id").ok_or_else(|| Error::invalid("Paste the key ID."))?;
        let secret = c.secret("key_secret")?;
        let auth = |r: reqwest::RequestBuilder| r.basic_auth(&id, Some(secret.expose()));
        match verb {
            "create_link" => {
                let l: Link = parse(input)?;
                let reference = format!("ch_{}", short_key(&l.key));
                let body = json!({
                    "amount": l.amount.minor, "currency": l.amount.currency, "description": l.description,
                    "customer": { "name": l.customer_name, "email": l.customer_email, "contact": l.customer_phone },
                    "notify": { "sms": l.notify, "email": l.notify }, "reference_id": reference,
                    "notes": { "chausar_reference": l.reference },
                });
                let v = match c
                    .send(auth(c.http().post(format!("{}/v1/payment_links", c.base()))).json(&body))
                    .await
                {
                    // Razorpay refuses a reference it has seen: return that link.
                    Err(e) if e.code == Code::InvalidInput || e.code == Code::Conflict => {
                        let found = c
                            .send(
                                auth(c.http().get(format!("{}/v1/payment_links", c.base())))
                                    .query(&[("reference_id", reference.as_str())]),
                            )
                            .await?;
                        found.pointer("/payment_links/0").cloned().ok_or(e)?
                    }
                    other => other?,
                };
                // The receipt keeps whose account the link belongs to, so a later check can ask the same one.
                Ok(json!({ "id": v["id"], "url": v["short_url"], "status": v["status"], "account": id }))
            }
            "link_status" => {
                let s: Status = parse(input)?;
                if !provider_id(&s.id) {
                    return Ok(json!({"paid": false, "settlement": "unknown"}));
                }
                let v = c.send(auth(c.http().get(format!("{}/v1/payment_links/{}", c.base(), s.id)))).await?;
                let payment = only(v.get("payments"), |p| {
                    p["status"] == "captured"
                        || (s.verify && matches!(p["status"].as_str(), Some("refunded" | "disputed")))
                });
                let mut result = "unknown";
                if s.verify
                    && v["id"] == s.id
                    && matches!(v["status"].as_str(), Some("paid" | "refunded" | "reversed"))
                    && (v["amount"] == v["amount_paid"] || v["amount_paid"] == 0)
                    && let Some(item) = payment
                    && item["amount"] == v["amount"]
                    && let Some(pid) = item["payment_id"].as_str().filter(|id| provider_id(id))
                {
                    let p = c.send(auth(c.http().get(format!("{}/v1/payments/{pid}", c.base())))).await?;
                    if p["id"] == pid && p["amount"] == v["amount"] && p["currency"] == v["currency"] {
                        result = settlement(&p, &v["amount"]);
                        if result == "confirmed"
                            && (item["status"] != "captured"
                                || v["status"] != "paid"
                                || v["amount"] != v["amount_paid"])
                        {
                            result = "unknown";
                        }
                    }
                } else if v["status"] == "created" && v["amount_paid"] == 0 && payment.is_none() {
                    result = "pending";
                }
                Ok(json!({
                    "id": v["id"], "status": v["status"], "paid": v["status"] == "paid",
                    "amount": v["amount"], "amount_paid": v["amount_paid"], "currency": upper(&v["currency"]),
                    "reference": v.pointer("/notes/chausar_reference"), "payment_id": payment.map(|p| &p["payment_id"]),
                    "account": id, "test": id.starts_with("rzp_test_"), "settlement": result,
                }))
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}

// ---------- Stripe ----------

pub struct Stripe(Manifest);

/// A restricted key cannot read the account's own id, so the key stands for it.
fn stripe_account(key: &str) -> String {
    format!("stripe:{}", &short_key(key)[..8])
}

impl Stripe {
    pub fn new() -> Self {
        Stripe(Manifest {
            id: "stripe".into(),
            name: "Stripe".into(),
            enables: "Send customers payment links for cards and wallets in many countries.".into(),
            category: "payments".into(),
            sign_in: vec![key_sign_in(
                SignInKind::ApiKey,
                "Restricted API key",
                vec![Field::secret("key", "Restricted key", "Stripe Dashboard, Developers, API keys: create a restricted key with write access to Prices and Payment Links. Use a test key (rk_test_) to try it.")],
            )],
            scopes: vec![scope("payment_links: write", "Create payment links."), scope("prices: write", "Create the price a link charges.")],
            cost: "Stripe charges a fee per successful payment, which varies by country and card. No monthly fee.".into(),
            setup: strings(&["Sign in to dashboard.stripe.com.", "Create a restricted key with Prices and Payment Links set to write.", "Paste it here. Test keys create links that take no real money."]),
            capabilities: strings(&["payment link", "collect payment", "take card payments"]),
            triggers: vec![],
            alternatives: strings(&["razorpay"]),
            keywords: strings(&["stripe", "payment", "payment link", "card", "collect money", "checkout"]),
            verification: Verification::Documented,
            verification_note: None,
            docs_url: "https://docs.stripe.com/api/payment-link".into(),
            base_url: "https://api.stripe.com".into(),
            verbs: link_verbs("Stripe"),
        })
    }
}

#[async_trait::async_trait]
impl Connector for Stripe {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let key = c.secret("key")?;
        c.send(
            c.http()
                .get(format!("{}/v1/payment_links", c.base()))
                .bearer_auth(key.expose())
                .query(&[("limit", "1")]),
        )
        .await?;
        let test = key.expose().contains("_test_");
        Ok(Identity {
            id: stripe_account(key.expose()),
            name: if test { "Stripe test mode".into() } else { "Stripe".into() },
            ..Default::default()
        })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        let key = c.secret("key")?;
        let b = c.base();
        match verb {
            "create_link" => {
                let l: Link = parse(input)?;
                let ik = short_key(&l.key);
                let price = c
                    .send(
                        c.http()
                            .post(format!("{b}/v1/prices"))
                            .bearer_auth(key.expose())
                            .header("Idempotency-Key", format!("price-{ik}"))
                            .form(&[
                                ("unit_amount", l.amount.minor.to_string()),
                                ("currency", l.amount.currency.to_lowercase()),
                                ("product_data[name]", l.description.clone()),
                            ]),
                    )
                    .await?;
                let mut form = vec![
                    ("line_items[0][price]", price["id"].as_str().unwrap_or_default().to_string()),
                    ("line_items[0][quantity]", "1".into()),
                ];
                if let Some(r) = &l.reference {
                    form.push(("metadata[chausar_reference]", r.clone()));
                }
                let v = c
                    .send(
                        c.http()
                            .post(format!("{b}/v1/payment_links"))
                            .bearer_auth(key.expose())
                            .header("Idempotency-Key", format!("link-{ik}"))
                            .form(&form),
                    )
                    .await?;
                Ok(
                    json!({ "id": v["id"], "url": v["url"], "status": if v["active"].as_bool() == Some(true) { "created" } else { "inactive" }, "account": stripe_account(key.expose()) }),
                )
            }
            "link_status" => {
                let s: Status = parse(input)?;
                // Keep the session id used by existing receipts. A paid session alone
                // cannot tell us whether the charge has since been refunded.
                let mut query = vec![("payment_link", s.id.as_str()), ("limit", "100")];
                if s.verify {
                    query.push(("expand[]", "data.payment_intent.latest_charge"));
                }
                let v = c
                    .send(
                        c.http()
                            .get(format!("{b}/v1/checkout/sessions"))
                            .bearer_auth(key.expose())
                            .query(&query),
                    )
                    .await?;
                let is_paid = |p: &Value| p["payment_status"] == "paid";
                let paid = v["data"].as_array().is_some_and(|a| a.iter().any(is_paid));
                let complete = v["has_more"] == false
                    && v["data"].as_array().is_some_and(|items| {
                        items.iter().all(|p| {
                            p["payment_link"] == s.id
                                && matches!(p["payment_status"].as_str(), Some("unpaid" | "paid"))
                        })
                    });
                let one = only(v.get("data"), is_paid).filter(|_| complete);
                let result = if let Some(session) = one {
                    let intent = &session["payment_intent"];
                    let charge = &intent["latest_charge"];
                    if intent["id"].as_str().is_some_and(provider_id)
                        && charge["id"].as_str().is_some_and(provider_id)
                        && charge["payment_intent"] == intent["id"]
                        && intent["livemode"] == true
                        && charge["livemode"] == true
                        && charge["paid"] == true
                        && charge["disputed"].is_boolean()
                        && charge["currency"] == session["currency"]
                        && charge["amount"] == session["amount_total"]
                        && charge["amount_captured"] == session["amount_total"]
                    {
                        settlement(charge, &session["amount_total"])
                    } else {
                        "unknown"
                    }
                } else if complete && !paid {
                    "pending"
                } else {
                    "unknown"
                };
                let of = |k: &str| one.map(|p| &p[k]);
                Ok(json!({
                    // The provider's own word for which link this is, not the id that was asked about.
                    "id": one.map_or(json!(s.id), |p| p["payment_link"].clone()),
                    "status": if paid { "paid" } else { "created" }, "paid": paid,
                    "amount": of("amount_total"), "amount_paid": of("amount_total"),
                    "currency": one.and_then(|p| upper(&p["currency"])),
                    "reference": one.and_then(|p| p.pointer("/metadata/chausar_reference")),
                    "payment_id": of("id"), "account": stripe_account(key.expose()),
                    "charge_id": one.and_then(|p| p.pointer("/payment_intent/latest_charge/id")),
                    "test": key.expose().contains("_test_") || one.is_some_and(|p| p["livemode"] != true),
                    "settlement": result,
                }))
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}
