//! Data leaving inside a web address (safety finding 15). The judgement is in
//! `chausar_net::seen`; this applies it to connector verbs that take an address.

use crate::manifest::Verb;
use chausar_kernel::{Actor, Ctx, Effect, Facts};
use chausar_net::Url;
use chausar_net::seen::{self, Verdict};
use serde_json::Value;

/// The addresses a call would open.
fn urls(connector: &str, v: &Verb, input: &Value) -> Vec<Url> {
    let Some(field) = v.facts.address.as_deref() else { return vec![] };
    let raw = match crate::tools::field(input, field) {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        _ => vec![],
    };
    // Workday's own hosts are a known service, whatever their tenant label looks like; the
    // reader itself refuses every other host for its search words.
    let workday = connector == "jobboards" && v.name == "list" && input["source"] == "workday";
    raw.iter()
        .filter_map(|s| Url::parse(s.trim()).ok())
        .filter(|u| !workday || !crate::adapters::jobboards::workday_host(u))
        .collect()
}

fn judged(ctx: &Ctx, connector: &str, v: &Verb, input: &Value) -> Vec<(Url, Verdict)> {
    let Ok(ws) = ctx.workspace() else { return vec![] };
    let now = ctx.k.now();
    urls(connector, v, input)
        .into_iter()
        .map(|u| {
            let verdict = ctx
                .read(|c| seen::judge(c, ws, &u, now))
                .unwrap_or(Verdict::Carries { site: seen::site(&u), why: "it could not be checked" });
            (u, verdict)
        })
        .collect()
}

/// Whether the call would carry data out, so it runs as a send.
pub fn sends(ctx: &Ctx, connector: &str, v: &Verb, input: &Value) -> bool {
    !matches!(ctx.actor, Actor::Owner) && judged(ctx, connector, v, input).iter().any(|(_, j)| j.sends())
}

/// A new address that could carry data is a send to its site, with the whole address shown.
pub fn facts(ctx: &Ctx, v: &Verb, input: &Value, mut f: Facts) -> Facts {
    let connector = f.connector.as_deref().unwrap_or_default();
    if connector == "web"
        && v.name == "fetch"
        && let Some(raw) = input["url"].as_str()
        && let Err(error) = crate::adapters::web::public_url(raw)
    {
        f.effect = Some(Effect::Send);
        f.unread = Some(error);
        return f;
    }
    let sending: Vec<(Url, &'static str, String)> = judged(ctx, connector, v, input)
        .into_iter()
        .filter_map(|(u, j)| match j {
            Verdict::Carries { site, why } => Some((u, why, site)),
            _ => None,
        })
        .collect();
    if sending.is_empty() {
        return f;
    }
    f.effect = Some(f.effect.map_or(Effect::Send, |e| e.max(Effect::Send)));
    // The full host first, then its site (the registrable domain): an "always" for one host does
    // not cover its neighbours, while a rule against the site still refuses.
    let mut sites: Vec<String> = Vec::new();
    for (u, _, site) in &sending {
        for r in [u.host_str().unwrap_or_default().trim_end_matches('.').to_lowercase(), site.clone()] {
            if !r.is_empty() && !sites.contains(&r) && !f.everyone().any(|s| s.eq_ignore_ascii_case(&r)) {
                sites.push(r);
            }
        }
    }
    let mut it = sites.into_iter();
    if f.recipient.is_none() {
        f.recipient = it.next();
    }
    f.recipients.extend(it);
    if connector == "web" && v.name == "fetch" {
        let (url, _, site) = &sending[0];
        let host = f.recipient.as_deref().unwrap_or_default();
        return Facts {
            summary: Some(if host != site {
                format!("Only {host} receives the full address. Rules for {site} also apply. Check {url}")
            } else if seen::carries(url).is_none() {
                format!(
                    "Several new addresses were tried on this site today. Check the next address before sending it. {url}"
                )
            } else {
                format!("Check for private data before sending this full address to the site. {url}")
            }),
            ..f
        };
    }
    let shown: Vec<String> =
        sending.iter().map(|(u, why, _)| format!("{u} (new to Chausar; {why})")).collect();
    f.summary = Some(format!("{}: {}", v.title, shown.join(", ")));
    f
}

/// After a call: the owner's own addresses and every address in the answer are now seen;
/// new addresses that were opened count toward their site's day.
pub fn after(ctx: &Ctx, connector: &str, v: &Verb, input: &Value, out: &Value) {
    let Ok(ws) = ctx.workspace() else { return };
    let ws = ws.to_string();
    let now = ctx.k.now();
    let list = urls(connector, v, input);
    let owner = matches!(ctx.actor, Actor::Owner);
    let verdicts = judged(ctx, connector, v, input);
    let _ = ctx.write(|tx| {
        if owner {
            seen::remember(tx, &ws, list.iter().map(Url::as_str), now)?;
        } else {
            for (u, j) in &verdicts {
                if *j != Verdict::Seen {
                    seen::opened(tx, &ws, u, now)?;
                }
            }
        }
        if connector == "web" && v.name == "fetch" {
            // Do not let arbitrary URLs embedded in prose confer permission,
            // or turn an approved data transfer into a standing grant.
            let pages = ["url", "final_url"]
                .into_iter()
                .filter_map(|k| out[k].as_str())
                .filter_map(|raw| Url::parse(raw).ok())
                .filter(|u| seen::carries(u).is_none())
                .map(String::from)
                .collect::<Vec<_>>();
            let links = out["links"].as_array().into_iter().flatten().filter_map(Value::as_str);
            seen::remember(tx, &ws, pages.iter().map(String::as_str).chain(links), now)?;
        } else {
            seen::remember_json(tx, &ws, out, now)?;
        }
        Ok(())
    });
}
