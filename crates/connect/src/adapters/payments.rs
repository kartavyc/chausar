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
                let v = c.send(auth(c.http().get(format!("{}/v1/payment_links/{}", c.base(), s.id)))).await?;
                let payment = only(v.get("payments"), |p| p["status"] == "captured");
                Ok(json!({
                    "id": v["id"], "status": v["status"], "paid": v["status"] == "paid",
                    "amount": v["amount"], "amount_paid": v["amount_paid"], "currency": upper(&v["currency"]),
                    "reference": v.pointer("/notes/chausar_reference"), "payment_id": payment.map(|p| &p["payment_id"]),
                    "account": id, "test": id.starts_with("rzp_test_"),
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
                // A link is paid once a completed Checkout Session exists for it. Somebody can open
                // the link again afterwards, so the latest session alone does not say.
                let v = c
                    .send(
                        c.http()
                            .get(format!("{b}/v1/checkout/sessions"))
                            .bearer_auth(key.expose())
                            .query(&[("payment_link", s.id.as_str()), ("limit", "100")]),
                    )
                    .await?;
                let is_paid = |p: &Value| p["payment_status"] == "paid";
                let paid = v["data"].as_array().is_some_and(|a| a.iter().any(is_paid));
                // With more pages unread there may be a second payment: say it is paid, not which one.
                let one = only(v.get("data"), is_paid).filter(|_| v["has_more"] != true);
                let of = |k: &str| one.map(|p| &p[k]);
                Ok(json!({
                    // The provider's own word for which link this is, not the id that was asked about.
                    "id": one.map_or(json!(s.id), |p| p["payment_link"].clone()),
                    "status": if paid { "paid" } else { "created" }, "paid": paid,
                    "amount": of("amount_total"), "amount_paid": of("amount_total"),
                    "currency": one.and_then(|p| upper(&p["currency"])),
                    "reference": one.and_then(|p| p.pointer("/metadata/chausar_reference")),
                    "payment_id": of("id"), "account": stripe_account(key.expose()),
                    "test": one.map_or(key.expose().contains("_test_"), |p| p["livemode"] != true),
                }))
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}
