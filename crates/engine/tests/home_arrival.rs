//! Real chat storage and Home operations, without starting any agent run.
use chausar_agents::{
    message::{self, NewMessage},
    types::{Part, Sender},
};
use chausar_kernel::{Actor, Clock, Code, Ctx, HOUR, Role, testkit};
use serde_json::{Value, json};

const MEETING: &str = "I agreed to meet Nila at Blue Hall at 2 pm today.";
const ARRIVAL: &str = "I'll arrive at Blue Hall at 14:30 today.";

async fn call(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn setup(now: i64) -> (Ctx, Clock, String) {
    let clock = Clock::manual(now);
    let k = testkit::open(testkit::temp_home(), clock.clone(), chausar_engine::modules());
    let c = testkit::owner(&k);
    call(
        &c,
        "briefings.settings_save",
        json!({
            "morning":false, "morning_at":"08:00", "evening":false, "evening_at":"18:00",
            "quiet_from":"00:00","quiet_to":"00:00"
        }),
    )
    .await;
    let agent = call(&c, "agents.create", json!({"name":"Teal"})).await;
    call(&c, "briefings.primary_save", json!({"agent_id":agent["id"],"daily":3,"expected":0})).await;
    (c, clock, agent["id"].as_str().unwrap().to_owned())
}

async fn chat(c: &Ctx, agent: &str) -> String {
    call(c, "conversations.create", json!({"agent_ids":[agent],"title":"Private travel notes"})).await["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn insert(c: &Ctx, chat: &str, sender: Sender, part: Part) -> String {
    c.write(|tx| message::insert(tx, NewMessage::new(c.workspace()?, chat, &sender, vec![part]))).unwrap()
}
fn say(c: &Ctx, chat: &str, text: &str) -> String {
    insert(c, chat, Sender::Owner, Part::text(text))
}
async fn home(c: &Ctx) -> Value {
    call(c, "briefings.updates", json!({"expected":1})).await
}

#[tokio::test]
async fn both_sources_live_corrections_and_dismissal_use_the_normal_budget() {
    let (c, clock, agent) = setup(testkit::START).await;
    let id = chat(&c, &agent).await;
    let a = say(&c, &id, ARRIVAL);
    say(&c, &id, "Thanks for your help.");
    let m = say(&c, &id, MEETING);
    let first = home(&c).await;
    assert_eq!(first[0]["kind"], "late_arrival");
    assert_eq!(first[0]["source_id"], id);
    assert_eq!(
        first[0]["arrival"],
        json!({
            "meeting_id":m,"meeting_at":testkit::START+4*HOUR,
            "arrival_id":a,"arrival_at":testkit::START+4*HOUR+HOUR/2,"timezone":"Asia/Kolkata"
        })
    );
    for secret in ["Nila", "Blue Hall", "Private travel notes", "Thanks"] {
        assert!(!first.to_string().contains(secret));
    }
    say(&c, &id, MEETING);
    assert_eq!(home(&c).await, first);
    clock.advance(1000);
    let revised = say(&c, &id, "Correction. I will arrive at Blue Hall at 15:00 today.");
    let second = home(&c).await;
    assert_ne!(first[0]["id"], second[0]["id"]);
    assert_eq!(second[0]["arrival"]["arrival_id"], revised);
    call(
        &c,
        "messages.edit",
        json!({"id":revised,"text":"Correction. I will arrive at Blue Hall at 13:45 today."}),
    )
    .await;
    clock.advance(1000);
    assert_eq!(home(&c).await, json!([]));
    say(&c, &id, "Correction. My meeting at Blue Hall is cancelled.");
    assert_eq!(home(&c).await, json!([]));
    let another = chat(&c, &agent).await;
    say(&c, &another, "I agreed to meet Nila at Blue Hall at 2pm on Friday.");
    let last = say(&c, &another, "I will reach blue hall at 14:30 on 2026-01-09.");
    let third = home(&c).await;
    assert_eq!(third[0]["arrival"]["arrival_id"], last);
    call(&c, "briefings.update_dismiss", json!({"expected":1,"id":third[0]["id"]})).await;
    say(&c, &another, "I will reach blue hall at 14:30 on Friday.");
    assert_eq!(home(&c).await, json!([]));
    let count: i64 =
        c.read(|db| Ok(db.query_row("SELECT count(*) FROM briefing_updates", [], |r| r.get(0))?)).unwrap();
    assert_eq!(count, 3);
}

#[tokio::test]
async fn no_guesses_or_stale_pairs() {
    let (c, _, agent) = setup(testkit::START).await;
    for text in [
        "I arrive at Blue Hall at 2pm today.",
        "I arrive at Blue Hall at 13:59 today.",
        "I arrive at Blue Hall at 15:30 tomorrow.",
        "I arrive at Blue Hall East at 15:30 today.",
        "I arrive at Blue Hall at 15:30.",
        "I arrive at Blue Hall at 3 today.",
        "I might arrive at Blue Hall at 15:30 today.",
        "My train leaves Blue Hall at 15:30 today.",
        "Nila arrives at Blue Hall at 15:30 today.",
        "I arrive at Blue Hall at 15:30 EST today.",
        "I arrive at Blue Hall at 15:30 or 16:30 today.",
        "I arrive at Blue Hall at 15:30 today?",
    ] {
        let id = chat(&c, &agent).await;
        say(&c, &id, MEETING);
        say(&c, &id, text);
        assert_eq!(home(&c).await, json!([]), "{text}");
    }
    for change in [
        "I arrive at Blue Hall at 15:30 today.",
        "I'm meeting Mira at Blue Hall today at 13:30.",
        "Actually, 13:00 instead.",
        "Cancel that.",
        "Correction. I'm meeting Nila at Blue Hall today at 16:30.",
        "Our meeting moved to Green Hall.",
    ] {
        let id = chat(&c, &agent).await;
        say(&c, &id, MEETING);
        say(&c, &id, ARRIVAL);
        say(&c, &id, change);
        assert_eq!(home(&c).await, json!([]), "{change}");
    }
    let id = chat(&c, &agent).await;
    let m = say(&c, &id, MEETING);
    say(&c, &id, ARRIVAL);
    assert_eq!(home(&c).await[0]["arrival"]["meeting_id"], m);
    call(&c, "messages.remove", json!({"id":m})).await;
    assert_eq!(home(&c).await, json!([]));
}

#[tokio::test]
async fn direct_owner_statements_only_and_loss_of_access_withdraws_the_pair() {
    let (c, _, agent) = setup(testkit::START).await;
    let id = chat(&c, &agent).await;
    let other = chat(&c, &agent).await;
    say(&c, &id, MEETING);
    say(&c, &other, ARRIVAL);
    insert(&c, &id, Sender::Agent { agent_id: agent.clone() }, Part::text(ARRIVAL));
    insert(&c, &id, Sender::Person { device_id: "dev_guest".into() }, Part::text(ARRIVAL));
    let note = chat(&c, &agent).await;
    say(&c, &note, MEETING);
    insert(&c, &note, Sender::Owner, Part::note(ARRIVAL));
    let group = call(&c, "conversations.create", json!({"kind":"group","agent_ids":[agent]})).await;
    let group = group["id"].as_str().unwrap();
    say(&c, group, MEETING);
    say(&c, group, ARRIVAL);
    let lead = call(&c, "agents.lead", json!({})).await;
    let unselected = chat(&c, lead["id"].as_str().unwrap()).await;
    say(&c, &unselected, MEETING);
    say(&c, &unselected, ARRIVAL);
    assert_eq!(home(&c).await, json!([]));
    say(&c, &id, ARRIVAL);
    let first = home(&c).await;
    assert_eq!(first[0]["source_id"], id);
    assert_eq!(first.as_array().unwrap().len(), 1);
    for role in [Role::Member, Role::Viewer] {
        let member =
            c.k.ctx(Actor::Person { role, device_id: "dev_guest".into() }, Some(c.workspace().unwrap()));
        assert_eq!(
            member.call("briefings.updates", json!({"expected":1})).await.unwrap_err().code,
            Code::Denied
        );
    }
    let elsewhere = call(&c, "workspaces.create", json!({"name":"Elsewhere","kind":"business"})).await;
    let owner = c.k.ctx(Actor::Owner, elsewhere["id"].as_str());
    let other_agent = call(&owner, "agents.lead", json!({})).await;
    call(&owner, "briefings.primary_save", json!({"expected":0,"daily":3,"agent_id":other_agent["id"]}))
        .await;
    assert_eq!(home(&owner).await, json!([]));
    call(&c, "agents.update", json!({"id":agent,"tools":["objects.*"]})).await;
    assert_eq!(home(&c).await, json!([]));
    call(&c, "agents.update", json!({"id":agent,"tools":["messages.*"]})).await;
    assert_eq!(home(&c).await, first);
    call(
        &c,
        "permissions.save",
        json!({"policy":{"title":"Keep messages private","rule":"deny",
        "scope":{"tools":["messages.get"],"agent_ids":[agent]}}}),
    )
    .await;
    assert_eq!(home(&c).await, json!([]));
}

#[tokio::test]
async fn workspace_midnight_and_clock_changes_are_not_elapsed_days() {
    let (c, clock, agent) = setup(testkit::START + 13 * HOUR).await;
    let id = chat(&c, &agent).await;
    say(&c, &id, "My train arrives in Pune tomorrow at 08:20.");
    clock.advance(2 * HOUR);
    say(&c, &id, "I’m meeting Nila in Pune today at 8am.");
    assert_eq!(home(&c).await[0]["arrival"]["meeting_at"], testkit::START + 22 * HOUR);
    clock.advance(7 * HOUR);
    assert_eq!(home(&c).await, json!([]));
    call(&c, "workspaces.update", json!({"id":c.workspace().unwrap(),"timezone":"America/New_York"})).await;
    // In New York the first clock time is skipped, the second occurs twice.
    for (then, date, time) in
        [(1_772_892_000_000, "2026-03-08", "02:15"), (1_793_469_600_000, "2026-11-01", "01:15")]
    {
        clock.advance(then - clock.now());
        let id = chat(&c, &agent).await;
        let m = say(&c, &id, &format!("I have a meeting in Midvale at {time} on {date}."));
        say(&c, &id, &format!("My flight lands in Midvale at 04:00 on {date}."));
        assert_eq!(home(&c).await, json!([]));
        call(
            &c,
            "messages.edit",
            json!({"id":m, "text":format!("I have a meeting in Midvale at 03:30 on {date}.")}),
        )
        .await;
        clock.advance(1000);
        assert_eq!(home(&c).await[0]["arrival"]["timezone"], "America/New_York");
    }
}
