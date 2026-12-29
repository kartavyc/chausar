//! Whether a customer paid, from the link to the signed event and back to the provider. Real careers,
//! business, connect and workflows modules over HTTP to a provider on loopback. It speaks Razorpay's
//! and Stripe's formats and signs events the way Stripe does. No account, no money, fictional people.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use chausar_connect::Connect;
use chausar_connect::adapters::payments::{Razorpay, Stripe};
use chausar_kernel::testkit::{self, START};
use chausar_kernel::{Actor, Clock, Code, Ctx, Home, Kernel, Module};
use chausar_server::Routes;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Invented for the test. No price is configured anywhere.
const AMOUNT: i64 = 12_345;
const RAZORPAY: &str = "rzp_fixture_cedar";
const STRIPE: &str = "rk_fixture_cedar";

#[derive(Default)]
struct Remote {
    /// Razorpay links by id, as its API returns them.
    links: HashMap<String, Value>,
    /// Stripe prices, links and sessions.
    prices: HashMap<String, Value>,
    plinks: HashMap<String, Value>,
    sessions: Vec<Value>,
    /// Times somebody asked whether a link was paid.
    asked: usize,
    down: bool,
    /// Hold the next payment detail response after taking its snapshot.
    hold: Option<tokio::sync::oneshot::Receiver<()>>,
    reads: usize,
    returned: i64,
}
#[derive(Clone, Default)]
struct Provider(Arc<Mutex<Remote>>);
type Reply = Result<Json<Value>, StatusCode>;

