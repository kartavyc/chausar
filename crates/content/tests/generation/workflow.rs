//! A paid step may have committed even when the workflow lost its reply.
//! Exercise the same actor and pass that a recovering workflow supplies.
use super::*;

fn step(c: &Ctx, run: &str, tag: &str) -> Ctx {
    c.clone().with_actor(Actor::Workflow {
        workflow_id: "tea".into(),
        run_id: run.into(),
        step: Some(tag.into()),
        reach: None,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn unkeyed_step_recovers_one_uncertain_order_across_restart_race_and_reconciliation() {
    let home = testkit::temp_home();
    let f = serve().await;
    f.hit("missing-id");
    let input = json!({"kind":"image","provider":"fal","prompt":"Tea tin","confirm_cost":true});
    let tag = "cover@shops:0/tins:1";
    let id;
    {
        let k = open(home.clone());
        connect(&k, "fal", &f.base(), "fal");
        let c = owner(&k);
        allow_media(&c).await;
        limit(&c, 1).await;
        let w = step(&c, "run_tea", tag);
        let (a, b) = race(&w, input.clone(), input.clone()).await;
        let placed = a.unwrap();
        assert_eq!(placed, b.unwrap());
        id = placed["generation"]["id"].as_str().unwrap().to_owned();
        assert_eq!(spend(&c).await["open_units"], 1);
        assert_eq!(f.hits("fal"), 0);
    }
    let k = open(home);
    let c = owner(&k);
    let w = step(&c, "run_tea", tag);
    assert_eq!(call(&w, "content.generate", input.clone()).await["generation"]["id"], id);
    k.start().await.unwrap();
    let uncertain = wait_state(&c, &id, "uncertain").await;
    assert!(uncertain["receipt_id"].is_string());
    assert_eq!(call(&w, "content.generate", input.clone()).await["generation"], uncertain);
    let bill = json!({"id":id,"currency":"INR","amount":"2.20"});
    let recorded = call(&c, "content.record_charge", bill).await;
    assert_eq!(call(&w, "content.generate", input.clone()).await["generation"], recorded);
    let mut changed = input.clone();
    changed["prompt"] = json!("Other tin");
    assert_eq!(w.call("content.generate", changed).await.unwrap_err().code, Code::Conflict);
    k.db().write(|tx| k.vault().put(tx, "connection:con_fal:token", &Secret::new("replacement"))).unwrap();
    assert_eq!(w.call("content.generate", input).await.unwrap_err().code, Code::Conflict);
    assert_eq!(call(&c, "content.generations", json!({})).await, json!([recorded]));
    let report = spend(&c).await;
    assert_eq!(report["actual"], json!([{"currency":"INR","minor":220}]));
    assert_eq!(report["outstanding"], 0);
    assert_eq!(f.hits("fal"), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn separate_steps_passes_and_runs_remain_individual_orders_unless_explicitly_shared() {
    let k = open(testkit::temp_home());
    let c = owner(&k);
    // No worker or network service. Only the local queue and review are exercised.
    connect(&k, "elevenlabs", "http://127.0.0.1:1", "elevenlabs");
    allow_media(&c).await;
    let mut speech = json!({"kind":"voice","provider":"elevenlabs","voice":"fixture",
        "prompt":"Tea for two","confirm_cost":true});
    let mut ids = std::collections::HashSet::new();
    for (run, tag) in [("one", "read@cups:0"), ("one", "read@cups:1"), ("one", "intro"), ("two", "intro")] {
        let w = step(&c, run, tag);
        let first = call(&w, "content.generate", speech.clone()).await;
        assert_eq!(call(&w, "content.generate", speech.clone()).await, first);
        assert!(ids.insert(first["generation"]["id"].as_str().unwrap().to_owned()));
    }
    speech["order_key"] = json!(uuid::Uuid::new_v4().to_string());
    let shared = call(&step(&c, "one", "left"), "content.generate", speech.clone()).await;
    assert_eq!(call(&step(&c, "one", "right"), "content.generate", speech).await, shared);
    let report = spend(&c).await;
    assert_eq!(report["outstanding"], 5);
    assert_eq!(report["open_units"], 0);
    assert_eq!(report["pending_estimates"], json!([{"currency":"USD","minor":5}]));
    assert_eq!(report["actual"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn mixed_campaign_keeps_each_answer_and_prices_only_the_orders_that_ran() {
    use chausar_kernel::approval::{ApprovalState, answer, get};

    let home = testkit::temp_home();
    let f = serve().await;
    let [picture, speech, film, model] = {
        let k = open(home.clone());
        let c = owner(&k);
        for (connector, provider) in [
            ("gemini", "gemini_images"),
            ("elevenlabs", "elevenlabs"),
            ("fal", "fal"),
            ("replicate", "replicate"),
        ] {
            connect(&k, connector, &f.base(), provider);
        }
        allow_media(&c).await;
        let report = spend(&c).await;
        call(
            &c,
            "content.paid_limit",
            json!({"units":8,"revision":report["revision"],
            "ask_kinds":["image","voice","video"]}),
        )
        .await;
        let cup = import(&c, "cup.jpg", &photo(80, 80, 2), json!({})).await["asset"]["id"].clone();
        let inputs = [
            ("picture", json!({"kind":"image","provider":"gemini_images"})),
            ("speech", json!({"kind":"voice","provider":"elevenlabs","voice":"fixture"})),
            ("film", json!({"kind":"video","provider":"fal","refs":[cup]})),
            ("model", json!({"kind":"3d","provider":"replicate","model":"fixture/clay"})),
        ];
        let mut ids = Vec::new();
        for (tag, mut input) in inputs {
            input["prompt"] = json!("Clay tea cup");
            input["confirm_cost"] = json!(true);
            let id = asked(&step(&c, "run_shop", tag), input, "content.generate").await;
            let request = k.db().read(|db| get(db, &id)).unwrap();
            assert_eq!(request.actor.step(), Some(tag));
            assert_eq!(request.facts.amount.is_none(), tag == "model");
            ids.push(id);
        }
        let approvals: [String; 4] = ids.try_into().unwrap();
        for id in &approvals[..2] {
            answer(&c, approval_ask(id)).await.unwrap();
        }
        let mut no = approval_ask(&approvals[2]);
        no.approve = false;
        answer(&c, no).await.unwrap();
        assert_eq!(spend(&c).await["outstanding"], 0);
        assert!(f.hits.lock().unwrap().is_empty());
        approvals
    };
    let k = open(home);
    let c = owner(&k);
    let decision = |id: &str| k.db().read(|db| get(db, id)).unwrap();
    assert_eq!(decision(&film).state, ApprovalState::Declined);
    assert_eq!(decision(&model).state, ApprovalState::Pending);
    k.start().await.unwrap();
    for id in [&picture, &speech] {
        testkit::eventually("saved decision", || decision(id).result.is_some()).await;
        let result = decision(id).result.unwrap();
        let order = result["generation"]["id"].as_str().unwrap();
        assert_eq!(settle(&k, &c, order).await["state"], "done");
    }
    let report = spend(&c).await;
    let estimate = decision(&picture).result.unwrap()["quote"]["amount"].clone();
    assert_eq!(report["estimates"], json!([estimate]));
    assert_eq!(report["actual"], json!([{"currency":"USD","minor":14}]));
    assert_eq!(report["outstanding"], 0);
    assert_eq!(decision(&model).state, ApprovalState::Pending);
    assert_eq!(decision(&film).state, ApprovalState::Declined);
    assert_eq!(f.hits("elevenlabs"), 1);
    assert_eq!(f.hits("gemini"), 1);
    assert_eq!(f.hits("fal") + f.hits("replicate"), 0);
    k.shutdown().await;
}
