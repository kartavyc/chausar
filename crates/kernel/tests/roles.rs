//! People at paired devices are limited by their role, at every door including `tools.call`.

use chausar_kernel::{Actor, Code, Role, testkit};
use serde_json::json;

fn person(k: &chausar_kernel::Kernel, role: Role) -> chausar_kernel::Ctx {
    k.ctx(Actor::Person { device_id: "dev_test".into(), role }, Some(&testkit::first_workspace(k)))
}

#[tokio::test]
async fn viewer_reads_only_and_member_is_refused_admin() {
    let k = testkit::kernel(vec![]).await;
    let ws = json!({ "name": "Side work", "kind": "business" });
    let policy = json!({ "policy": { "title": "Never send", "rule": "deny" } });

    let viewer = person(&k, Role::Viewer);
    assert!(viewer.call("workspaces.list", json!({})).await.is_ok());
    for (op, input) in [
        ("workspaces.create", ws.clone()),
        ("tools.call", json!({ "name": "workspaces.create", "input": ws })),
    ] {
        let e = viewer.call(op, input).await.unwrap_err();
        assert_eq!(e.code, Code::Denied, "viewer {op}: {e:?}");
    }

    let member = person(&k, Role::Member);
    assert!(member.call("workspaces.create", json!({ "name": "Shop", "kind": "business" })).await.is_ok());
    for (op, input) in [
        ("permissions.save", policy.clone()),
        ("tools.call", json!({ "name": "permissions.save", "input": policy })),
    ] {
        let e = member.call(op, input).await.unwrap_err();
        assert_eq!(e.code, Code::Denied, "member {op}: {e:?}");
    }
    // A member once opened the owner's network to agents this way: the web guard trusts this list.
    let key = "connect.private_hosts";
    let open = json!({ "key": key, "value": ["169.254.169.254"] });
    let first = json!({ "id": testkit::first_workspace(&k) });
    for (op, input) in [
        ("settings.set", open.clone()),
        ("tools.call", json!({ "name": "settings.set", "input": open })),
        ("workspaces.archive", first),
    ] {
        let e = member.call(op, input).await.unwrap_err();
        assert_eq!(e.code, Code::Denied, "member {op}: {e:?}");
    }
    let o = testkit::owner(&k);
    assert!(o.call("settings.get", json!({ "key": key })).await.unwrap().is_null(), "nothing was set");
    assert!(o.call("settings.set", json!({ "key": "look", "value": "dark" })).await.is_ok());

    // A device paired with the owner role is admitted as `Actor::Owner` by the server's gate.
    assert!(Role::Owner.allows(chausar_kernel::Effect::Admin));
}
