use super::*;

impl Desk {
    async fn review(&self, who: &str, payment: &str) -> Value {
        let records = self.ok("careers.payment_reviews", json!({"candidate_id":who})).await;
        assert_eq!(records.as_array().unwrap().len(), 1);
        assert_eq!(records[0]["candidate_id"], who);
        assert_eq!(records[0]["payment_id"], payment);
        records[0].clone()
    }

    async fn refresh(&self, who: &str, payment: &str, status: &str) -> Value {
        self.k.clock().advance(60_000);
        let answer = self.ok("careers.payment_check", json!({"candidate_id":who,"payment_id":payment})).await;
        assert_eq!(answer["status"], status, "{answer}");
        assert_eq!(answer["confirmed"], status == "confirmed");
        let r = self.review(who, payment).await;
        assert_eq!(r["status"], status);
        assert_eq!(r["checked_at"], self.k.now());
        assert_eq!(self.ok("careers.payment_reviews", json!({})).await, json!([r]));
        r
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_link_same_session_and_same_charge_through_dispute_refund_and_outage() {
    let provider = Provider::default();
    let at = provider.serve().await;
    let d = Desk::open(testkit::temp_home(), START, &at).await;
    let account = d.connect("stripe", json!({"key":STRIPE})).await;
    let who = d.person("Mira Example", "+447700900081").await;
    let link = d.link("stripe", &who, "one").await;
    let payment = d.entry(&link, AMOUNT, "INR").await;
    let books = d.ok("money.summary", json!({})).await["received"].clone();
    let waiting = d.refresh(&who, &payment, "pending").await;
    assert!(waiting["first_confirmed_at"].is_null());
    provider.check_out(&link);
    let first = d.refresh(&who, &payment, "confirmed").await;
    assert_eq!(first["first_confirmed_at"], d.k.now());
    assert_eq!(first["provider_payment_id"], "cs_fixture_1");
    assert_eq!(first["amount"], json!({"minor":AMOUNT,"currency":"INR"}));
    assert!(!first.to_string().contains("stripe:"));
    assert!(testkit::agent(&d.k, "helper").call("careers.payment_reviews", json!({})).await.is_err());

    // A database from before refresh was available has only the immutable proof.
    d.k.db()
        .write(|tx| Ok(tx.execute("DELETE FROM careers_settings WHERE key GLOB 'payment_check:*'", [])?))
        .unwrap();
    let historical = d.review(&who, &payment).await;
    assert_eq!(historical["status"], "unknown");
    assert_eq!(historical["first_confirmed_at"], first["first_confirmed_at"]);
    let again = d.refresh(&who, &payment, "confirmed").await;
    assert_eq!(again["first_confirmed_at"], first["first_confirmed_at"]);
    assert_eq!(again["last_confirmed_at"], d.k.now());

    let change = |field: &str, value: Value| {
        provider.change(|r| r.sessions[0]["payment_intent"]["latest_charge"][field] = value)
    };
    change("disputed", json!(true));
    d.refresh(&who, &payment, "disputed").await;
    assert!(d.linked(&who, "confirmed_payments").await.is_empty());
    change("disputed", json!(false));
    change("amount_refunded", json!(12));
    d.refresh(&who, &payment, "partial_refund").await;
    change("amount_refunded", Value::Null);
    d.refresh(&who, &payment, "unknown").await;
    // A different session on the same link cannot stand for this refund.
    change("amount_refunded", json!(AMOUNT));
    provider.change(|r| r.sessions[0]["id"] = json!("cs_other"));
    d.refresh(&who, &payment, "mismatch").await;
    provider.change(|r| r.sessions[0]["id"] = json!("cs_fixture_1"));
    change("id", json!("ch_other"));
    d.refresh(&who, &payment, "mismatch").await;
    change("id", json!("ch_fixture"));
    let reversal = d.refresh(&who, &payment, "reversed").await;
    provider.change(|r| r.down = true);
    let offline = d.refresh(&who, &payment, "unavailable").await;
    assert_eq!(offline["first_confirmed_at"], first["checked_at"]);
    assert_eq!(offline["last_confirmed_at"], again["checked_at"]);
    assert_eq!(offline["last_result"], "reversed");
    assert_eq!(offline["last_result_at"], reversal["checked_at"]);
    assert_eq!(d.claims().await, 1);
    let reads = provider.asked();
    let d = d.restart(&at).await;
    assert_eq!(d.review(&who, &payment).await, offline);
    assert!(d.linked(&who, "confirmed_payments").await.is_empty());
    d.ok("connections.remove", json!({"id": account})).await;
    d.connect("stripe", json!({"key":"rk_fixture_other"})).await;
    d.refresh(&who, &payment, "disconnected").await;
    assert_eq!(provider.asked(), reads);
    assert_eq!(d.ok("money.summary", json!({})).await["received"], books);
    assert_eq!(d.proofs(), 1);
    assert_eq!(provider.0.lock().unwrap().plinks.len(), 1);
    assert_eq!(provider.0.lock().unwrap().sessions.len(), 1);
    d.k.shutdown().await;
}

async fn hold(
    d: &Desk,
    provider: &Provider,
    who: &str,
    payment: &str,
) -> (tokio::sync::oneshot::Sender<()>, tokio::task::JoinHandle<Value>) {
    let (release, wait) = tokio::sync::oneshot::channel();
    provider.change(|r| r.hold = Some(wait));
    let input = json!({"candidate_id":who, "payment_id":payment});
    let c = d.c.clone();
    let lookup = tokio::spawn(async move { c.call("careers.payment_check", input).await.unwrap() });
    testkit::eventually("the detail read to take its snapshot", || provider.0.lock().unwrap().hold.is_none())
        .await;
    (release, lookup)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_old_capture_cannot_clear_a_newer_refund_even_at_the_same_time_or_after_erasure() {
    let provider = Provider::default();
    let at = provider.serve().await;
    let d = Desk::open(testkit::temp_home(), START, &at).await;
    d.connect("razorpay", json!({"key_id":RAZORPAY,"key_secret":"fixture"})).await;
    let who = d.person("Mira Example", "+447700900081").await;
    let link = d.link("razorpay", &who, "once").await;
    let payment = d.entry(&link, AMOUNT, "INR").await;
    provider.pay(&link);
    let first = d.refresh(&who, &payment, "confirmed").await;
    let (release, old) = hold(&d, &provider, &who, &payment).await;
    provider.change(|r| r.returned = AMOUNT);
    assert!(!d.confirmed(&who, &payment).await);
    release.send(()).unwrap();
    assert_eq!(old.await.unwrap()["confirmed"], false);
    let reversed = d.review(&who, &payment).await;
    assert_eq!(reversed["status"], "reversed");
    assert_eq!(reversed["first_confirmed_at"], first["checked_at"]);
    assert_eq!(d.claims().await, 1);
    assert!(d.linked(&who, "confirmed_payments").await.is_empty());

    // Cancel a read after the request left, then reopen. No automatic retry.
    let (release, abandoned) = hold(&d, &provider, &who, &payment).await;
    abandoned.abort();
    assert!(abandoned.await.is_err());
    drop(release);
    let reads = provider.asked();
    let d = d.restart(&at).await;
    let interrupted = d.review(&who, &payment).await;
    assert_eq!(interrupted["status"], "unknown");
    assert_eq!(interrupted["last_result"], "reversed");
    assert_eq!(provider.asked(), reads);
    provider.change(|r| r.returned = 0);
    let (release, late) = hold(&d, &provider, &who, &payment).await;
    d.ok("careers.candidate_erase", json!({"id":who, "why":"they asked"})).await;
    release.send(()).unwrap();
    assert_eq!(late.await.unwrap()["confirmed"], false);
    assert_eq!(d.proofs(), 0);
    assert_eq!(d.count("SELECT count(*) FROM careers_settings WHERE key GLOB 'payment_check:*'"), 0);
    assert_eq!(d.ok("careers.payment_reviews", json!({})).await, json!([]));
    assert_eq!(provider.0.lock().unwrap().links.len(), 1);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_reversal_during_the_lookup_prevents_a_fresh_confirmation() {
    let provider = Provider::default();
    let at = provider.serve().await;
    let d = Desk::open(testkit::temp_home(), START, &at).await;
    d.connect("razorpay", json!({"key_id":RAZORPAY,"key_secret":"fixture"})).await;
    let who = d.person("Mira Example", "+447700900081").await;
    let record = d.record(&who).await;
    let link = d.link("razorpay", record["id"].as_str().unwrap(), "bound").await;
    let payment = d.entry(&link, AMOUNT, "INR").await;
    provider.pay(&link);
    let first = d.refresh(&who, &payment, "confirmed").await;
    let (release, late) = hold(&d, &provider, &who, &payment).await;
    d.ok("money.payment_step", json!({"id":payment,"event":"reverse","reason":"Wrong entry"})).await;
    release.send(()).unwrap();
    assert_eq!(late.await.unwrap()["status"], "mismatch");
    let review = d.review(&who, &payment).await;
    assert_eq!(review["first_confirmed_at"], first["first_confirmed_at"]);
    assert_eq!(review["status"], "mismatch");
    assert!(review["reversed_at"].is_null(), "a local reversal says nothing about the provider");
    assert_eq!(d.proofs(), 1);
    assert!(d.linked(&who, "confirmed_payments").await.is_empty());
    assert!(!d.confirmed(&who, &payment).await);
    assert_eq!(provider.asked(), 2);
    assert_eq!(provider.0.lock().unwrap().reads, 2);
    d.k.shutdown().await;
}
