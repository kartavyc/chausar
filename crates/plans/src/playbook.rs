//! A ready-made way of working an option or a plan may start from. It has to be there, and what it
//! needs is read from the package itself: the advice cannot leave it out.

use chausar_kernel::{Code, Ctx, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What a playbook asks of the person before it can work.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlaybookFit")]
pub struct Fit {
    pub id: String,
    pub title: String,
    pub summary: String,
    /// Connections and the like, and whether each is there.
    pub needs: Vec<Need>,
    /// Questions only the person can answer, still open.
    pub asks: Vec<String>,
    /// What its author could not confirm; the person should check it before relying on it.
    pub check_before_relying: Vec<String>,
    /// It is in this workspace already.
    pub installed: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlaybookNeed")]
pub struct Need {
    pub title: String,
    pub ready: bool,
    pub words: String,
}

pub fn texts(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect()
}

/// The playbook by its id in the marketplace. None when there is none.
pub async fn fit(c: &Ctx, id: &str) -> Result<Option<Fit>> {
    Ok(find(c, id).await?.map(|(f, _)| f))
}
/// The same, with where its files are, for previewing and adding it.
pub async fn find(c: &Ctx, id: &str) -> Result<Option<(Fit, String)>> {
    if c.k.ops().get("market.get").is_none() {
        return Ok(None);
    }
    let d = match c.call("market.get", json!({ "kind": "playbook", "id": id })).await {
        Ok(d) => d,
        Err(e) if matches!(e.code, Code::NotFound | Code::InvalidInput) => return Ok(None),
        Err(e) => return Err(e),
    };
    let Some(path) = d["about"]["path"].as_str().map(str::to_string) else { return Ok(None) };
    let p = c.call("playbooks.preview", json!({ "path": path, "answers": {} })).await?;
    let get = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    let needs = d["needs"].as_array().into_iter().flatten();
    let fit = Fit {
        id: get(&d, "id"),
        title: get(&d, "title"),
        summary: get(&d, "summary"),
        needs: needs
            .map(|n| Need { title: get(n, "title"), ready: n["ready"] == true, words: get(n, "words") })
            .collect(),
        asks: p["questions"].as_array().into_iter().flatten().map(|q| get(q, "question")).collect(),
        check_before_relying: texts(&p["check_before_relying"]),
        installed: d["installed"].is_object(),
    };
    Ok(Some((fit, path)))
}
