//! Owner administration for isolated browser profiles and their exact-site assignments.
use super::window::{Window, profile_dir};
use super::{Assignment, GrantId, Sessions, active, conversations, exact, grant, host, profile_name, stale};
use chausar_kernel::{Ctx, DONE, Effect, Empty, Error, NewEvent, Op, Result, Setup, new_id};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "SupervisedBrowserProfile")]
struct Profile {
    id: String,
    name: String,
    open: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SupervisedProfileName")]
struct Name {
    name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SupervisedProfileId")]
struct ProfileId {
    profile: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SupervisedSiteAssign")]
struct Assign {
    profile: String,
    origin: String,
    agent: String,
}

fn changed(tx: &chausar_kernel::Tx, ws: &str, id: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "browser_profiles", "supervised_changed", id, json!({})))?;
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("browser.supervised_profiles", "List supervised browser profiles").owner_only().ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = host(&c)?;
            let state = c.k.ext::<Sessions>().ok_or_else(stale)?;
            let windows = state.windows.lock().await;
            c.read(|db| {
                let mut q = db.prepare(
                    "SELECT id,name FROM browser_supervised_profiles WHERE workspace_id=? ORDER BY name,id",
                )?;
                Ok(q.query_map([ws], |r| {
                    let id: String = r.get(0)?;
                    let open = windows.get(&id).is_some_and(|w| !w.closed());
                    Ok(Profile { id, name: r.get(1)?, open })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?)
            })
        },
    );
    o.add(
        Op::write("browser.supervised_create", "Make a supervised browser profile").owner_only().ui_only(),
        |c: Ctx, i: Name| async move {
            let ws = host(&c)?;
            let name = i.name.trim();
            if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
                return Err(Error::invalid("Give the supervised profile a short name."));
            }
            let id = new_id("supervised");
            c.write(|tx| {
                active(&c, tx)?;
                tx.execute(
                    "INSERT INTO browser_supervised_profiles VALUES(?,?,?,?)",
                    params![id, ws, name, tx.now],
                )?;
                changed(tx, ws, &id)?;
                Ok(Profile { id, name: name.into(), open: false })
            })
        },
    );
    o.add(Op::read("browser.supervised_assignments", "List supervised site assignments").owner_only().ui_only(),
        |c: Ctx, i: ProfileId| async move {
            let ws = host(&c)?;
            c.read(|db| {
                profile_name(db, ws, &i.profile)?;
                let mut q = db.prepare("SELECT id,origin,agent_id FROM browser_supervised_assignments WHERE workspace_id=? AND profile_id=? ORDER BY origin,agent_id")?;
                Ok(q.query_map(params![ws,i.profile], |r| {
                    Ok(Assignment { id: r.get(0)?, origin: r.get(1)?, agent_id: r.get(2)? })
                })?.collect::<rusqlite::Result<Vec<_>>>()?)
            })
        });
    o.add(Op::new(Effect::Admin, "browser.supervised_assign", "Assign an exact site to an agent").owner_only().ui_only(),
        |c: Ctx, i: Assign| async move {
            let ws = host(&c)?;
            let origin = exact(&i.origin)?;
            let chat = conversations(&c)?;
            c.write(|tx| {
                active(&c, tx)?;
                profile_name(tx, ws, &i.profile)?;
                (chat.agent)(tx, ws, &i.agent)?;
                let id = new_id("assignment");
                tx.execute("INSERT INTO browser_supervised_assignments VALUES(?,?,?,?,?) ON CONFLICT(profile_id,origin,agent_id) DO NOTHING",
                    params![id,ws,i.profile,origin,i.agent])?;
                let id = tx.query_row("SELECT id FROM browser_supervised_assignments WHERE workspace_id=? AND profile_id=? AND origin=? AND agent_id=?",
                    params![ws,i.profile,origin,i.agent], |r| r.get(0))?;
                changed(tx, ws, &i.profile)?;
                Ok(Assignment { id, origin, agent_id: i.agent })
            })
        });
    o.add(Op::new(Effect::Admin, "browser.supervised_revoke", "Revoke a supervised site assignment").owner_only().ui_only(),
        |c: Ctx, i: GrantId| async move {
            let ws = host(&c)?;
            c.write(|tx| {
                grant(tx, ws, &i.profile, &i.assignment)?;
                tx.execute("DELETE FROM browser_supervised_assignments WHERE workspace_id=? AND profile_id=? AND id=?",
                    params![ws,i.profile,i.assignment])?;
                changed(tx, ws, &i.profile)?;
                Ok(())
            })?;
            if let Some(state) = c.k.ext::<Sessions>() {
                state.reviews().retain(|_, r| r.grant.id != i.assignment);
            }
            Ok(DONE)
        });
    o.add(
        Op::new(Effect::Act, "browser.supervised_open", "Open a managed browser window for the owner")
            .owner_only()
            .ui_only()
            .timeout(45),
        |c: Ctx, i: GrantId| async move {
            let ws = host(&c)?;
            let a = c.read(|db| grant(db, ws, &i.profile, &i.assignment))?;
            let state = c.k.ext::<Sessions>().ok_or_else(stale)?;
            let mut windows = state.windows.lock().await;
            if windows.get(&i.profile).is_some_and(|w| !w.closed()) {
                return Err(Error::conflict(
                    "Close this profile’s open browser window before opening another site.",
                ));
            }
            let window = Window::open(&c.k, ws, &i.profile, &a.origin).await?;
            c.write(|tx| {
                active(&c, tx)?;
                if grant(tx, ws, &i.profile, &i.assignment)? != a {
                    return Err(stale());
                }
                changed(tx, ws, &i.profile)
            })?;
            windows.insert(i.profile, window);
            Ok(DONE)
        },
    );
    o.add(
        Op::write("browser.supervised_close", "Close a supervised browser window").owner_only().ui_only(),
        |c: Ctx, i: ProfileId| async move {
            let ws = host(&c)?;
            c.read(|db| profile_name(db, ws, &i.profile))?;
            stop(&c, ws, &i.profile, false).await?;
            Ok(DONE)
        },
    );
    o.add(
        Op::new(
            Effect::Delete,
            "browser.supervised_forget",
            "Forget a supervised browser profile and its sign-ins",
        )
        .owner_only()
        .ui_only(),
        |c: Ctx, i: ProfileId| async move {
            let ws = host(&c)?;
            stop(&c, ws, &i.profile, true).await?;
            Ok(DONE)
        },
    );
}

async fn stop(c: &Ctx, ws: &str, profile: &str, forget: bool) -> Result<()> {
    let state = c.k.ext::<Sessions>().ok_or_else(stale)?;
    let mut windows = state.windows.lock().await;
    c.read(|db| profile_name(db, ws, profile))?;
    state.reviews().retain(|_, review| review.profile != profile);
    if let Some(win) = windows.get(profile) {
        win.stop().await?;
    }
    windows.remove(profile);
    if forget {
        let dir = profile_dir(&c.k, profile)?;
        match std::fs::remove_dir_all(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    c.write(|tx| {
        if forget {
            tx.execute(
                "DELETE FROM browser_supervised_profiles WHERE workspace_id=? AND id=?",
                params![ws, profile],
            )?;
        }
        changed(tx, ws, profile)
    })
}
