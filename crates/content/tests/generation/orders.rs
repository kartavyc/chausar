//! All connections point at generation.rs's loopback fixture. No worker starts until a
//! test explicitly wants delivery, so the queued and restart boundaries are deterministic.
use super::*;
use chausar_kernel::{Actor, Home, Module, rusqlite::params};

fn open(home: Home) -> Kernel {
    testkit::open(home, Clock::manual(testkit::START), vec![Box::new(ContentModule)])
}

fn order(provider: &str, count: u32) -> Value {
    json!({"kind":"image","provider":provider,"prompt":"Woven cloth","count":count,
           "confirm_cost":true,"order_key":uuid::Uuid::new_v4().to_string()})
}

async fn spend(c: &Ctx) -> Value {
    call(c, "content.spend", json!({})).await
}

pub(super) async fn limit(c: &Ctx, units: u32) {
    let report = spend(c).await;
    call(
        c,
        "content.paid_limit",
        json!({"units":report["limit"],"open_limit":{"units":units},
        "revision":report["revision"]}),
    )
    .await;
}

fn catalog_workflow(c: &Ctx) -> Ctx {
    c.clone().with_actor(Actor::Workflow {
        workflow_id: "catalog".into(),
        run_id: "run_catalog".into(),
        step: None,
        reach: None,
    })
}

async fn allow_media(c: &Ctx) {
    call(
        c,
        "permissions.save",
        json!({"policy":{"title":"Fixture media","rule":"allow",
        "scope":{"tools":["content.generate"],"effects":["spend"]},
        "limits":{"max_each":{"minor":100,"currency":"USD"}}}}),
    )
    .await;
}

async fn race(
    c: &Ctx,
    left: Value,
    right: Value,
) -> (chausar_kernel::Result<Value>, chausar_kernel::Result<Value>) {
    let start = Arc::new(tokio::sync::Barrier::new(2));
    let spawn = |input| {
        let c = c.clone();
        let start = start.clone();
        tokio::spawn(async move {
            start.wait().await;
            c.call("content.generate", input).await
        })
    };
    let (a, b) = tokio::join!(spawn(left), spawn(right));
    (a.unwrap(), b.unwrap())
}

