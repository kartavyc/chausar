//! A grouped query with more groups than it lists says so, and its first groups are the true first
//! ones: sorted over every group, never over the first 2,000 by name.

use chausar_business::Business;
use chausar_kernel::testkit::{self, owner};
use serde_json::{Value, json};

#[tokio::test]
async fn a_cut_list_of_groups_says_how_many_there_are_and_sorts_over_all_of_them() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = owner(&k);
    // 2,100 towns with one customer each, and the last town by name with five.
    for i in 0..2100 {
        let fields = json!({"name": format!("Customer {i}"), "city": format!("Town {i:04}")});
        c.call("objects.create", json!({"type": "customer", "fields": fields})).await.unwrap();
    }
    for i in 0..5 {
        let fields = json!({"name": format!("Zeta {i}"), "city": "Zeta"});
        c.call("objects.create", json!({"type": "customer", "fields": fields})).await.unwrap();
    }
    let q = |extra: Value| {
        let mut q = json!({"type": "customer", "group_by": [{"field": "city"}], "measures": [{"fn": "count", "as": "n"}]});
        q.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        q
    };
    let all = c.call("objects.query", q(json!({}))).await.unwrap();
    assert_eq!(all["total"], 2105, "every record is counted");
    assert_eq!(all["groups_total"], 2101);
    assert_eq!(all["groups"].as_array().unwrap().len(), 2000, "the list is cut, and says so");

    let top = c
        .call("objects.query", q(json!({"sort": [{"field": "n", "dir": "desc"}], "limit": 3})))
        .await
        .unwrap();
    assert_eq!(top["groups"][0]["key"]["city"], "Zeta", "sorted over every group: {top}");
    assert_eq!(top["groups"][0]["count"], 5);
    assert_eq!(top["groups_total"], 2101);

    // Without groups nothing is said about them.
    let rows = c.call("objects.query", json!({"type": "customer", "limit": 1})).await.unwrap();
    assert!(rows.get("groups_total").is_none());
}
