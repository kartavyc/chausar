use chausar_agents::{
    Agents,
    run::{NewRun, RunEvent, RunKind, RunMachine, flow},
};
use chausar_kernel::{Actor, Clock, Code, Ctx, MINUTE, Role, testkit};
use chausar_server::ServerModule;
use chausar_workflows::Workflows;
use serde_json::{Value, json};

async fn call(c: &Ctx, op: &str, i: Value) -> Value {
    c.call(op, i).await.unwrap_or_else(|err| panic!("{op}: {err:?}"))
}

fn id(v: &Value) -> &str {
    v.as_str().unwrap()
}

struct Fixture {
    owner: Ctx,
    clock: Clock,
    routine: Value,
    sender: Value,
    receiver: Value,
    agent: Ctx,
}

impl Fixture {
    async fn new() -> Self {
        let clock = Clock::manual(testkit::START);
        // Keep the jobs queued so no provider is needed. The real operations and run machine
        // authorize and write exactly as they do while a direct chat has the floor.
        let k = testkit::open(
            testkit::temp_home(),
            clock.clone(),
            vec![Box::new(ServerModule::default()), Box::new(Agents), Box::new(Workflows)],
        );
        let owner = testkit::owner(&k);
        owner.write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('dev_sample','Sample device','member','fixture-member',?)",
                [tx.now],
            )?;
            Ok(())
        }).unwrap();
        let sender =
            call(&owner, "agents.create", json!({"name":"Blue jay","autonomy":"prepare"})).await["id"]
                .clone();
        let receiver =
            call(&owner, "agents.create", json!({"name":"Wagtail","autonomy":"prepare"})).await["id"].clone();
        let w = call(
            &owner,
            "routines.webhook_draft",
            json!({"title":"Read parcel events",
            "agent_id":receiver,"prompt":"Summarise the parcel event.","check":"signature",
            "only":[{"path":"type","equals":"parcel.arrived"}]}),
        )
        .await;
        let routine = w["id"].clone();
        call(&owner, "workflows.hook_secret", json!({"workflow_id":routine,"node_id":"incoming_event"}))
            .await;
        call(&owner, "workflows.publish", json!({"id":routine,"hash":w["hash"],"version":w["version"]}))
            .await;
        let agent = Self::run(&owner, id(&sender), RunKind::Chat, Actor::Owner).await;
        Self { owner, clock, routine, sender, receiver, agent }
    }

    async fn run(owner: &Ctx, who: &str, kind: RunKind, started_by: Actor) -> Ctx {
        let c = call(owner, "conversations.create", json!({"agent_ids":[who]})).await;
        let ws = owner.workspace().unwrap();
        let run_id = owner
            .write(|tx| {
                let r =
                    flow::start(tx, ws, NewRun::new(id(&c["id"]), who, kind, "Parcel request", &started_by))?;
                tx.advance::<RunMachine>(&r, RunEvent::Start, None)?;
                Ok(r)
            })
            .unwrap();
        owner.k.ctx(Actor::Agent { agent_id: who.into(), run_id }, Some(ws))
    }

    async fn review(&self) -> Value {
        call(&self.owner, "routines.webhook_access", json!({"id":self.routine,"agent_id":self.sender})).await
    }

    fn confirmation(&self, review: &Value) -> Value {
        json!({"id":self.routine,"agent_id":self.sender,"token":review["review"]["token"]})
    }

    async fn grant(&self) -> Value {
        let request = self.confirmation(&self.review().await);
        call(&self.owner, "routines.webhook_grant", request).await
    }

    fn event(&self, grant: &Value) -> Value {
        json!({"routine_id":self.routine,"capability":grant["id"],"delivery_id":"parcel:1",
            "body":{"type":"parcel.arrived","data":{"name":"Sample parcel"}}})
    }

    fn runs(&self) -> u32 {
        self.owner
            .read(|db| Ok(db.query_row("SELECT count(*) FROM workflow_runs", [], |r| r.get(0))?))
            .unwrap()
    }

    async fn denied(&self, i: Value) {
        assert_eq!(self.agent.call("routines.webhook_deliver", i).await.unwrap_err().code, Code::Denied);
    }
}

