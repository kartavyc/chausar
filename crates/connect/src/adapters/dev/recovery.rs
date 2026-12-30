//! GitHub does not accept an idempotency key for these writes. A workflow puts
//! a fresh, opaque reference in the Markdown source. Keep only the digest of
//! the exact outgoing body locally. Neither a receipt reader nor another run
//! using the same words can predict the next reference.
use super::*;
use crate::{Hub, connection, content_hash};
use chausar_kernel::{
    Actor, Ctx, Op, Setup,
    external::{self, Receipt, ReceiptState},
    rusqlite::Connection as Db,
};

pub(crate) fn marked(ctx: &Ctx, verb: &str) -> bool {
    matches!(ctx.actor, Actor::Workflow { .. }) && matches!(verb, "create_issue" | "review" | "comment")
}

fn changed() -> Error {
    Error::conflict("The GitHub account or action changed. Check the original receipt.")
}
fn unresolved() -> Error {
    Error::new(Code::Uncertain, "GitHub could not confirm this action. Nothing was resent.")
        .recovery("Check the original issue or pull request before answering.")
}

fn binding(row: &connection::Connection) -> String {
    content_hash(&json!([
        row.id,
        row.connector,
        row.account.as_ref().map(|a| &a.id),
        row.config["base_url"],
        row.method,
        row.belongs_to
    ]))
}

pub(crate) fn content(ctx: &Ctx, row: &connection::Connection, verb: &str, input: &Value) -> String {
    content_hash(&json!([binding(row), input, marked(ctx, verb)]))
}

pub(crate) fn prepare(c: &Conn, verb: &str, request: &mut Value, wire: &mut Value) -> Result<()> {
    let account = doer(c).and_then(|id| id.parse::<u64>().ok()).filter(|id| *id > 0).ok_or_else(changed)?;
    request["connection_id"] = json!(c.row.id);
    request["github"] =
        json!({"account": account, "binding": binding(&c.row), "server": content_hash(&json!(c.base()))});
    if marked(&c.ctx, verb) {
        let body = if verb == "review" {
            let review: Review = parse(wire.clone())?;
            review.words().unwrap_or_default().to_string()
        } else {
            wire["body"].as_str().unwrap_or_default().to_string()
        };
        let tag = format!("<!-- chausar:{} -->", uuid::Uuid::new_v4().simple());
        wire["body"] = if body.is_empty() { json!(tag) } else { json!(format!("{body}\n\n{tag}")) };
        request["github"]["body_digest"] = json!(content_hash(&wire["body"]));
        // Limit reads in busy repositories. Clock skew can leave a lookup
        // inconclusive, never authorize a resend.
        if verb != "review" {
            request["github"]["since"] =
                json!(crate::adapters::iso(c.ctx.k.now() - 10 * chausar_kernel::MINUTE));
        }
    }
    Ok(())
}

/// A fresh attempt has a different random reference. Everything the owner
/// chose must still match, even when the last attempt was marked not done.
pub(crate) fn same(old: &Receipt, request: &Value) -> Result<()> {
    let mut now = request.clone();
    let previous = &old.request["github"];
    if previous.is_null() {
        // Legacy receipts did not record the account. Preserve their duplicate
        // barrier, but never use them for a provider lookup.
        let fields = now.as_object_mut().ok_or_else(changed)?;
        fields.remove("connection_id");
        fields.remove("github");
    } else {
        if matches!(old.state, ReceiptState::Failed | ReceiptState::NotDone)
            && previous["approval"].is_string()
            && previous["approval"] == now["github"]["approval"]
        {
            return Err(changed());
        }
        for field in ["body_digest", "approval", "since"] {
            if let Some(value) = previous.get(field) {
                now["github"][field] = value.clone();
            } else if let Some(fields) = now["github"].as_object_mut() {
                fields.remove(field);
            }
        }
    }
    if old.request != now || !old.key.starts_with(&format!("{}:", old.tool)) {
        if matches!(old.state, ReceiptState::Sending | ReceiptState::Uncertain) {
            return Err(changed());
        }
        return Err(Error::conflict("This key was used for a different GitHub action.")
            .recovery("Use a new key. Nothing was sent this time."));
    }
    Ok(())
}