fn bearer(h: &HeaderMap) -> Result<(), StatusCode> {
    let ok =
        h.get("authorization").and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("Bearer rk_"));
    if ok { Ok(()) } else { Err(StatusCode::UNAUTHORIZED) }
}
fn basic(h: &HeaderMap) -> Result<(), StatusCode> {
    let ok = h.get("authorization").and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("Basic "));
    if ok { Ok(()) } else { Err(StatusCode::UNAUTHORIZED) }
}
impl Provider {
    fn change(&self, f: impl FnOnce(&mut Remote)) {
        f(&mut self.0.lock().unwrap());
    }
    fn asked(&self) -> usize {
        self.0.lock().unwrap().asked
    }
    fn reading(&self) -> Result<std::sync::MutexGuard<'_, Remote>, StatusCode> {
        let mut r = self.0.lock().unwrap();
        r.asked += 1;
        if r.down { Err(StatusCode::SERVICE_UNAVAILABLE) } else { Ok(r) }
    }
    /// Somebody pays a Razorpay link in full.
    fn pay(&self, link: &str) {
        self.change(|r| {
            let l = r.links.get_mut(link).unwrap();
            l["status"] = json!("paid");
            l["amount_paid"] = l["amount"].clone();
            l["payments"] =
                json!([{"payment_id": format!("pay_{link}"), "amount": l["amount"], "status": "captured"}]);
        });
    }
    /// Somebody completes a Stripe checkout for this link. Gives the event that says so.
    fn check_out(&self, link: &str) -> Value {
        let mut r = self.0.lock().unwrap();
        let l = r.plinks[link].clone();
        let n = r.sessions.len() + 1;
        let session = json!({
            "id": format!("cs_fixture_{n}"), "object": "checkout.session", "payment_link": link, "payment_status": "paid",
            "payment_intent": {"id":"pi_fixture", "livemode": true, "latest_charge": {
                "id":"ch_fixture", "payment_intent":"pi_fixture", "status":"succeeded",
                "livemode": true, "captured": true, "paid": true, "disputed":false,
                "amount":l["amount"], "amount_captured":l["amount"], "currency":l["currency"], "amount_refunded":0,
            }},
            "amount_total": l["amount"], "currency": l["currency"], "metadata": l["metadata"], "livemode": true,
        });
        r.sessions.insert(0, session.clone());
        json!({"id": format!("evt_fixture_{n}"), "type": "checkout.session.completed", "data": {"object": session}})
    }
    async fn serve(&self) -> String {
        async fn razorpay_list(h: HeaderMap) -> Reply {
            basic(&h).map(|()| Json(json!({"payment_links": []})))
        }
        async fn razorpay_make(State(p): State<Provider>, h: HeaderMap, Json(b): Json<Value>) -> Reply {
            basic(&h)?;
            let mut r = p.0.lock().unwrap();
            let id = format!("plink_rzp_{}", r.links.len() + 1);
            let link = json!({
                "id": id, "short_url": format!("https://pay.example/{id}"), "status": "created", "amount": b["amount"],
                "amount_paid": 0, "currency": b["currency"], "reference_id": b["reference_id"], "notes": b["notes"], "payments": null,
            });
            r.links.insert(id, link.clone());
            Ok(Json(link))
        }
        async fn razorpay_one(State(p): State<Provider>, h: HeaderMap, Path(id): Path<String>) -> Reply {
            basic(&h)?;
            p.reading()?.links.get(&id).cloned().map(Json).ok_or(StatusCode::NOT_FOUND)
        }
        async fn razorpay_payment(State(p): State<Provider>, h: HeaderMap, Path(id): Path<String>) -> Reply {
            basic(&h)?;
            let (returned, hold) = {
                let mut r = p.0.lock().unwrap();
                if r.down {
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                }
                r.reads += 1;
                (r.returned, r.hold.take())
            };
            if let Some(hold) = hold {
                let _ = hold.await;
            }
            Ok(Json(json!({"id":id,"amount":AMOUNT,"currency":"INR","captured":true,
                "status": if returned == AMOUNT { "refunded" } else { "captured" },
                "amount_refunded":returned})))
        }
        async fn stripe_make(
            State(p): State<Provider>,
            h: HeaderMap,
            uri: Uri,
            Form(f): Form<HashMap<String, String>>,
        ) -> Reply {
            bearer(&h)?;
            let mut r = p.0.lock().unwrap();
            if uri.path().ends_with("prices") {
                let id = format!("price_{}", r.prices.len() + 1);
                let price = json!({"id": id, "amount": f["unit_amount"].parse::<i64>().unwrap(), "currency": f["currency"]});
                r.prices.insert(id, price.clone());
                return Ok(Json(price));
            }
            let id = format!("plink_str_{}", r.plinks.len() + 1);
            let price = r.prices[&f["line_items[0][price]"]].clone();
            let link = json!({
                "id": id, "url": format!("https://buy.example/{id}"), "active": true, "amount": price["amount"], "currency": price["currency"],
                "metadata": {"chausar_reference": f.get("metadata[chausar_reference]")},
            });
            r.plinks.insert(id, link.clone());
            Ok(Json(link))
        }
        async fn stripe_list(h: HeaderMap) -> Reply {
            bearer(&h).map(|()| Json(json!({"data": []})))
        }
        async fn stripe_sessions(
            State(p): State<Provider>,
            h: HeaderMap,
            Query(q): Query<HashMap<String, String>>,
        ) -> Reply {
            bearer(&h)?;
            let r = p.reading()?;
            let limit: usize = q["limit"].parse().unwrap();
            let all: Vec<&Value> =
                r.sessions.iter().filter(|s| s["payment_link"] == q["payment_link"].as_str()).collect();
            Ok(Json(
                json!({"data": all.iter().take(limit).collect::<Vec<_>>(), "has_more": all.len() > limit}),
            ))
        }
        serve(
            Router::new()
                .route("/v1/payment_links", get(razorpay_list).post(razorpay_make))
                .route("/v1/payment_links/{id}", get(razorpay_one))
                .route("/v1/payments/{id}", get(razorpay_payment))
                .route("/stripe/v1/prices", post(stripe_make))
                .route("/stripe/v1/payment_links", get(stripe_list).post(stripe_make))
                .route("/stripe/v1/checkout/sessions", get(stripe_sessions))
                .with_state(self.clone()),
        )
        .await
    }
}
async fn serve(r: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    at
}