#[tokio::test]
async fn upgrade_counts_existing_direct_orders_without_turning_on_a_workspace_limit() {
    let home = testkit::temp_home();
    {
        let k = testkit::open(home.clone(), Clock::manual(testkit::START), vec![]);
        let ws = testkit::first_workspace(&k);
        k.db().migrate(&ContentModule.migrations()[..3]).unwrap();
        k.db().write(|tx| {
            tx.execute("INSERT INTO content_paid_limits(workspace_id,units) VALUES(?,0)",[&ws])?;
            for (id, state, kind, count, minor) in [
                ("old","paused","image",3,Some(12)),
                ("unknown","uncertain","video",1,None),
                ("finished","done","image",2,Some(10)),
                ("speech","submitted","voice",1,Some(4)),
            ] {
                let currency = if id == "speech" { "INR" } else { "USD" };
                let amount = minor.map(|minor| json!({"minor":minor,"currency":currency}));
                let quote = json!({
                    "paid":true,"provider":"replicate","model":"cloth",
                    "amount":amount,"basis":"Fixture","estimate":true
                });
                tx.execute(
                    "INSERT INTO content_generations(
                        id,workspace_id,kind,provider,model,prompt,input,quote,state,asset_ids,by,created_at,updated_at)
                    VALUES(?,?,?,'replicate','cloth','Weave',?,?,?,'[]','owner',0,0)",
                    params![id,ws,kind,json!({"count":count}).to_string(),quote.to_string(),state])?;
            }
            Ok(())
        }).unwrap();
    }
    let f = serve().await;
    let k = open(home);
    connect(&k, "openai", &f.base(), "openai_images");
    let c = owner(&k);
    let view = spend(&c).await;
    assert_eq!(view["limit"], 0);
    assert_eq!(view["ask_kinds"], json!([]));
    assert!(view["open_limit"].is_null());
    assert_eq!(view["open_units"], 4);
    assert_eq!(view["pending_unpriced"], 1);
    assert_eq!(
        view["pending_estimates"],
        json!([{"minor":4,"currency":"INR"},{"minor":12,"currency":"USD"}])
    );
    assert_eq!(view["estimates"], json!([{"minor":10,"currency":"USD"}]));
    assert_eq!(view["actual"], json!([]));
    // The old zero applied to automated runs only.
    call(&c, "content.generate", order("openai_images", 2)).await;
    limit(&c, 6).await;
    assert_eq!(
        c.call("content.generate", order("openai_images", 1)).await.unwrap_err().code,
        Code::BudgetExceeded
    );
    assert_eq!(spend(&c).await["open_units"], 6);
    assert_eq!(f.hits("openai"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn duplicate_confirmations_share_one_reservation_job_receipt_and_result_across_restart() {
    let home = testkit::temp_home();
    let f = serve().await;
    let request = order("openai_images", 2);
    let id;
    {
        let k = open(home.clone());
        connect(&k, "openai", &f.base(), "openai_images");
        let c = owner(&k);
        limit(&c, 2).await;
        let mut stale = request.clone();
        let mut quote = call(&c, "content.generate_quote", request.clone()).await;
        quote["model"] = json!("changed");
        stale["expected_quote"] = quote;
        assert_eq!(call(&c, "content.generate", stale).await["needs_confirmation"], true);
        assert_eq!(spend(&c).await["open_units"], 0);
        let (a, b) = race(&c, request.clone(), request.clone()).await;
        let a = a.unwrap();
        id = a["generation"]["id"].as_str().unwrap().to_owned();
        assert_eq!(a, b.unwrap());
        assert_eq!(spend(&c).await["open_units"], 2);
        assert_eq!(spend(&c).await["pending_unpriced"], 1);
        let mut changed = request.clone();
        changed["prompt"] = json!("Different cloth");
        assert_eq!(c.call("content.generate", changed).await.unwrap_err().code, Code::Conflict);
        assert_eq!(
            c.call("content.generate", order("openai_images", 2)).await.unwrap_err().code,
            Code::BudgetExceeded
        );
        assert_eq!(call(&c, "content.generations", json!({})).await.as_array().unwrap().len(), 1);
    }
    let k = open(home);
    let c = owner(&k);
    assert_eq!(call(&c, "content.generate", request.clone()).await["generation"]["id"], id);
    k.start().await.unwrap();
    let done = settle(&k, &c, &id).await;
    assert_eq!(done["state"], "done");
    assert!(done["receipt_id"].is_string());
    assert_eq!(call(&c, "content.generate", request.clone()).await["generation"], done);
    assert_eq!(spend(&c).await["open_units"], 0);
    assert_eq!(spend(&c).await["unpriced"], 1);
    let draft = call(&c, "content.generation_draft", json!({"id":id})).await;
    assert!(draft.get("order_key").is_none());
    assert_eq!(draft["confirm_cost"], false);
    k.db().write(|tx| k.vault().put(tx, "connection:con_openai:token", &Secret::new("replacement"))).unwrap();
    assert_eq!(c.call("content.generate", request).await.unwrap_err().code, Code::Conflict);
    assert_eq!(f.hits("openai"), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn competing_intents_share_capacity_and_a_lowered_limit_blocks_first_dispatch() {
    let k = open(testkit::temp_home());
    let f = serve().await;
    connect(&k, "openai", &f.base(), "openai_images");
    let c = owner(&k);
    limit(&c, 3).await;
    let (a, b) = race(&c, order("openai_images", 2), order("openai_images", 2)).await;
    let (winner, loser) = if a.is_ok() { (a, b) } else { (b, a) };
    assert_eq!(loser.unwrap_err().code, Code::BudgetExceeded);
    let id = winner.unwrap()["generation"]["id"].clone();
    call(&c, "content.generation_cancel", json!({"id":id})).await;
    assert_eq!(spend(&c).await["outstanding"], 0);
    assert_eq!(spend(&c).await["open_units"], 0);
    let queued = call(&c, "content.generate", order("openai_images", 3)).await;
    limit(&c, 0).await;
    k.start().await.unwrap();
    let denied = settle(&k, &c, queued["generation"]["id"].as_str().unwrap()).await;
    assert_eq!(denied["state"], "failed", "{denied}");
    assert_eq!(spend(&c).await["outstanding"], 0);
    assert_eq!(f.hits("openai"), 0);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn uncertain_order_is_never_repeated_and_only_an_owner_receipt_releases_its_units() {
    let k = kernel().await;
    let c = owner(&k);
    let f = serve().await;
    f.hit("missing-id");
    connect(&k, "fal", &f.base(), "fal");
    limit(&c, 1).await;
    let input = order("fal", 1);
    let queued = call(&c, "content.generate", input.clone()).await;
    let id = queued["generation"]["id"].as_str().unwrap();
    let uncertain = wait_state(&c, id, "uncertain").await;
    assert_eq!(call(&c, "content.generate", input.clone()).await["generation"], uncertain);
    assert_eq!(c.call("content.generate", order("fal", 1)).await.unwrap_err().code, Code::BudgetExceeded);
    assert_eq!(spend(&c).await["pending_estimates"], json!([queued["quote"]["amount"]]));
    let receipt = json!({"id":id,"currency":"USD","amount":"0.09"});
    assert!(agent(&k, "agt_artist").call("content.record_charge", receipt.clone()).await.is_err());
    assert_eq!(spend(&c).await["open_units"], 1);
    call(&c, "content.record_charge", receipt).await;
    let report = spend(&c).await;
    assert_eq!(report["open_units"], 0);
    assert_eq!(report["actual"], json!([{"currency":"USD","minor":9}]));
    assert_eq!(report["pending_estimates"], json!([]));
    assert_eq!(call(&c, "content.generate", input).await["generation"]["id"], id);
    assert_eq!(f.hits("fal"), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn equal_quotes_from_direct_agent_and_workflow_orders_share_only_the_reviewed_workspace_limit() {
    let k = open(testkit::temp_home());
    let f = serve().await;
    connect(&k, "gemini", &f.base(), "gemini_images");
    let c = owner(&k);
    let artist = agent(&k, "agt_artist");
    let workflow = catalog_workflow(&c);
    let input = order("gemini_images", 1);
    let old = spend(&c).await;
    let mut invalid = input.clone();
    invalid["order_key"] = json!(" ");
    assert_eq!(c.call("content.generate", invalid).await.unwrap_err().code, Code::InvalidInput);
    limit(&c, 2).await;
    let disable = json!({"units":8,"open_limit":"off","revision":old["revision"]});
    assert_eq!(c.call("content.paid_limit", disable).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        c.call("content.paid_limit", json!({"units":8,"open_limit":"off"})).await.unwrap_err().code,
        Code::Conflict
    );
    call(&c, "content.paid_limit", json!({"units":1})).await;
    assert_eq!(spend(&c).await["open_limit"], 2);
    for caller in [&artist, &workflow] {
        let (_, facts) = caller.facts("content.generate", &input).await.unwrap();
        assert!(facts.shown.iter().any(|v| v.label == "Paid pictures and videos per run" && v.text == "1"));
        assert!(
            facts
                .shown
                .iter()
                .any(|v| v.label == "Open paid pictures and videos across this workspace" && v.text == "2")
        );
        asked(caller, input.clone(), "content.generate").await;
    }
    assert_eq!(spend(&c).await["open_units"], 0);
    allow_media(&c).await;
    let direct = call(&c, "content.generate", input.clone()).await;
    let automated = call(&artist, "content.generate", input.clone()).await;
    assert_ne!(direct["generation"]["id"], automated["generation"]["id"]);
    assert_eq!(direct["quote"], automated["quote"]);
    assert_eq!(
        workflow.call("content.generate", input.clone()).await.unwrap_err().code,
        Code::BudgetExceeded
    );
    call(&c, "content.generation_cancel", json!({"id":direct["generation"]["id"]})).await;
    assert_eq!(
        artist.call("content.generate", order("gemini_images", 1)).await.unwrap_err().code,
        Code::BudgetExceeded
    );
    let other = call(&workflow, "content.generate", input).await;
    assert_eq!(other["quote"], direct["quote"]);
    assert_eq!(spend(&c).await["open_units"], 2);
    assert_eq!(f.hits("gemini"), 0);
}

#[tokio::test]
async fn zero_blocks_only_metered_orders_and_an_explicit_owner_edit_can_remove_it() {
    let k = open(testkit::temp_home());
    let f = serve().await;
    connect(&k, "replicate", &f.base(), "replicate");
    let c = owner(&k);
    limit(&c, 0).await;
    for kind in ["voice", "3d", "image", "video"] {
        let mut input =
            json!({"kind":kind,"model":"studio/fixture","provider":"replicate","prompt":"A lake"});
        assert_eq!(call(&c, "content.generate", input.clone()).await["needs_confirmation"], true);
        input["confirm_cost"] = json!(true);
        let result = c.call("content.generate", input).await;
        if matches!(kind, "voice" | "3d") {
            assert_eq!(result.unwrap()["generation"]["state"], "queued");
        } else {
            assert_eq!(result.unwrap_err().code, Code::BudgetExceeded);
        }
    }
    let view = spend(&c).await;
    assert_eq!(view["open_units"], 0);
    assert_eq!(view["pending_unpriced"], 2);
    let disable = json!({"units":0,"open_limit":"off","revision":view["revision"]});
    assert!(agent(&k, "agt_artist").call("content.paid_limit", disable.clone()).await.is_err());
    assert_eq!(spend(&c).await["open_limit"], 0);
    call(&c, "content.paid_limit", disable).await;
    call(&c, "content.generate", order("replicate", 1)).await;
    let view = spend(&c).await;
    assert!(view["open_limit"].is_null());
    assert_eq!(view["open_units"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciling_an_uncertain_image_releases_workspace_capacity_but_never_refills_a_run() {
    let k = open(testkit::temp_home());
    let c = owner(&k);
    let f = serve().await;
    f.hit("missing-id");
    connect(&k, "fal", &f.base(), "fal");
    connect(&k, "gemini", &f.base(), "gemini_images");
    let shop = call(&c, "workspaces.create", json!({"name":"Shop","kind":"business","timezone":"UTC"})).await;
    let other = k.ctx(Actor::Owner, shop["id"].as_str());
    let view = call(&other, "permissions.spending_limit", json!({})).await;
    let account = call(
        &other,
        "permissions.set_spending_limit",
        json!({
            "workspace_id":view["workspace_id"], "revision":view["revision"],
            "limit":{"amount":{"minor":1,"currency":"USD"},"period":"day","timezone":"UTC"}
        }),
    )
    .await;
    assert_eq!(account["remaining"], json!({"minor":1,"currency":"USD"}));
    assert_eq!(call(&c, "permissions.spending_limit", json!({})).await["limit"], account["limit"]);
    limit(&c, 1).await;
    call(&c, "content.paid_limit", json!({"units":1})).await;
    allow_media(&c).await;
    let artist = c.clone().with_actor(Actor::Agent { agent_id: "artist".into(), run_id: "run_art".into() });
    let editor = c.clone().with_actor(Actor::Agent { agent_id: "editor".into(), run_id: "run_edit".into() });
    let workflow = catalog_workflow(&c);
    let input = order("fal", 1);
    let placed = call(&artist, "content.generate", input.clone()).await;
    let id = placed["generation"]["id"].as_str().unwrap();
    assert_eq!(spend(&c).await["open_units"], 1);
    assert_eq!(spend(&other).await["open_units"], 0);
    assert!(spend(&other).await["open_limit"].is_null());
    assert_eq!(call(&other, "permissions.spending_limit", json!({})).await, account);
    k.start().await.unwrap();
    let uncertain = wait_state(&c, id, "uncertain").await;
    assert!(uncertain["receipt_id"].is_string());
    assert_eq!(call(&artist, "content.generate", input).await["generation"], uncertain);
    for caller in [&c, &editor, &workflow] {
        let denied = caller.call("content.generate", order("gemini_images", 1)).await.unwrap_err();
        assert_eq!(denied.code, Code::BudgetExceeded);
    }
    assert_eq!(call(&c, "content.generations", json!({})).await.as_array().unwrap().len(), 1);
    assert_eq!(f.hits("gemini"), 0);
    assert_eq!(spend(&c).await["pending_estimates"], json!([placed["quote"]["amount"]]));
    let bill = json!({"id":id,"amount":"0.09","currency":"USD"});
    assert_eq!(other.call("content.record_charge", bill.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(spend(&c).await["open_units"], 1);
    call(&c, "content.record_charge", bill).await;
    let reconciled = spend(&c).await;
    assert_eq!(reconciled["open_units"], 0);
    assert_eq!(reconciled["actual"], json!([{"minor":9,"currency":"USD"}]));
    assert_eq!(reconciled["pending_estimates"], json!([]));

    // The account ceiling applies to checkout and connector payments. Model estimates
    // and recorded bills stay in Content, even above the account's one cent.
    for caller in [&workflow, &editor, &c] {
        let next = call(caller, "content.generate", order("gemini_images", 1)).await;
        assert!(next["quote"]["amount"]["minor"].as_i64().unwrap() > 1);
        let done = settle(&k, &c, next["generation"]["id"].as_str().unwrap()).await;
        assert_eq!(done["state"], "done");
    }
    assert_eq!(spend(&c).await["open_units"], 0);
    for caller in [&artist, &workflow, &editor] {
        let denied = caller.call("content.generate", order("gemini_images", 1)).await.unwrap_err();
        assert_eq!(denied.code, Code::BudgetExceeded);
    }
    assert_eq!(f.hits("fal"), 1);
    assert_eq!(f.hits("gemini"), 3);
    assert_eq!(call(&other, "permissions.spending_limit", json!({})).await, account);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn lowering_the_run_limit_before_dispatch_stops_automated_orders_but_keeps_the_direct_one() {
    let k = open(testkit::temp_home());
    let c = owner(&k);
    let f = serve().await;
    connect(&k, "gemini", &f.base(), "gemini_images");
    allow_media(&c).await;
    limit(&c, 3).await;
    let input = order("gemini_images", 1);
    let artist = call(&agent(&k, "artist"), "content.generate", input.clone()).await;
    let flow = call(&catalog_workflow(&c), "content.generate", input.clone()).await;
    let direct = call(&c, "content.generate", input).await;
    assert_eq!(spend(&c).await["open_units"], 3);
    call(&c, "content.paid_limit", json!({"units":0})).await;
    assert_eq!(spend(&c).await["open_limit"], 3);
    k.start().await.unwrap();
    for automated in [artist, flow] {
        let id = automated["generation"]["id"].as_str().unwrap();
        let failed = settle(&k, &c, id).await;
        assert_eq!(failed["state"], "failed", "{failed}");
        let receipt = call(&c, "receipts.get", json!({"id":failed["receipt_id"]})).await;
        assert_eq!(receipt["state"], "failed");
    }
    let done = settle(&k, &c, direct["generation"]["id"].as_str().unwrap()).await;
    assert_eq!(done["state"], "done");
    assert_eq!(f.hits("gemini"), 1);
    let report = spend(&c).await;
    assert_eq!(report["open_units"], 0);
    assert_eq!(report["outstanding"], 0);
    assert_eq!(report["estimates"], json!([direct["quote"]["amount"]]));
    assert_eq!(report["actual"], json!([]));
    k.shutdown().await;
}

#[path = "categories.rs"]
mod categories;

#[tokio::test]
async fn changed_workflow_quote_shows_the_new_cost_and_returns_it_without_an_order() {
    let k = open(testkit::temp_home());
    let c = owner(&k);
    let f = serve().await;
    connect(&k, "fal", &f.base(), "fal");
    let mut request = order("fal", 1);
    let previous = call(&c, "content.generate_quote", request.clone()).await;
    assert_eq!(previous["amount"]["minor"], 1);
    request["expected_quote"] = previous;
    request["model"] = json!("fal-ai/flux/dev");
    let id = asked(&catalog_workflow(&c), request, "content.generate").await;
    let review = k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
    assert_eq!(review.facts.amount.unwrap().minor, 3);
    assert!(
        review
            .facts
            .shown
            .iter()
            .any(|s| s.label == "After your yes" && s.text.starts_with("Nothing is sent yet"))
    );
    chausar_kernel::approval::answer(&c, approval_ask(&id)).await.unwrap();
    k.start().await.unwrap();
    let reviewed = || k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
    testkit::eventually("the updated quote", || reviewed().result.is_some()).await;
    let result = reviewed().result.unwrap();
    assert_eq!(result["needs_confirmation"], true);
    assert_eq!(result["quote"]["amount"], json!({"minor":3,"currency":"USD"}));
    assert!(result["generation"].is_null());
    assert_eq!(call(&c, "content.generations", json!({})).await, json!([]));
    assert_eq!(spend(&c).await["open_units"], 0);
    assert!(f.hits.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[path = "workflow.rs"]
mod workflow;

#[path = "direct.rs"]
mod direct;