fn current(db: &Db, c: &Conn, request: &Value) -> Result<()> {
    let row = connection::get(db, &c.row.workspace_id, &c.row.id)?;
    if row.connector != "github"
        || !connection::works(&row)
        || row.orphaned
        || request["connection_id"] != row.id
        || request["github"]["binding"] != binding(&row)
        || request["github"]["server"] != content_hash(&json!(c.base()))
    {
        return Err(changed());
    }
    Ok(())
}

/// A preflight GET can outlive the connection that authorized it.
pub(super) fn still_connected(c: &Conn) -> Result<()> {
    c.ctx.read(|db| {
        let now = connection::get(db, &c.row.workspace_id, &c.row.id)?;
        if !connection::works(&now) || now.orphaned || binding(&now) != binding(&c.row) {
            return Err(changed());
        }
        Ok(())
    })
}

pub(crate) fn check_account(c: &Conn, request: &Value) -> Result<()> {
    c.ctx.read(|db| current(db, c, request))
}

pub(super) fn check_labels(value: &Value) -> Result<()> {
    if value.as_array().is_some_and(|a| a.iter().all(|l| l["name"].is_string())) {
        Ok(())
    } else {
        Err(unresolved())
    }
}

fn positive(v: &Value) -> Result<u64> {
    v.as_u64().filter(|i| *i > 0).ok_or_else(unresolved)
}

pub(super) fn created(c: &Conn, verb: &str, v: &Value, review: Option<&Review>) -> Result<Value> {
    let id = positive(&v["id"])?;
    if v["html_url"].as_str().is_none_or(|url| url.is_empty()) {
        return Err(unresolved());
    }
    let mut out = json!({"id": id.to_string(), "url": v["html_url"], "account_id": doer(c)});
    if marked(&c.ctx, verb) || !v["user"].is_null() {
        let author = positive(&v["user"]["id"])?;
        if doer(c).and_then(|id| id.parse().ok()) != Some(author) {
            return Err(unresolved());
        }
    }
    if verb == "create_issue" {
        if v.get("pull_request").is_some() {
            return Err(unresolved());
        }
        out["number"] = json!(positive(&v["number"])?);
        out["added"] = json!(label_names(&v["labels"]));
    }
    if let Some(r) = review {
        let state = match r.decision {
            Decision::Approve => "APPROVED",
            Decision::Comment => "COMMENTED",
            Decision::RequestChanges => "CHANGES_REQUESTED",
        };
        if v["state"] != state
            || (marked(&c.ctx, verb) && !v["commit_id"].is_string())
            || v.get("commit_id")
                .is_some_and(|sha| !sha.as_str().is_some_and(|s| s.eq_ignore_ascii_case(&r.commit)))
        {
            return Err(unresolved());
        }
        out["state"] = json!(state);
        out["commit_id"] = json!(r.commit);
    }
    Ok(out)
}