struct Desk {
    k: Kernel,
    c: Ctx,
    home: Home,
    /// Where the provider delivers events: the engine's own hook address.
    hooks: String,
}
impl Desk {
    async fn open(home: Home, at: i64, provider: &str) -> Desk {
        let connect = Connect::with(vec![Arc::new(Razorpay::new()), Arc::new(Stripe::new())]);
        connect.hub().set_base("razorpay", provider);
        connect.hub().set_base("stripe", &format!("{provider}/stripe"));
        let modules: Vec<Box<dyn Module>> = vec![
            Box::new(chausar_careers::Careers {
                timers: false,
                bases: Default::default(),
                submitters: vec![],
                bridge: None,
            }),
            Box::new(chausar_business::Business),
            Box::new(connect),
            Box::new(chausar_workflows::Workflows),
        ];
        let k = testkit::open(home.clone(), Clock::manual(at), modules);
        k.start().await.expect("starts");
        let hooks = serve(chausar_workflows::Hooks.routes(&k)).await;
        Desk { c: testkit::owner(&k), k, home, hooks }
    }
    async fn restart(self, provider: &str) -> Desk {
        let at = self.k.now();
        self.k.shutdown().await;
        Self::open(self.home, at, provider).await
    }
    async fn ok(&self, op: &str, i: Value) -> Value {
        self.c.call(op, i).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }
    async fn connect(&self, connector: &str, values: Value) -> String {
        let form = self.ok("connections.start", json!({"connector": connector})).await;
        let id = form["connection_id"].as_str().unwrap().to_string();
        let done = self.ok("connections.finish", json!({"connection_id": id, "values": values})).await;
        assert_eq!(done["connection"]["state"], "ready", "{done}");
        id
    }
    async fn person(&self, name: &str, phone: &str) -> String {
        let p = self.ok("careers.candidate_create", json!({"name": name, "phone": phone})).await;
        self.calm().await;
        p["id"].as_str().unwrap().into()
    }
    /// Make a payment link for somebody. Gives its id.
    async fn link(&self, provider: &str, whom: &str, key: &str) -> String {
        let made = self
            .ok(
                &format!("{provider}.create_link"),
                json!({"amount": {"minor": AMOUNT, "currency": "INR"}, "description": "Fictional service", "reference": whom, "key": key}),
            )
            .await;
        made["id"].as_str().unwrap().into()
    }
    /// What the owner types into the books.
    async fn entry(&self, reference: &str, minor: i64, currency: &str) -> String {
        let p = self
            .ok(
                "money.payment_record",
                json!({"method": "payment_link", "reference": reference, "amount_minor": minor, "currency": currency}),
            )
            .await;
        p["id"].as_str().unwrap().into()
    }
    /// The candidate's record in Chausar, as the Payment records section reads it.
    async fn record(&self, who: &str) -> Value {
        let c = self.ok("careers.candidate", json!({"id": who})).await;
        let q = json!({"type": "candidate", "where": [{"field": "label", "op": "eq", "value": c["candidate"]["ref"]}]});
        let found = self.ok("objects.query", q).await;
        self.ok("objects.get", json!({"id": found["rows"][0]["id"], "links": true})).await
    }
    async fn linked(&self, who: &str, rel: &str) -> Vec<String> {
        self.calm().await;
        let r = self.record(who).await;
        let links = r["links"].as_array().unwrap();
        links
            .iter()
            .filter(|l| l["rel"] == rel && l["direction"] == "out")
            .map(|l| l["id"].as_str().unwrap().into())
            .collect()
    }
    async fn confirmed(&self, who: &str, payment: &str) -> bool {
        let a = self.ok("careers.payment_check", json!({"candidate_id": who, "payment_id": payment})).await;
        let says = if a["confirmed"] == true { "confirmed this payment" } else { "haven't verified" };
        assert!(a["text"].as_str().unwrap().contains(says), "{a}");
        a["confirmed"] == true
    }
    async fn claims(&self) -> usize {
        let all = self.ok("careers.flags", json!({})).await;
        all.as_array().unwrap().iter().filter(|f| f["kind"] == "money" && f["state"] == "open").count()
    }
    fn count(&self, sql: &str) -> i64 {
        self.k.db().read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).unwrap()
    }
    fn proofs(&self) -> i64 {
        self.count("SELECT count(*) FROM careers_settings WHERE key GLOB 'payment:*'")
    }
    async fn calm(&self) {
        for _ in 0..3 {
            testkit::eventually("everything to settle", || {
                self.count("SELECT (SELECT count(*) FROM jobs WHERE state='running' OR (state='queued' AND run_at<=(SELECT max(at) FROM events))) + (SELECT count(*) FROM event_cursors WHERE seq<(SELECT coalesce(max(seq),0) FROM events))") == 0
            })
            .await;
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    }
    async fn deliver(&self, path: &str, signature: String, body: &str) -> (u16, Value) {
        let r = reqwest::Client::new()
            .post(format!("{}{path}", self.hooks))
            .header("content-type", "application/json")
            .header("stripe-signature", signature)
            .body(body.to_string())
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }
    async fn done(&self, run: &Value) -> Value {
        for _ in 0..2000 {
            let r = self.ok("workflows.run_get", json!({"id": run})).await;
            match r["state"].as_str().unwrap() {
                "done" => return r,
                "failed" => panic!("{r}"),
                _ => tokio::time::sleep(std::time::Duration::from_millis(10)).await,
            }
        }
        panic!("the workflow did not finish");
    }
}

