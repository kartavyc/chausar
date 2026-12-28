use super::{REMOVED, Sessions};
use crate::{ServerModule, devices::task_people, teammates};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Kernel, Reach, Role, testkit};
use serde_json::{Value, json};

const PREVIEW: &str = "devices.preview_remove_team_member";
const REMOVE: &str = "devices.remove_team_member";

struct Team {
    k: Kernel,
    shared: String,
    personal: String,
    other_personal: String,
    other: String,
}

impl Team {
    async fn start() -> Self {
        let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
        let other = testkit::first_workspace(&k);
        let team = testkit::owner(&k)
            .call(
                "devices.team_create",
                json!({
                    "id":"fictional-team", "shared":{"name":"Workshop"},
                    "first_name":"Lee", "first":{"name":"Lee personal"},
                    "second_name":"Nila", "second":{"name":"Nila personal"}
                }),
            )
            .await
            .unwrap();
        let shared = team["shared_id"].as_str().unwrap().to_owned();
        let personal = team["first_id"].as_str().unwrap().to_owned();
        let other_personal = team["second_id"].as_str().unwrap().to_owned();
        let team = Self { k, shared, personal, other_personal, other };
        team.device(
            "laptop",
            "Lee",
            "member",
            Some(&team.personal),
            &[&team.shared, &team.personal, &team.other],
        );
        team.device(
            "tablet",
            "Workshop tablet",
            "viewer",
            Some(&team.personal),
            &[&team.shared, &team.personal],
        );
        team.device("namesake", "Lee", "member", None, &[&team.shared, &team.other]);
        team.device(
            "other-member",
            "Lee",
            "member",
            Some(&team.other_personal),
            &[&team.shared, &team.other_personal],
        );
        team.invite("member-invite", Some(&team.personal), "laptop", &[&team.shared, &team.personal]);
        team.invite(
            "other-invite",
            Some(&team.other_personal),
            "other-member",
            &[&team.shared, &team.other_personal],
        );
        team.invite("namesake-invite", None, "laptop", &[&team.shared]);
        team
    }

    fn device(&self, id: &str, name: &str, role: &str, room: Option<&str>, workspaces: &[&str]) {
        self.k.db().write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,team_room,workspaces) VALUES(?,?,?,?,?,?,?)",
                params![id, name, role, id, tx.now, room, serde_json::to_string(workspaces)?],
            )?;
            Ok(())
        }).unwrap();
    }

    fn invite(&self, id: &str, room: Option<&str>, sponsor: &str, workspaces: &[&str]) {
        self.k.db().write(|tx| {
            tx.execute(
                "INSERT INTO pairings(id,code_hash,name,role,expires_at,created_at,team_room,team_source,workspaces)
                 VALUES(?,?,'Lee','member',?,?,?,?,?)",
                params![id, id, tx.now+60_000, tx.now, room, room.map(|_| sponsor), serde_json::to_string(workspaces)?],
            )?;
            Ok(())
        }).unwrap();
    }

    fn owner(&self) -> Ctx {
        self.k.ctx(Actor::Owner, Some(&self.shared))
    }

    async fn preview(&self) -> Value {
        self.owner().call(PREVIEW, json!({"personal_id":self.personal})).await.unwrap()
    }

    fn input(&self, preview: &Value) -> Value {
        json!({"personal_id":self.personal,"revision":preview["revision"]})
    }

    fn access(&self, id: &str, ws: &str) -> bool {
        self.k.db().read(|db| Ok(teammates::theirs(db, id)?.unwrap().contains(ws))).unwrap()
    }

    fn invite_active(&self, id: &str) -> bool {
        self.k
            .db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT used_at IS NULL AND expires_at>? FROM pairings WHERE id=?",
                    params![self.k.now(), id],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    }

    fn receipt_count(&self) -> i64 {
        self.k
            .db()
            .read(|db| Ok(db.query_row("SELECT COUNT(*) FROM events WHERE kind=?", [REMOVED], |r| r.get(0))?))
            .unwrap()
    }
}