#[tokio::test]
async fn an_owner_run_without_a_message_cannot_propose_a_webhook_edit() {
    let f = Fixture::new().await;
    let list = || call(&f.owner, "routines.webhooks", json!({}));
    let before = list().await;
    let mut edit = before[0]["draft"].clone();
    edit["only"] = json!([]);
    let op = "routines.webhook_draft";
    // The fixture's active root chat belongs to the owner but has no message.
    // Even an owner-started ask with an open direct chat is unattended.
    let ask = Fixture::run(&f.owner, id(&f.sender), RunKind::Ask, Actor::Owner).await;
    for actor in [&f.agent, &ask] {
        assert_eq!(actor.tool(op).await.unwrap_err().code, Code::NotFound);
        for (name, input) in [(op, edit.clone()), ("tools.call", json!({"name":op,"input":edit}))] {
            let error = actor.call(name, input).await.unwrap_err();
            assert_eq!(error.code, Code::InvalidInput);
            assert!(error.message.contains("direct chat"));
        }
    }
    assert_eq!(list().await, before);
    assert_eq!(f.runs(), 0);
}

#[tokio::test]
async fn exact_owner_grant_allows_one_scoped_send_per_delivery_id() {
    let f = Fixture::new().await;
    let review = f.review().await;
    assert_eq!(review["review"]["routine"], "Read parcel events");
    assert_eq!(review["review"]["sender"], "Blue jay");
    assert_eq!(review["review"]["receiver"], "Wagtail");
    assert!(review["review"].get("secret").is_none());
    assert_eq!(call(&f.agent, "routines.webhook_capabilities", json!({})).await, json!([]));

    let member =
        f.owner.clone().with_actor(Actor::Person { device_id: "dev_sample".into(), role: Role::Member });
    let request = f.confirmation(&review);
    for actor in [&member, &f.agent] {
        assert_eq!(
            actor.call("routines.webhook_grant", request.clone()).await.unwrap_err().code,
            Code::Denied
        );
    }
    let grant = call(&f.owner, "routines.webhook_grant", request.clone()).await;
    assert_eq!(grant["expires_at"], testkit::START + 15 * MINUTE);
    assert!(f.review().await["review"].is_null());
    assert_eq!(
        f.owner.call("routines.webhook_grant", request.clone()).await.unwrap_err().code,
        Code::Conflict
    );
    let capabilities = call(&f.agent, "routines.webhook_capabilities", json!({})).await;
    assert_eq!(capabilities[0]["capability"], grant["id"]);
    assert_eq!(capabilities[0]["routine_id"], f.routine);
    assert!(capabilities[0].get("secret").is_none() && capabilities[0].get("url").is_none());

    let event = f.event(&grant);
    let mut wrong = event.clone();
    wrong["routine_id"] = json!("wf_another");
    f.denied(wrong).await;
    let mut wrong = event.clone();
    wrong["capability"] = json!("cap_another");
    f.denied(wrong).await;
    let wrong_agent = Fixture::run(&f.owner, id(&f.receiver), RunKind::Chat, Actor::Owner).await;
    let delegated = Fixture::run(&f.owner, id(&f.sender), RunKind::Chat, f.agent.actor.clone()).await;
    let job = Fixture::run(&f.owner, id(&f.sender), RunKind::Ask, Actor::Owner).await;
    let other =
        call(&f.owner, "workspaces.create", json!({"name":"Second workspace","kind":"business"})).await;
    let wrong_workspace = f.owner.k.ctx(f.agent.actor.clone(), other["id"].as_str());
    for actor in [&member, &f.owner, &wrong_agent, &delegated, &job, &wrong_workspace] {
        assert_eq!(
            actor.call("routines.webhook_deliver", event.clone()).await.unwrap_err().code,
            Code::Denied
        );
    }
    let mut remote = event.clone();
    remote["url"] = json!("https://example.invalid");
    assert!(f.agent.call("routines.webhook_deliver", remote).await.is_err());
    let run_id = f.agent.actor.run_id().unwrap();
    f.owner
        .write(|tx| {
            tx.execute("UPDATE runs SET people='[\"dev_sample\"]' WHERE id=?", [run_id])?;
            Ok(())
        })
        .unwrap();
    f.denied(event.clone()).await;
    f.owner
        .write(|tx| {
            tx.execute("UPDATE runs SET people='[]' WHERE id=?", [run_id])?;
            Ok(())
        })
        .unwrap();

    let deny = call(
        &f.owner,
        "permissions.save",
        json!({"policy":{"title":"Block test events","rule":"deny",
        "scope":{"tools":["routines.webhook_deliver"],"agent_ids":[f.sender]}}}),
    )
    .await;
    f.denied(event.clone()).await;
    call(&f.owner, "permissions.remove", json!({"id":deny["id"]})).await;
    let mut filtered = event.clone();
    filtered["body"]["type"] = json!("parcel.left");
    assert_eq!(call(&f.agent, "routines.webhook_deliver", filtered).await["status"], "filtered");
    assert_eq!(f.runs(), 0);
    let started = call(&f.agent, "routines.webhook_deliver", event.clone()).await;
    assert_eq!(started["status"], "started");
    let view = call(&f.owner, "workflows.run_get", json!({"id":started["run_id"]})).await;
    let page = call(&f.owner, "workflows.runs", json!({"workflow_id":f.routine})).await;
    for entry in [&view, &page["runs"][0]] {
        assert_eq!(entry["via"], "agent_webhook");
        assert_eq!(entry["started_on"], "this_server");
        assert!(entry["cause"]["key"].is_null());
        assert!(!entry.to_string().contains(id(&grant["id"])));
    }
    let (input, hands): (String, String) = f
        .owner
        .read(|db| {
            Ok(db.query_row(
                "SELECT input,hands FROM workflow_runs WHERE id=?",
                [id(&started["run_id"])],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    let input: Value = serde_json::from_str(&input).unwrap();
    assert_eq!(input["body"], event["body"]);
    assert_eq!(input["headers"], json!({}));
    assert!(hands.contains(id(&f.sender)));
    assert_eq!(call(&f.agent, "routines.webhook_deliver", event.clone()).await["status"], "duplicate");

    call(&f.owner, "routines.webhook_revoke", json!({"id":f.routine,"grant_id":grant["id"]})).await;
    f.denied(event).await;
    assert_eq!(f.owner.call("routines.webhook_grant", request).await.unwrap_err().code, Code::Conflict);
    let again = f.grant().await;
    assert_ne!(again["id"], grant["id"]);
    assert_eq!(call(&f.agent, "routines.webhook_deliver", f.event(&again)).await["status"], "duplicate");
    assert_eq!(f.runs(), 1);
}

#[tokio::test]
async fn expiry_and_changes_fence_off_reviewed_access() {
    let f = Fixture::new().await;
    let expiring = f.grant().await;
    f.clock.advance(15 * MINUTE);
    f.denied(f.event(&expiring)).await;
    assert_eq!(call(&f.agent, "routines.webhook_capabilities", json!({})).await, json!([]));

    let review = f.review().await;
    let w = call(&f.owner, "workflows.get", json!({"id":f.routine})).await;
    call(
        &f.owner,
        "workflows.hook_secret",
        json!({"workflow_id":f.routine,"node_id":"incoming_event",
        "revision":w["revision"],"renew":true}),
    )
    .await;
    assert_eq!(
        f.owner.call("routines.webhook_grant", f.confirmation(&review)).await.unwrap_err().code,
        Code::Conflict
    );

    let grant = f.grant().await;
    let w = call(&f.owner, "workflows.get", json!({"id":f.routine})).await;
    call(
        &f.owner,
        "workflows.hook_secret",
        json!({"workflow_id":f.routine,"node_id":"incoming_event",
        "revision":w["revision"],"renew":true}),
    )
    .await;
    f.denied(f.event(&grant)).await;

    let ws = f.owner.workspace().unwrap();
    let grant = f.grant().await;
    call(&f.owner, "devices.revoke", json!({"id":"dev_sample"})).await;
    f.denied(f.event(&grant)).await;

    let grant = f.grant().await;
    call(&f.owner, "agents.update", json!({"id":f.receiver,"name":"Robin"})).await;
    f.denied(f.event(&grant)).await;

    let grant = f.grant().await;
    call(&f.owner, "workspaces.update", json!({"id":ws,"name":"Parcel desk"})).await;
    f.denied(f.event(&grant)).await;

    let grant = f.grant().await;
    let w = call(&f.owner, "workflows.get", json!({"id":f.routine})).await;
    call(&f.owner, "workflows.pause", json!({"id":f.routine})).await;
    f.denied(f.event(&grant)).await;
    call(&f.owner, "workflows.publish", json!({"id":f.routine,"hash":w["hash"],"version":w["version"]}))
        .await;
    f.denied(f.event(&grant)).await;

    let grant = f.grant().await;
    let mut draft = call(&f.owner, "routines.webhooks", json!({})).await[0]["draft"].clone();
    draft["only"][0]["equals"] = json!("parcel.inspected");
    call(&f.owner, "routines.webhook_draft", draft).await;
    f.denied(f.event(&grant)).await;
    assert_eq!(f.runs(), 0);
}
