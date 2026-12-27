//! What each site is for, as the owner says: work, where agents do things under the usual rules, or
//! money, where they only look and every act that sends anything is a payment question of its own.
//! Until the owner says, a site where somebody may be signed in counts as money.

use crate::gate::{self, Standing, Use};
use crate::hub::Hub;
use crate::model::Tab;
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Ctx, DONE, Effect, Error, Facts, NewEvent, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SitesIn {
    /// Only this profile.
    pub profile: Option<String>,
}

/// One site in one browser profile.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "BrowserSite")]
pub struct Site {
    pub profile_id: String,
    /// The host, or `*` for every site of a profile.
    pub site: String,
    /// Somebody may be signed in there.
    pub account: bool,
    /// What the owner said it is for.
    #[serde(rename = "use")]
    pub r#use: Option<Use>,
    pub standing: Standing,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SiteUseIn {
    pub profile: String,
    /// The host as the tab shows it, such as `mail.example.com`. What is under it counts with it.
    pub site: String,
    /// `work`, `money`, or nothing to take back what was said.
    #[serde(rename = "use")]
    pub r#use: Option<Use>,
}

/// What a tab's site is, on the tab itself.
pub fn on_tab(c: &Ctx, t: &mut Tab) {
    let Ok(ws) = c.workspace() else { return };
    t.site = host(&t.url);
    if !t.site.is_empty()
        && let Ok(g) = Hub::of(&c.k).and_then(|h| h.gate(&c.k, ws, &t.profile_id))
    {
        t.standing = Some(g.standing(&t.url));
    }
}

fn host(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .and_then(|u| u.host_str().map(str::to_lowercase))
        .unwrap_or_default()
}

/// A host as somebody wrote it, or nothing when it is none.
fn asked(site: &str) -> Option<String> {
    let s = site.trim().trim_end_matches('/');
    let h = if s.contains("://") { host(s) } else { host(&format!("https://{s}")) };
    (!h.is_empty()).then_some(h)
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("browser.sites", "What sites are for").describe(
            "Sites in Chausar's browser where somebody may be signed in or the owner said what they are for. On a money site agents only look; what sends anything is asked with browser.pay, each time.",
        ),
        |c: Ctx, i: SitesIn| async move {
            let ws = c.workspace()?.to_string();
            type Row = (String, String, bool, Option<String>, i64);
            let rows: Vec<Row> = c.read(|db| {
                let mut q = db.prepare(
                    "SELECT profile_id, site, account_at IS NOT NULL, use, updated_at FROM browser_sites
                     WHERE workspace_id=?1 AND (?2 IS NULL OR profile_id=?2) AND (account_at IS NOT NULL OR use IS NOT NULL)
                     AND (?3 IS NULL OR profile_id IN (SELECT value FROM json_each(?3)))
                     ORDER BY profile_id, site",
                )?;
                Ok(q.query_map(params![ws, i.profile, crate::profiles::visible_json(&c, db)?], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?
                .collect::<chausar_kernel::rusqlite::Result<_>>()?)
            })?;
            let h = Hub::of(&c.k)?;
            let mut out = Vec::new();
            for (profile_id, site, account, said, updated_at) in rows {
                let standing = match site.as_str() {
                    gate::ALL => Standing::Money,
                    s => h.gate(&c.k, &ws, &profile_id)?.standing(&format!("https://{s}/")),
                };
                let r#use = said.map(|u| if u == "work" { Use::Work } else { Use::Money });
                out.push(Site { profile_id, site, account, r#use, standing, updated_at });
            }
            Ok(out)
        },
    );
    o.add(
        Op::new(Effect::Admin, "browser.site_use", "Say what a site is for")
            .ui_only()
            .describe("Work: agents do things there under the usual rules. Money: they only look, and every act that sends anything is asked about as a payment.")
            .facts(|v| {
                let site = v.get("site").and_then(Value::as_str).unwrap_or("");
                let summary = match v.get("use").and_then(Value::as_str) {
                    Some("work") => format!("Let agents work on {site}"),
                    Some("money") => format!("Let agents only look at {site}"),
                    _ => format!("Forget what {site} is for"),
                };
                Facts { summary: Some(summary), ..Default::default() }
            }),
        |c: Ctx, i: SiteUseIn| async move {
            let ws = c.workspace()?.to_string();
            let site = asked(&i.site).ok_or_else(|| Error::invalid("Give the site, such as mail.example.com."))?;
            let said = i.r#use.map(|u| if u == Use::Work { "work" } else { "money" });
            c.write(|tx| {
                let found: Option<String> = tx
                    .query_row(
                        "SELECT id FROM browser_profiles WHERE id=? AND workspace_id=? AND kind!='system'",
                        params![i.profile, ws],
                        |r| r.get(0),
                    )
                    .optional()?;
                if found.is_none() {
                    return Err(Error::not_found("browser profile", &i.profile));
                }
                tx.execute(
                    "INSERT INTO browser_sites(profile_id,workspace_id,site,use,updated_at) VALUES(?1,?2,?3,?4,?5)
                     ON CONFLICT(profile_id,site) DO UPDATE SET use=?4, updated_at=?5",
                    params![i.profile, ws, site, said, tx.now],
                )?;
                tx.emit(NewEvent::new(&ws, "browser_profiles", "site_use", &i.profile, json!({"site": site, "use": said})))?;
                Ok(())
            })?;
            Hub::of(&c.k)?.gate(&c.k, &ws, &i.profile)?.refresh(&c.k)?;
            Ok(DONE)
        },
    );
}

/// From here on somebody may be signed in anywhere in this profile.
pub fn everywhere(tx: &chausar_kernel::Tx, ws: &str, profile: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO browser_sites(profile_id,workspace_id,site,account_at,updated_at) VALUES(?1,?2,?3,?4,?4)
         ON CONFLICT(profile_id,site) DO UPDATE SET account_at=coalesce(account_at,?4)",
        params![profile, ws, gate::ALL, tx.now],
    )?;
    Ok(())
}