#[tokio::test]
async fn removes_confirmed_workspace_access_and_its_invites_as_one_change() {
    let team = Team::start().await;
    let sessions = team.k.ext::<Sessions>().unwrap();
    let (_, laptop) = sessions.open("laptop");
    let (_, tablet) = sessions.open("tablet");
    let (_, size_check) = sessions.open("tablet");
    let (_, namesake) = sessions.open("namesake");
    let (_, other_member) = sessions.open("other-member");
    let cursor =
        || team.k.db().read(|db| Ok(task_people::reader(db, &team.personal, "laptop")?.cursor)).unwrap();
    let personal_before = cursor();
    let review = team.preview().await;
    assert_eq!(review["member_name"], "Lee");
    assert_eq!(review["workspace_name"], "Workshop");
    assert_eq!(review["devices"].as_array().unwrap().len(), 2);
    assert_eq!(review["devices"][0]["id"], "laptop");
    assert_eq!(review["devices"][1]["id"], "tablet");
    assert_eq!(review["invites"].as_array().unwrap().len(), 1);
    assert_eq!(review["invites"][0]["id"], "member-invite");
    assert!(review["invites"][0].get("code_hash").is_none());
    assert!(team.access("laptop", &team.shared) && team.invite_active("member-invite"));

    let input = team.input(&review);
    let c = team.owner();
    let (first, repeated) = tokio::join!(c.call(REMOVE, input.clone()), c.call(REMOVE, input.clone()));
    assert_eq!(first.unwrap(), json!({"ok":true}));
    assert_eq!(repeated.unwrap(), json!({"ok":true}));
    assert_eq!(team.receipt_count(), 1);
    assert!(laptop.is_cancelled() && tablet.is_cancelled() && size_check.is_cancelled());
    assert!(!namesake.is_cancelled() && !other_member.is_cancelled());
    for id in ["laptop", "tablet"] {
        assert!(!team.access(id, &team.shared));
        assert!(team.access(id, &team.personal));
        assert!(crate::devices::connections::current(&team.k, id, None).unwrap());
    }
    assert_eq!(personal_before, cursor());
    assert!(team.access("laptop", &team.other));
    assert!(team.access("namesake", &team.shared));
    assert!(team.access("other-member", &team.shared));
    assert!(!team.invite_active("member-invite"));
    assert!(team.invite_active("other-invite") && team.invite_active("namesake-invite"));

    // A retry with the exact commit receipt cannot remove a later grant or close its socket.
    team.owner()
        .call(
            "devices.set_workspaces",
            json!({"id":"laptop", "workspaces":[team.shared,team.personal,team.other]}),
        )
        .await
        .unwrap();
    team.invite("new-invite", Some(&team.personal), "laptop", &[&team.shared, &team.personal]);
    let (_, later) = sessions.open("laptop");
    assert_eq!(team.owner().call(REMOVE, input).await.unwrap(), json!({"ok":true}));
    assert!(team.access("laptop", &team.shared) && team.invite_active("new-invite"));
    assert!(!later.is_cancelled());
    assert_eq!(team.receipt_count(), 1);
    team.k.shutdown().await;
}

