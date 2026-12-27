//! What a web call would really do. Data can leave inside an address or a header as well as in a
//! body, so reading is free only where the address is one that Chausar saw (`chausar_net::seen`),
//! or the workflow's own, written out in a version that the owner approved.

use crate::def::{Kind, Method, Node};
use crate::engine::store;
use crate::hands::{self, owners};
use crate::http::{WebCall, address};
use chausar_kernel::{Actor, Ctx, Effect, Facts};
use chausar_net::Url;
use chausar_net::seen::{self, Verdict};
use serde_json::{Map, Value, json};

/// Kinds of answer that can be asked for without telling anybody anything.
const PLAIN_KINDS: [&str; 6] =
    ["*/*", "application/json", "application/xml", "text/csv", "text/html", "text/plain"];

/// Judge a call by its real input. What cannot be read counts as sending.
pub async fn facts(ctx: Ctx, v: Value) -> Facts {
    let call = chausar_kernel::op::parse::<WebCall>(v).and_then(|i| Ok((address(&i)?, i)));
    let Ok((url, i)) = call else {
        return Facts {
            effect: Some(Effect::Send),
            summary: Some("Call a web address that cannot be read".into()),
            ..Default::default()
        };
    };
    let host = url.host_str().unwrap_or_default().to_string();
    let site = seen::site(&url);
    let (effect, summary) = match (i.method, sends(&ctx, &i, &url)) {
        (Method::Get, None) => (None, format!("Fetch from {host}{}", url.path())),
        (Method::Get, Some(why)) => {
            (Some(Effect::Send), format!("Open {url}, which can tell {host} something: {why}{}", along(&i)))
        }
        (m, _) => {
            let m = json!(m);
            (
                Some(Effect::Send),
                format!("Send data to {url} ({}){}", m.as_str().unwrap_or_default(), along(&i)),
            )
        }
    };
    Facts {
        effect,
        // A rule about a site holds for every host of it.
        recipients: if site == host { vec![] } else { vec![site] },
        recipient: Some(host),
        summary: Some(summary),
        ..Default::default()
    }
}
/// What goes with it, in words.
fn along(i: &WebCall) -> String {
    let mut out = String::new();
    let mut add = |what: &str, text: String| {
        if !text.is_empty() {
            out.push_str(&format!(". {what}: {text}"));
        }
    };
    add("Headers", crate::expr::listed(&i.headers));
    add("Saved secrets", crate::expr::listed(&i.secrets));
    add("Content", crate::expr::text(&i.body));
    out
}

/// Why a GET would tell the other side something, if it would.
pub fn sends(ctx: &Ctx, i: &WebCall, url: &Url) -> Option<&'static str> {
    if hands::is_owner(&ctx.actor) || matches!(ctx.actor, Actor::System { .. }) || written_out(ctx, i) {
        return None;
    }
    let plain = |(name, v): (&String, &Value)| {
        v.is_null()
            || name.trim().eq_ignore_ascii_case("accept")
                && v.as_str().is_some_and(|v| PLAIN_KINDS.contains(&v.trim()))
    };
    if !i.body.is_null() || !i.headers.iter().all(plain) {
        return Some("it has content or headers of its own");
    }
    let Ok(ws) = ctx.workspace() else { return Some("it could not be checked") };
    match ctx.read(|c| seen::judge(c, ws, url, ctx.k.now())) {
        Ok(Verdict::Seen | Verdict::Plain) => None,
        Ok(Verdict::Carries { why, .. }) => Some(why),
        Err(_) => Some("it could not be checked"),
    }
}

/// Whether this is, word for word, what stands in the version that runs, with nothing filled in,
/// and nobody but the owner wrote that version.
fn written_out(ctx: &Ctx, i: &WebCall) -> bool {
    let (Some(run), Some(step)) = (ctx.actor.run_id(), ctx.actor.step()) else { return false };
    let found = ctx.read(|c| {
        if let Some(id) = run.strip_prefix("check:") {
            let r = crate::routines::get_row(c, id)?;
            let check = r.body.check.filter(|_| owners(&r.hands));
            return Ok(check.map(|c| Value::Object(c.input)));
        }
        let r = store::run(c, run)?;
        let theirs = match (&r.workflow_id, r.version) {
            (Some(id), Some(v)) => {
                owners(&crate::library::hands_of(c, id, v)?) && crate::library::hash_of(c, id, v)? == r.hash
            }
            _ => owners(&r.hands),
        };
        let plan = store::plan(c, &r.hash)?;
        let at = plan.find(step.split('@').next().unwrap_or_default()).filter(|_| theirs);
        Ok(at.and_then(|i| written(plan.node(i))))
    });
    let Ok(Some(written)) = found else { return false };
    let same = |w: &WebCall| {
        (w.method, &w.url, &w.query, &w.headers, &w.secrets, &w.body)
            == (i.method, &i.url, &i.query, &i.headers, &i.secrets, &i.body)
    };
    !filled(&written) && serde_json::from_value::<WebCall>(written).is_ok_and(|w| same(&w))
}
/// The call as it stands in a step's settings.
fn written(n: &Node) -> Option<Value> {
    match n.kind {
        Kind::Http => Some(Value::Object(n.config.clone())),
        k if k.is_tool() && n.config.get("tool")?.as_str()?.trim() == "workflows.http" => {
            n.config.get("input").cloned()
        }
        _ => None,
    }
}
/// Whether some of it is filled in when it runs.
fn filled(v: &Value) -> bool {
    match v {
        Value::String(s) => crate::expr::is_template(s),
        Value::Array(a) => a.iter().any(filled),
        Value::Object(o) => o.iter().any(|(k, v)| crate::expr::is_template(k) || filled(v)),
        _ => false,
    }
}
/// The same for a step that has not run yet.
pub fn fills(config: &Map<String, Value>) -> bool {
    config.iter().any(|(_, v)| filled(v))
}

/// After a call: the owner's own addresses and those in the answer are now seen. New ones that were
/// opened count toward their site's day.
pub fn after(ctx: &Ctx, url: &Url, answer: &Value) {
    let Ok(ws) = ctx.workspace() else { return };
    let (ws, now) = (ws.to_string(), ctx.k.now());
    let r = ctx.write(|tx| {
        if hands::is_owner(&ctx.actor) {
            seen::remember(tx, &ws, [url.as_str()], now)?;
        } else if seen::judge(tx, &ws, url, now)? != Verdict::Seen {
            seen::opened(tx, &ws, url, now)?;
        }
        seen::remember_json(tx, &ws, answer, now)
    });
    if let Err(e) = r {
        tracing::debug!(error = ?e, "could not note which addresses were seen");
    }
}
/// The owner wrote this address, or agreed to it.
pub fn agreed(ctx: &Ctx, input: &Value) {
    let url = serde_json::from_value::<WebCall>(input.clone()).ok().and_then(|i| address(&i).ok());
    if let (Some(url), Ok(ws)) = (url, ctx.workspace()) {
        let now = ctx.k.now();
        let _ = ctx.write(|tx| seen::remember(tx, ws, [url.as_str()], now));
    }
}
