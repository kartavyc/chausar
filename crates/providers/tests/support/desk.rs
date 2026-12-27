//! Using the providers module as the screens do.
#![allow(dead_code)]

use chausar_kernel::testkit::{eventually, owner};
use chausar_kernel::{Kernel, Result};
use serde_json::{Value, json};

/// Until every provider was looked for once.
pub async fn settled(k: &Kernel) {
    let looked = || {
        let n: i64 = k
            .db()
            .read(|c| {
                Ok(c.query_row("SELECT COUNT(*) FROM providers WHERE glanced_at IS NULL", [], |r| r.get(0))?)
            })
            .unwrap();
        n == 0
    };
    eventually("the results", looked).await;
}
pub async fn op(k: &Kernel, name: &str, input: Value) -> Result<Value> {
    owner(k).call(name, input).await
}
pub async fn one(k: &Kernel, id: &str) -> Value {
    let all = op(k, "providers.list", json!({})).await.unwrap();
    all.as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone()
}