#[tokio::test]
async fn rejects_stale_or_unreviewed_requests_and_rolls_back_a_partial_failure() {
    let team = Team::start().await;
    let c = team.owner();
    let sessions = team.k.ext::<Sessions>().unwrap();
    let (_, laptop) = sessions.open("laptop");

    assert!(c.call(REMOVE, json!({"personal_id":team.personal})).await.is_err());
    assert_eq!(
        c.call(REMOVE, json!({"personal_id":team.personal,"revision":"unreviewed"})).await.unwrap_err().code,
        Code::Conflict
    );
    let first = team.input(&team.preview().await);
    let wrong_workspace = team.k.ctx(Actor::Owner, Some(&team.personal));
    assert!(wrong_workspace.call(REMOVE, first.clone()).await.is_err());
    let wrong_member = json!({"personal_id":team.other_personal,"revision":first["revision"]});
    assert_eq!(c.call(REMOVE, wrong_member).await.unwrap_err().code, Code::Conflict);

    for name in ["Renamed", "Lee"] {
        c.call("devices.rename", json!({"id":"laptop","name":name})).await.unwrap();
    }
    assert_eq!(c.call(REMOVE, first).await.unwrap_err().code, Code::Conflict);
    let before_pairing = team.input(&team.preview().await);
    team.k
        .db()
        .write(|tx| {
            tx.execute("UPDATE pairings SET used_at=? WHERE id='member-invite'", [tx.now])?;
            Ok(())
        })
        .unwrap();
    team.device("late", "Late device", "member", Some(&team.personal), &[&team.shared, &team.personal]);
    assert_eq!(c.call(REMOVE, before_pairing).await.unwrap_err().code, Code::Conflict);
    assert!(team.access("late", &team.shared));

    let before_invite = team.input(&team.preview().await);
    team.invite("late-invite", Some(&team.personal), "late", &[&team.shared, &team.personal]);
    assert_eq!(c.call(REMOVE, before_invite).await.unwrap_err().code, Code::Conflict);
    let current = team.input(&team.preview().await);
    team.k
        .db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER reject_cancel BEFORE UPDATE OF expires_at ON pairings
             WHEN OLD.id='late-invite' BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    assert!(c.call(REMOVE, current.clone()).await.is_err());
    assert!(team.access("laptop", &team.shared) && team.invite_active("late-invite"));
    assert!(!laptop.is_cancelled());
    assert_eq!(team.receipt_count(), 0);
    team.k
        .db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER reject_cancel;")?;
            Ok(())
        })
        .unwrap();
    team.k.clock().advance(60_001);
    assert_eq!(c.call(REMOVE, current).await.unwrap_err().code, Code::Conflict);
    assert!(team.access("laptop", &team.shared) && team.access("late", &team.shared));
    team.k.shutdown().await;
}

#[tokio::test]
async fn only_owners_can_review_or_remove_and_single_device_revocation_stays_separate() {
    let team = Team::start().await;
    let input = team.input(&team.preview().await);
    let mut actors = vec![
        Actor::Person { device_id: "laptop".into(), role: Role::Member },
        Actor::Person { device_id: "tablet".into(), role: Role::Viewer },
        Actor::system("fictional"),
    ];
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        actors.push(Actor::Workflow {
            workflow_id: "fictional".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        });
    }
    for actor in actors {
        let c = team.k.ctx(actor, Some(&team.shared));
        assert!(c.call(PREVIEW, json!({"personal_id":team.personal})).await.is_err());
        assert!(c.call(REMOVE, input.clone()).await.is_err());
    }
    let stale_owner = team.owner().with_device(Some("laptop"), true);
    assert_eq!(
        stale_owner.call(PREVIEW, json!({"personal_id":team.personal})).await.unwrap_err().code,
        Code::Denied
    );
    assert_eq!(stale_owner.call(REMOVE, input.clone()).await.unwrap_err().code, Code::Denied);
    assert!(team.access("laptop", &team.shared));
    assert!(team.invite_active("member-invite"));
    team.owner().call("devices.revoke", json!({"id":"laptop"})).await.unwrap();
    assert!(!team.access("laptop", &team.personal));
    assert!(team.access("tablet", &team.shared));
    assert!(team.invite_active("member-invite"));
    assert_eq!(team.receipt_count(), 0);
    assert_eq!(team.owner().call(REMOVE, input).await.unwrap_err().code, Code::Conflict);
    team.owner().call(REMOVE, team.input(&team.preview().await)).await.unwrap();
    assert!(team.access("tablet", &team.personal));
    assert!(!team.invite_active("member-invite"));
    team.k.shutdown().await;
}