/// Only read from the pinned connection. Never follow a URL found in a
/// comment, a webhook or a response. A bounded, incomplete list proves nothing.
pub(crate) async fn lookup(c: &Conn, verb: &str, request: &Value) -> Result<Value> {
    let proof = &request["github"];
    let digest = proof["body_digest"].as_str().ok_or_else(unresolved)?;
    let repo = request["repo"].as_str().ok_or_else(unresolved)?;
    let n = request["number"].to_string();
    let (mut url, field, parent) = match verb {
        "comment" => {
            (gh_url(c, repo, &["issues", &n, "comments"])?, "issue_url", gh_url(c, repo, &["issues", &n])?)
        }
        "review" => (
            gh_url(c, repo, &["pulls", &n, "reviews"])?,
            "pull_request_url",
            gh_url(c, repo, &["pulls", &n])?,
        ),
        "create_issue" => (gh_url(c, repo, &["issues"])?, "repository_url", gh_url(c, repo, &[])?),
        _ => return Err(unresolved()),
    };
    if verb == "create_issue" {
        url.query_pairs_mut().append_pair("state", "all");
    }
    if let Some(since) = proof["since"].as_str() {
        url.query_pairs_mut().append_pair("since", since);
    }
    let mut found = None;
    for page in 1..=3 {
        check_account(c, request)?;
        let mut list = url.clone();
        list.query_pairs_mut().append_pair("per_page", "100").append_pair("page", &page.to_string());
        let items =
            gh(c, |t| c.http().get(list.clone()).bearer_auth(t.expose())).await.map_err(|_| unresolved())?;
        let items = items.as_array().ok_or_else(unresolved)?;
        for v in items {
            if !v["body"].is_string() || content_hash(&v["body"]) != digest {
                continue;
            }
            if found.is_some()
                || v["user"]["id"] != proof["account"]
                || !v[field].as_str().is_some_and(|s| s.eq_ignore_ascii_case(parent.as_str()))
                || (verb == "create_issue" && v["title"] != request["title"])
                || (verb == "review" && !v["commit_id"].is_string())
            {
                return Err(unresolved());
            }
            let review = if verb == "review" { Some(parse(request.clone())?) } else { None };
            let mut result = created(c, verb, v, review.as_ref())?;
            // Cross-check the provider's own resource address. An issue is
            // addressed by number, comments and reviews by their database IDs.
            let id = result["id"].as_str().ok_or_else(unresolved)?;
            let resource = match verb {
                "comment" => gh_url(c, repo, &["issues", "comments", id])?,
                "review" => gh_url(c, repo, &["pulls", &n, "reviews", id])?,
                _ => gh_url(c, repo, &["issues", &result["number"].to_string()])?,
            };
            if v.get("url")
                .is_some_and(|u| !u.as_str().is_some_and(|s| s.eq_ignore_ascii_case(resource.as_str())))
            {
                return Err(unresolved());
            }
            // Labels on an existing issue may have changed since creation.
            if verb == "create_issue" {
                result["added"] = json!([]);
            }
            found = Some(result);
        }
        if items.len() < 100 {
            check_account(c, request)?;
            return found.ok_or_else(unresolved);
        }
    }
    Err(unresolved())
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GitHubActionCheck {
    id: String,
    attempt: u32,
}

fn target(db: &Db, ws: &str, i: &GitHubActionCheck) -> Result<Receipt> {
    let r = external::get(db, &i.id).map_err(|_| changed())?;
    if r.workspace_id.as_deref() != Some(ws) {
        return Err(changed());
    }
    if r.attempts != i.attempt
        || r.state != ReceiptState::Uncertain
        || !r.request["github"]["body_digest"].is_string()
        || !matches!(r.tool.as_str(), "github.comment" | "github.create_issue" | "github.review")
    {
        return Err(changed());
    }
    Ok(r)
}

async fn check(ctx: Ctx, i: GitHubActionCheck) -> Result<Receipt> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can check a GitHub action."));
    }
    let ws = ctx.workspace()?;
    let r = ctx.read(|db| target(db, ws, &i))?;
    let id = r.request["connection_id"].as_str().ok_or_else(changed)?;
    let row = ctx.read(|db| connection::get(db, ws, id))?;
    let c = ctx.k.ext::<Hub>().ok_or_else(changed)?.conn(&ctx, row)?;
    let result = lookup(&c, r.tool.strip_prefix("github.").ok_or_else(changed)?, &r.request).await?;
    ctx.write(|tx| {
        let now = target(tx, ws, &i)?;
        if now.request != r.request || now.tool != r.tool || now.key != r.key {
            return Err(changed());
        }
        current(tx, &c, &r.request)?;
        tx.execute("UPDATE receipts SET response=?, error=NULL WHERE id=?", (result.to_string(), &r.id))?;
        external::settle(tx, &r.id, true, None)
    })
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("connections.check_github_action", "Check an action on GitHub").ui_only().owner_only(),
        check,
    );
}