/// `Stripe-Signature`, over the time and the exact bytes.
fn sign(secret: &str, at: i64, body: &str) -> String {
    let t = at / 1000;
    let mut m = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    m.update(format!("{t}.{body}").as_bytes());
    format!("t={t},v1={}", hex::encode(m.finalize().into_bytes()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_signed_payment_event_confirms_one_entry_once_and_after_reopening() {
    let provider = Provider::default();
    let at = provider.serve().await;
    let d = Desk::open(testkit::temp_home(), START, &at).await;
    d.connect("stripe", json!({"key": STRIPE})).await;
    let mira = d.person("Mira Example", "+447700900081").await;
    let link = d.link("stripe", &mira, "mira-1").await;

    // An entry with the right link and amount is in the books at once. Nobody has paid.
    let entry = d.entry(&link, AMOUNT, "INR").await;
    let record = d.record(&mira).await["id"].clone();
    d.ok("objects.link", json!({"from": record, "rel": "payment", "to": entry})).await;
    assert!(!d.confirmed(&mira, &entry).await);
    assert_eq!((d.claims().await, d.proofs()), (1, 0));
    let books = d.ok("money.summary", json!({})).await["received"].clone();
    assert_eq!(books["INR"]["minor"], AMOUNT, "the books count what the owner typed");
    // Nobody writes the confirmation by hand, not even the owner.
    let forged = json!({"from": record, "rel": "confirmed_payments", "to": entry});
    assert_eq!(d.c.call("objects.link", forged).await.unwrap_err().code, Code::NotAllowedNow);
    assert!(d.linked(&mira, "confirmed_payments").await.is_empty());

    // The provider's event starts a check. The event itself confirms nothing.
    let flow = json!({
        "nodes": [
            {"id": "paid", "kind": "trigger", "config": {"on": "webhook", "check": "signature", "only": [{"path": "type", "equals": "checkout.session.completed"}]}},
            {"id": "entry", "kind": "tool", "config": {"tool": "objects.query", "input": {"type": "payment", "where": [{"field": "reference", "op": "eq", "value": "{{ trigger.body.data.object.payment_link }}"}]}}},
            {"id": "check", "kind": "tool", "config": {"tool": "careers.payment_check", "input": {
                "candidate_id": "{{ trigger.body.data.object.metadata.chausar_reference }}", "payment_id": "{{ nodes.entry.output.rows[0].id }}"}}},
        ],
        "edges": [{"from": "paid", "to": "entry"}, {"from": "entry", "to": "check"}],
    });
    let w = d.ok("workflows.save", json!({"title": "Check payments", "definition": flow})).await;
    d.ok("workflows.publish", json!({"id": w["id"]})).await;
    let hook = d.ok("workflows.hook_secret", json!({"workflow_id": w["id"], "node_id": "paid"})).await;
    let (path, secret) = (hook["path"].as_str().unwrap(), hook["secret"].as_str().unwrap());

    // Signed, but the provider itself has no such payment: still not confirmed.
    let now = d.k.now();
    let claim = json!({"id": "evt_false", "type": "checkout.session.completed", "data": {"object": {
        "payment_link": link, "payment_status": "paid", "amount_total": AMOUNT, "currency": "inr", "metadata": {"chausar_reference": mira}}}})
    .to_string();
    let (code, run) = d.deliver(path, sign(secret, now, &claim), &claim).await;
    assert_eq!(code, 202, "{run}");
    d.done(&run["run_id"]).await;
    assert_eq!(d.proofs(), 0);

    let body = provider.check_out(&link).to_string();
    let asked = provider.asked();
    let changed = body.replace(&AMOUNT.to_string(), "99999");
    for (signature, body) in [
        (sign("whsec_somebody_else_entirely", now, &body), &body),
        (sign(secret, now, &body), &changed),
        (sign(secret, now - 3_600_000, &body), &body),
    ] {
        assert_eq!(d.deliver(path, signature, body).await.0, 401);
    }
    d.calm().await;
    assert_eq!((provider.asked(), d.proofs()), (asked, 0), "a refused event does nothing");

    let (code, run) = d.deliver(path, sign(secret, now, &body), &body).await;
    assert_eq!(code, 202, "{run}");
    d.done(&run["run_id"]).await;
    assert_eq!((provider.asked(), d.proofs(), d.claims().await), (asked + 1, 1, 0));
    // The person's own link survives the update that adds the confirmation.
    assert_eq!(d.linked(&mira, "confirmed_payments").await, std::slice::from_ref(&entry));
    assert_eq!(d.linked(&mira, "payment").await, std::slice::from_ref(&entry));

    // The same delivery again, the same event signed anew, and many people asking at once.
    let runs = d.count("SELECT count(*) FROM workflow_runs");
    for t in [now, now + 60_000] {
        let (code, said) = d.deliver(path, sign(secret, t, &body), &body).await;
        assert_eq!((code, &said["duplicate"]), (200, &json!(true)));
    }
    let twice =
        tokio::join!(d.confirmed(&mira, &entry), d.confirmed(&mira, &entry), d.confirmed(&mira, &entry));
    assert!(twice.0 || twice.1 || twice.2);
    assert_eq!(provider.asked(), asked + 4);
    let asked = provider.asked();
    assert_eq!(d.count("SELECT count(*) FROM workflow_runs"), runs);

    // Reading after restart and replaying a duplicate do no provider work.
    // An explicit refresh can no longer confirm while offline.
    let d = d.restart(&at).await;
    provider.change(|r| r.down = true);
    let (code, said) = d.deliver(path, sign(secret, now + 120_000, &body), &body).await;
    assert_eq!((code, &said["duplicate"]), (200, &json!(true)));
    assert_eq!(d.linked(&mira, "confirmed_payments").await, std::slice::from_ref(&entry));
    assert_eq!(provider.asked(), asked);
    assert!(!d.confirmed(&mira, &entry).await);
    assert_eq!((provider.asked(), d.proofs(), d.claims().await), (asked + 1, 1, 1));
    assert!(d.linked(&mira, "confirmed_payments").await.is_empty());
    assert_eq!(d.ok("money.summary", json!({})).await["received"], books, "confirming adds no money");

    // An accidental repeat adds nothing. Even an explicitly reviewed second
    // entry for the same link cannot reuse the first payment's provider proof.
    let mut repeat = json!({
        "method": "payment_link", "reference": link, "amount_minor": AMOUNT, "currency": "INR",
    });
    let conflict = d.c.call("money.payment_record", repeat.clone()).await.unwrap_err();
    assert_eq!(conflict.code, Code::Conflict);
    let data = conflict.data.unwrap();
    assert_eq!(data["code"], "PAYMENT_DUPLICATE");
    assert_eq!(data["matches"][0]["payment"], entry);
    assert_eq!(d.ok("money.summary", json!({})).await["received"], books);
    repeat["reviewed_duplicate"] = data["review"].clone();
    let again = d.ok("money.payment_record", repeat).await["id"].as_str().unwrap().to_owned();
    assert_ne!(again, entry);
    assert!(!d.confirmed(&mira, &again).await);
    assert_eq!((provider.asked(), d.proofs()), (asked + 1, 1));

    // A proof without the receipt of making the link, as in a copied workspace, counts for nothing.
    d.k.db().write(|tx| Ok(tx.execute("DELETE FROM receipts", [])?)).unwrap();
    assert!(!d.confirmed(&mira, &entry).await);
    let ws = testkit::first_workspace(&d.k);
    assert!(d.k.db().read(|c| chausar_careers::payments::confirmed(c, &ws, &mira)).unwrap().is_empty());
    d.k.shutdown().await;
}

/// This workspace has candidate records from before they could hold confirmed payments.
async fn declared_earlier(d: &Desk, provider: &str) {
    let new = Desk::open(testkit::temp_home(), START, provider).await;
    new.person("Somebody Example", "+447700900083").await;
    let mut kind = new.ok("objects.type_get", json!({"name": "candidate"})).await;
    new.k.shutdown().await;
    let fields = kind["fields"].as_array_mut().unwrap();
    let had = fields.len();
    fields.retain(|f| f["key"] != "confirmed_payments");
    assert_eq!(fields.len(), had - 1);
    kind.as_object_mut()
        .unwrap()
        .retain(|k, v| !v.is_null() && !["builtin", "managed", "version"].contains(&k.as_str()));
    let careers = d.k.ctx(Actor::system("careers"), Some(d.c.workspace().unwrap()));
    careers.call("objects.type_save", kind).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn anything_that_differs_from_the_provider_stays_unverified() {
    let provider = Provider::default();
    let at = provider.serve().await;
    let d = Desk::open(testkit::temp_home(), START, &at).await;
    declared_earlier(&d, &at).await;
    let account = d.connect("razorpay", json!({"key_id": RAZORPAY, "key_secret": "fixture"})).await;
    let mira = d.person("Mira Example", "+447700900081").await;
    let omar = d.person("Omar Example", "+447700900082").await;

    // The entry is wrong, or is somebody else's. The provider is not even asked.
    let typed = d.entry("plink_typed_in", AMOUNT, "INR").await;
    assert!(!d.confirmed(&mira, &typed).await);
    let link = d.link("razorpay", &mira, "wrong-entry").await;
    provider.pay(&link);
    for (minor, currency) in [(AMOUNT + 1, "INR"), (AMOUNT, "USD")] {
        let e = d.entry(&link, minor, currency).await;
        assert!(!d.confirmed(&mira, &e).await, "{minor} {currency}");
    }
    let right = d.entry(&link, AMOUNT, "INR").await;
    assert!(!d.confirmed(&omar, &right).await, "the link was made for Mira");
    let cash = d
        .ok(
            "money.payment_record",
            json!({"method": "cash", "reference": link, "amount_minor": AMOUNT, "currency": "INR"}),
        )
        .await;
    assert!(!d.confirmed(&mira, cash["id"].as_str().unwrap()).await);
    assert_eq!(provider.asked(), 0);

    // The provider answers, and one detail is different each time.
    let other = |k: &str, v: Value| (k.to_string(), v);
    for (i, (field, value)) in [
        other("id", json!("plink_other")),
        other("status", json!("created")),
        other("amount", json!(AMOUNT + 1)),
        other("amount_paid", json!(AMOUNT - 1)),
        other("currency", json!("USD")),
        other("notes", json!({"chausar_reference": omar})),
        other("notes", json!({})),
        other("payments", json!(null)),
        other("payments", json!([{"payment_id": "pay_1", "status": "failed"}])),
        other("payments", json!([{"payment_id": "pay_1", "status": "captured"}, {"payment_id": "pay_2", "status": "captured"}])),
    ]
    .into_iter()
    .enumerate()
    {
        let link = d.link("razorpay", &mira, &format!("differs-{i}")).await;
        provider.pay(&link);
        let mut before = Value::Null;
        provider.change(|r| {
            let l = r.links.get_mut(&link).unwrap();
            before = l.clone();
            l[&field] = value.clone();
        });
        let entry = d.entry(&link, AMOUNT, "INR").await;
        assert!(!d.confirmed(&mira, &entry).await, "{field}: {value}");
        assert_eq!(provider.asked(), i + 1);
        assert_eq!(d.proofs(), 0);
        // Only that detail was in the way.
        if i == 0 {
            provider.change(|r| drop(r.links.insert(link.clone(), before)));
            assert!(d.confirmed(&mira, &entry).await);
            assert_eq!(d.linked(&mira, "confirmed_payments").await, [entry]);
            d.k.db().write(|tx| Ok(tx.execute("DELETE FROM careers_settings WHERE key GLOB 'payment:*'", [])?)).unwrap();
            provider.change(|r| r.asked = 1);
        }
    }

    // Away for a moment is not a no.
    provider.change(|r| r.down = true);
    assert!(!d.confirmed(&mira, &right).await);
    provider.change(|r| r.down = false);
    assert!(d.confirmed(&mira, &right).await);

    // Entries linked to somebody else's record are theirs to sort out first.
    let shared = d.link("razorpay", &mira, "shared").await;
    provider.pay(&shared);
    let entry = d.entry(&shared, AMOUNT, "INR").await;
    let theirs = d.record(&omar).await["id"].clone();
    d.ok("objects.link", json!({"from": theirs, "rel": "payment", "to": entry})).await;
    assert!(!d.confirmed(&mira, &entry).await);

    // Another account cannot vouch for the first one's link, and test money is not money.
    let left = d.link("razorpay", &mira, "left-behind").await;
    provider.pay(&left);
    let entry = d.entry(&left, AMOUNT, "INR").await;
    d.ok("connections.remove", json!({"id": account})).await;
    d.connect("razorpay", json!({"key_id": "rzp_test_cedar", "key_secret": "fixture"})).await;
    let asked = provider.asked();
    assert!(!d.confirmed(&mira, &entry).await);
    assert_eq!(provider.asked(), asked);
    let practice = d.link("razorpay", &mira, "practice").await;
    provider.pay(&practice);
    let entry = d.entry(&practice, AMOUNT, "INR").await;
    assert!(!d.confirmed(&mira, &entry).await);
    assert_eq!(provider.asked(), asked + 1);

    // Forgetting the person forgets the proof.
    assert_eq!(d.proofs(), 1);
    d.ok("careers.candidate_erase", json!({"id": mira, "why": "they asked"})).await;
    assert_eq!(d.proofs(), 0);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stripe_link_opened_or_paid_again_is_read_correctly() {
    let provider = Provider::default();
    let at = provider.serve().await;
    let d = Desk::open(testkit::temp_home(), START, &at).await;
    d.connect("stripe", json!({"key": STRIPE})).await;
    let mira = d.person("Mira Example", "+447700900081").await;
    let open = |link: &str| json!({"id": "cs_open", "payment_link": link, "payment_status": "unpaid", "livemode": true});

    // Paid, then opened again without paying: the later session does not hide the payment.
    let link = d.link("stripe", &mira, "reopened").await;
    provider.check_out(&link);
    provider.change(|r| r.sessions.insert(0, open(&link)));
    let entry = d.entry(&link, AMOUNT, "INR").await;
    assert!(d.confirmed(&mira, &entry).await);

    // Paid twice, or in test mode: a person decides.
    let link = d.link("stripe", &mira, "twice").await;
    provider.check_out(&link);
    provider.check_out(&link);
    let entry = d.entry(&link, AMOUNT, "INR").await;
    assert!(!d.confirmed(&mira, &entry).await);
    let link = d.link("stripe", &mira, "practice").await;
    provider.check_out(&link);
    provider.change(|r| r.sessions[0]["livemode"] = json!(false));
    let entry = d.entry(&link, AMOUNT, "INR").await;
    assert!(!d.confirmed(&mira, &entry).await);
    d.k.shutdown().await;
}

#[path = "customer_payments/recovery.rs"]
mod recovery;
