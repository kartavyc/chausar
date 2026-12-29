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

    // An older completed check lacks the history and scope that rule out a stale copy.
    d.k.db().write(|tx| {
        tx.execute("UPDATE careers_settings SET value=json_remove(value,'$.history','$.scope','$.attempt','$.concern') WHERE key GLOB 'payment_check:*'", [])?;
        Ok(())
    }).unwrap();
    let d = d.restart(&at).await;
    let older = d.review(&who, &payment).await;
    assert_eq!(older["status"], "unknown");
    assert_eq!(older["concern"], "earlier_check");
    assert_eq!(older["first_confirmed_at"], first["first_confirmed_at"]);
    assert_eq!(d.claims().await, 1);
    assert_eq!(provider.asked(), 2);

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restored_and_interrupted_checks_each_get_one_actionable_review_without_another_request() {
    let provider = Provider::default();
    let at = provider.serve().await;
    let d = Desk::open(testkit::temp_home(), START, &at).await;
    d.connect("razorpay", json!({"key_id":RAZORPAY,"key_secret":"fixture"})).await;
    let who = d.person("Mira Example", "+447700900081").await;
    let link = d.link("razorpay", &who, "once").await;
    let payment = d.entry(&link, AMOUNT, "INR").await;
    let books = d.ok("money.summary", json!({})).await["received"].clone();
    provider.pay(&link);
    let first = d.refresh(&who, &payment, "confirmed").await;
    assert_eq!(d.linked(&who, "confirmed_payments").await, std::slice::from_ref(&payment));
    assert_eq!(d.claims().await, 0);

    // Simulate the kernel noticing a copy, with an intact old receipt and account.
    d.k.db()
        .write(|tx| {
            let mark = json!({"why":"behind","noticed_at":tx.now,"carried":{}});
            tx.execute(
                "INSERT OR REPLACE INTO settings(key,value,updated_at) VALUES('engine.put_back.last',?,?)",
                rusqlite::params![mark.to_string(), tx.now],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(d.review(&who, &payment).await["status"], "unknown");
    let d = d.restart(&at).await;
    let restored = d.review(&who, &payment).await;
    assert_eq!(restored["concern"], "restored");
    assert_eq!(restored["first_confirmed_at"], first["first_confirmed_at"]);
    assert_eq!(restored["last_result"], "confirmed");
    assert!(restored["flag_id"].is_string());
    assert!(d.linked(&who, "confirmed_payments").await.is_empty());
    let d = d.restart(&at).await;
    assert_eq!(d.review(&who, &payment).await, restored);
    assert_eq!(d.claims().await, 1);
    assert_eq!(provider.asked(), 1);

    let other = d.ok("workspaces.create", json!({"name":"Another desk","kind":"business"})).await;
    let wrong = d.k.ctx(Actor::Owner, other["id"].as_str());
    let note = json!({"id":restored["flag_id"],"decision":"The customer says it cleared."});
    assert_eq!(wrong.call("careers.flag_decide", note.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(wrong.call("careers.payment_reviews", json!({"candidate_id":who})).await.unwrap(), json!([]));
    assert_eq!(d.claims().await, 1);
    d.ok("careers.flag_decide", note).await;
    assert_eq!(d.claims().await, 0);
    let noted = d.review(&who, &payment).await;
    assert!(noted["flag_id"].is_null());
    assert_eq!(noted["status"], "unknown");
    assert!(d.linked(&who, "confirmed_payments").await.is_empty());
    assert_eq!(provider.asked(), 1);
    let fresh = d.refresh(&who, &payment, "confirmed").await;
    assert!(fresh["concern"].is_null());
    assert_eq!(fresh["first_confirmed_at"], first["first_confirmed_at"]);
    let d = d.restart(&at).await;
    assert_eq!(d.review(&who, &payment).await, fresh);

    let (release, abandoned) = hold(&d, &provider, &who, &payment).await;
    abandoned.abort();
    assert!(abandoned.await.is_err());
    drop(release);
    let d = d.restart(&at).await;
    let interrupted = d.review(&who, &payment).await;
    assert_eq!(interrupted["concern"], "interrupted");
    assert_eq!(interrupted["status"], "unknown");
    assert_eq!(interrupted["last_confirmed_at"], fresh["checked_at"]);
    assert_ne!(interrupted["flag_id"], restored["flag_id"]);
    assert_eq!(d.claims().await, 1);
    assert_eq!(provider.asked(), 3);
    provider.change(|r| r.returned = AMOUNT);
    let refund = d.refresh(&who, &payment, "reversed").await;
    assert_eq!(refund["flag_id"], interrupted["flag_id"]);
    assert!(refund["concern"].is_null());
    assert_eq!(d.proofs(), 1);
    assert_eq!(d.ok("money.summary", json!({})).await["received"], books);
    assert_eq!(provider.0.lock().unwrap().links.len(), 1);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_reassigned_payment_account_loses_its_confirmation_and_cannot_answer_an_old_check() {
    let provider = Provider::default();
    let at = provider.serve().await;
    let d = Desk::open(testkit::temp_home(), START, &at).await;
    let account = d.connect("razorpay", json!({"key_id":RAZORPAY,"key_secret":"fixture"})).await;
    let who = d.person("Mira Example", "+447700900081").await;
    let other = d.person("Omar Example", "+447700900082").await;
    let owner = json!({"type":"candidate","id":d.record(&other).await["id"]});
    let link = d.link("razorpay", &who, "once").await;
    let payment = d.entry(&link, AMOUNT, "INR").await;
    provider.pay(&link);
    d.refresh(&who, &payment, "confirmed").await;
    let assign = json!({"id":account,"to":owner});
    let release_account = json!({"id":account,"to":null});
    d.ok("connections.belongs", assign.clone()).await;
    assert!(d.linked(&who, "confirmed_payments").await.is_empty());
    assert_eq!(d.review(&who, &payment).await["concern"], "account_changed");
    assert_eq!(d.claims().await, 1);
    d.refresh(&who, &payment, "disconnected").await;
    assert_eq!(provider.asked(), 1);
    d.ok("connections.belongs", release_account.clone()).await;
    let (release, late) = hold(&d, &provider, &who, &payment).await;
    d.ok("connections.belongs", assign).await;
    release.send(()).unwrap();
    assert_eq!(late.await.unwrap()["status"], "disconnected");
    d.ok("connections.belongs", release_account).await;
    assert_eq!(d.review(&who, &payment).await["status"], "disconnected");
    assert_eq!(provider.asked(), 2);
    assert_eq!(d.claims().await, 1);
    d.refresh(&who, &payment, "confirmed").await;
    assert_eq!(d.claims().await, 0);
    assert_eq!(d.proofs(), 1);

    // The account id alone cannot vouch for an answer from an earlier grant.
    let (release, late) = hold(&d, &provider, &who, &payment).await;
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE connections SET scopes=json_array('changed') WHERE id=?", [&account])?;
            Ok(())
        })
        .unwrap();
    release.send(()).unwrap();
    assert_eq!(late.await.unwrap()["status"], "disconnected");
    assert_eq!(d.claims().await, 1);
    assert!(d.linked(&who, "confirmed_payments").await.is_empty());
    d.refresh(&who, &payment, "confirmed").await;
    assert_eq!(d.claims().await, 0);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_link_cannot_count_the_same_stripe_charge_for_another_candidate() {
    let provider = Provider::default();
    let at = provider.serve().await;
    let d = Desk::open(testkit::temp_home(), START, &at).await;
    d.connect("stripe", json!({"key":STRIPE})).await;
    let a = d.person("Mira Example", "+447700900081").await;
    let b = d.person("Omar Example", "+447700900082").await;
    let one = d.link("stripe", &a, "one").await;
    let two = d.link("stripe", &b, "two").await;
    let first = d.entry(&one, AMOUNT, "INR").await;
    let second = d.entry(&two, AMOUNT, "INR").await;
    // Independent sessions and links, but the provider reuses ch_fixture.
    provider.check_out(&one);
    provider.check_out(&two);
    assert!(d.confirmed(&a, &first).await);
    let d = d.restart(&at).await;
    assert!(!d.confirmed(&b, &second).await);
    let duplicate = d.review(&b, &second).await;
    assert_eq!(duplicate["status"], "mismatch");
    assert_eq!(duplicate["concern"], "duplicate");
    assert!(duplicate["provider_payment_id"].is_null());
    assert!(duplicate["flag_id"].is_string());
    assert_eq!(d.proofs(), 1);
    assert_eq!(d.linked(&a, "confirmed_payments").await, [first]);
    assert!(d.linked(&b, "confirmed_payments").await.is_empty());
    provider.change(|r| r.sessions[0]["payment_intent"]["latest_charge"]["id"] = json!("ch_distinct"));
    assert!(d.confirmed(&b, &second).await);
    assert_eq!(d.claims().await, 0);
    assert_eq!(d.proofs(), 2);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn putting_back_a_copy_from_before_a_refund_requires_an_explicit_new_read() {
    let provider = Provider::default();
    let at = provider.serve().await;
    let d = Desk::open(testkit::temp_home(), START, &at).await;
    d.connect("stripe", json!({"key":STRIPE})).await;
    let who = d.person("Mira Example", "+447700900081").await;
    let link = d.link("stripe", &who, "one").await;
    let payment = d.entry(&link, AMOUNT, "INR").await;
    provider.check_out(&link);
    let first = d.refresh(&who, &payment, "confirmed").await;
    d.calm().await;
    let home = d.home.clone();
    let saved = home.root().join("paid.sqlite");
    d.k.db().backup_to(&saved).unwrap();
    provider.change(|r| r.sessions[0]["payment_intent"]["latest_charge"]["amount_refunded"] = json!(AMOUNT));
    d.refresh(&who, &payment, "reversed").await;
    let now = d.k.now();
    d.k.shutdown().await;
    assert!(d.k.db().close(std::time::Duration::from_secs(30)));
    drop(d);
    for file in ["chausar.sqlite-shm", "chausar.sqlite-wal"] {
        let _ = std::fs::remove_file(home.root().join(file));
    }
    std::fs::copy(saved, home.root().join("chausar.sqlite")).unwrap();
    let d = Desk::open(home, now, &at).await;
    let ws = d.c.workspace().unwrap();
    assert!(d.k.is_held(ws));
    let check = d.review(&who, &payment).await;
    assert_eq!(check["concern"], "restored");
    assert_eq!(check["status"], "unknown");
    assert_eq!(check["first_confirmed_at"], first["checked_at"]);
    assert_eq!(d.claims().await, 1);
    let list = d.k.db().read(|db| d.k.waking(db, ws)).unwrap();
    d.k.wake("owner", ws, &list.content, &chausar_kernel::hold::Keep::default()).unwrap();
    assert!(d.linked(&who, "confirmed_payments").await.is_empty());
    assert_eq!(provider.asked(), 2);
    d.refresh(&who, &payment, "reversed").await;
    assert_eq!(provider.asked(), 3);
    assert_eq!(d.proofs(), 1);
    d.k.shutdown().await;
}
