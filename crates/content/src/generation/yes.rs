//! What the owner reads before media is generated (docs/design/what-a-yes-covers.md): who makes it
//! and where the request goes, the whole prompt, every file sent along by name, size and sha256,
//! what is made, the price and how it was worked out, and where the result goes.

use super::{GenKind, GenerateInput, base_url, connected, provider, providers, quote};
use crate::assets;
use chausar_kernel::shown::{Shown, size};
use chausar_kernel::{Code, Ctx, Error, Result};
use serde_json::Value;

pub(super) async fn generate(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let mut i: GenerateInput = chausar_kernel::op::parse(v)?;
    let ws = c.workspace()?.to_string();
    if i.provider.is_none() && i.kind != GenKind::Voice {
        let first = providers().into_iter().find(|p| p.kinds.contains(&i.kind) && connected(&c.k, &ws, p));
        let Some(p) = first else {
            return Err(Error::new(
                Code::NotAllowedNow,
                "No connected provider can make this, so nobody was asked.",
            )
            .recovery("Connect one in Settings first."));
        };
        i.provider = Some(p.id.to_string());
    }
    let q = quote(&i)?;
    let p = provider(&q.provider)?;
    let mut out = vec![
        Shown::new("Made by", p.title),
        Shown::new("Model", q.model.clone()),
        match i.kind {
            GenKind::Image => Shown::new("It makes", "Pictures"),
            GenKind::Video => Shown::new("It makes", "A video"),
            GenKind::Voice => Shown::new("It makes", "Speech"),
            GenKind::ThreeD => Shown::new("It makes", "A 3D model"),
        },
        Shown::new("Prompt", i.prompt.clone()),
    ];
    if let Some(n) = i.count.filter(|n| *n > 1) {
        out.push(Shown::new("How many", n.to_string()));
    }
    if let Some(a) = &i.aspect {
        out.push(Shown::new("Shape", a.clone()));
    }
    if i.kind == GenKind::Video {
        let s = i.seconds.unwrap_or(5);
        out.push(Shown::new("Seconds", s.to_string()));
    }
    if let Some(v) = &i.voice {
        out.push(Shown::new("Voice", v.clone()));
    }
    for r in &i.refs {
        let a = c.read(|db| assets::get(db, &ws, r))?;
        out.push(Shown {
            digest: Some(a.sha256.clone()),
            ..Shown::new("Sent along", format!("{}, {}", a.name, size(a.size.max(0) as u64)))
        });
    }
    match p.connector {
        None => out.push(Shown::new("Sent to", "Nowhere: it is made on this computer.")),
        Some(_) => out.push(Shown::new("Sent to", base_url(&c.k, &p)?)),
    }
    match &q.amount {
        Some(m) => out.push(Shown::money("Price", m)),
        None if q.paid => out.push(Shown::new("Price", "Not known before it is made")),
        None => out.push(Shown::new("Price", "Free")),
    }
    if q.paid {
        out.push(Shown::new("How it is priced", q.basis.clone()));
        if matches!(i.kind, GenKind::Image | GenKind::Video) {
            let (run, open) = c.read(|db| super::spend::limits(db, &ws))?;
            if c.actor.run_id().is_some() {
                out.push(Shown::new("Paid pictures and videos per run", run.to_string()));
            }
            out.push(Shown::new(
                "Open paid pictures and videos across this workspace",
                open.map_or_else(|| "No limit set".to_string(), |n| n.to_string()),
            ));
        }
    }
    match &i.name {
        Some(n) => out.push(Shown::new("The result goes to", format!("The library, named \"{n}\""))),
        None => out.push(Shown::new("The result goes to", "The library")),
    }
    out.push(if q.paid && !i.confirm_cost {
        Shown::new("After your yes", "Nothing is sent yet: the price is shown, and sending is asked again.")
    } else if q.paid {
        Shown::new(
            "After your yes",
            "The request is sent once, and the provider charges your account for it.",
        )
    } else {
        Shown::new("After your yes", "It is made once.")
    });
    Ok(out)
}
