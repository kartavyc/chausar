//! Devices and pairing. A phone, a browser or another computer joins with a one-time code (typed,
//! or read from a QR code) that expires in minutes and works once. It receives a device token;
//! only its SHA-256 is stored. Revoking a device refuses the token at once and closes its live
//! sockets. People other than the owner get a role (`member` or `viewer`), which `Ctx::call`
//! enforces for every operation, and the workspaces they may see (`teammates`).

mod agent_access;
mod audience;
mod chat_colours;
pub(crate) mod chrome;
pub(crate) mod connections;
mod custom_roles;
mod direct;
pub(crate) mod history;
mod integration_policy;
pub(crate) mod invites;
pub(crate) mod key_requests;
pub(crate) mod model_keys;
mod owner_access;
pub(crate) use agent_access::MIGRATION as AGENT_ACCESS;
pub use audience::{check_upload, team_access};
pub use chat_colours::own_reader as workspace_reader;
mod leave_server;
pub mod page_reader;
pub(crate) mod scim;
mod sign_out;
pub(crate) mod task_people;
pub(crate) mod team_access;
mod team_admin;
mod team_removal;
pub(crate) mod teams;

use crate::guard::RateLimit;
use crate::{Admitted, ApiError, App, Gate};
use axum::Json;
use axum::extract::{ConnectInfo, State};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, DONE, Done, Effect, Empty, Error, Kernel, Op, Result, Role, Setup, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

pub const MINUTE: i64 = 60_000;
/// Codes avoid letters that read alike (0/O, 1/I/L, U).
const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTVWXYZ";

pub fn hash(s: &str) -> String {
    hex::encode(Sha256::digest(s.trim().as_bytes()))
}
fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("system random source");
    b
}
/// Eight characters, about 39 bits; useful only for minutes and behind a rate limit.
fn new_code() -> String {
    let b = random_bytes::<8>();
    let s: String = b.iter().map(|x| ALPHABET[*x as usize % ALPHABET.len()] as char).collect();
    format!("{}-{}", &s[..4], &s[4..])
}
fn normalise_code(s: &str) -> String {
    let c: String = s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase();
    if c.len() == 8 { format!("{}-{}", &c[..4], &c[4..]) } else { c }
}
fn new_token() -> String {
    use base64::Engine;
    format!("cd_{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes::<32>()))
}

#[derive(Default)]
struct Connections {
    open: Vec<(u64, CancellationToken)>,
    disconnected_at: Option<i64>,
}

/// Live connections per device, so a revoke can close them. Keep just the last
/// observed disconnect in memory. A server restart cannot date a lost socket.
#[derive(Default)]
pub struct Sessions {
    live: Mutex<HashMap<String, Connections>>,
    next: std::sync::atomic::AtomicU64,
}
impl Sessions {
    pub fn open(&self, device: &str) -> (u64, CancellationToken) {
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let t = CancellationToken::new();
        let mut live = self.live.lock().unwrap_or_else(|p| p.into_inner());
        let connections = live.entry(device.into()).or_default();
        connections.disconnected_at = None;
        connections.open.push((id, t.clone()));
        (id, t)
    }
    pub fn close(&self, device: &str, id: u64) {
        self.close_at(device, id, None);
    }
    pub(crate) fn close_at(&self, device: &str, id: u64, at: Option<i64>) {
        let mut live = self.live.lock().unwrap_or_else(|p| p.into_inner());
        let Some(connections) = live.get_mut(device) else { return };
        let Some(index) = connections.open.iter().position(|(i, _)| *i == id) else { return };
        connections.open.swap_remove(index);
        if connections.open.is_empty() {
            if at.is_some() {
                connections.disconnected_at = at;
            } else {
                live.remove(device);
            }
        }
    }
    pub fn presence(&self, device: &str) -> (usize, Option<i64>) {
        self.live
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(device)
            .map_or((0, None), |c| (c.open.len(), c.disconnected_at))
    }
    /// Close every socket of this device now. Returns how many were open.
    pub fn drop_device(&self, device: &str) -> usize {
        let v = self.live.lock().unwrap_or_else(|p| p.into_inner()).remove(device).unwrap_or_default().open;
        for (_, t) in &v {
            t.cancel();
        }
        v.len()
    }
    pub fn count(&self, device: &str) -> usize {
        self.presence(device).0
    }
}

/// How this engine is reached, filled in by `serve` once it is listening; used to build pairing
/// links.
#[derive(Default)]
pub struct Reach {
    pub url: RwLock<Option<String>>,
    pub(crate) hosts: RwLock<Vec<String>>,
    pub(crate) client_endpoints: RwLock<model_keys::ClientEndpoints>,
}

/// Admits the owner token and paired, unrevoked devices.
pub struct DeviceGate {
    pub owner: String,
}
impl Gate for DeviceGate {
    fn admit_panel(&self, k: &Kernel, token: &str) -> Option<Admitted> {
        self.device(k, token, true)
    }

    fn admit(&self, k: &Kernel, token: &str) -> Option<Admitted> {
        if model_keys::scoped_token(token) {
            return None;
        }
        if Sha256::digest(token.as_bytes()) == Sha256::digest(self.owner.as_bytes()) {
            return Some(Admitted { actor: Actor::Owner, device: None });
        }
        if token.starts_with("cm_") {
            return crate::account::parity::admit_machine_token(k, token);
        }
        self.device(k, token, false)
    }
}

impl DeviceGate {
    fn device(&self, k: &Kernel, token: &str, panel: bool) -> Option<Admitted> {
        if !token.starts_with("cd_") {
            return None;
        }
        let h = hash(token);
        let row: Option<(String, String, Option<i64>)> = k
            .db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT id, role, last_seen_at FROM devices
                     WHERE token_hash=? AND revoked_at IS NULL AND (platform IS ?) = ?
                     AND (scim_user IS NULL OR (role='member' AND EXISTS (
                       SELECT 1 FROM scim_users u JOIN scim_directories d ON d.id=u.directory
                       WHERE u.id=devices.scim_user AND u.state='active' AND devices.workspaces=json_array(d.room))))",
                    params![h, chrome::PLATFORM, panel],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?)
            })
            .ok()
            .flatten();
        let (id, role, seen) = row?;
        if panel && role != "member" {
            return None;
        }
        let now = k.now();
        if seen.is_none_or(|s| now - s > MINUTE) {
            let _ = k.db().write(|tx| {
                Ok(tx.execute("UPDATE devices SET last_seen_at=? WHERE id=?", params![now, id])?)
            });
        }
        let role: Role = serde_json::from_value(Value::String(role)).ok()?;
        let actor =
            if role == Role::Owner { Actor::Owner } else { Actor::Person { device_id: id.clone(), role } };
        Some(Admitted { actor, device: Some(id) })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Device {
    /// Matches owner history for this exact pairing, including earlier names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_ref: Option<String>,
    pub id: String,
    /// Identifies the invitation that was redeemed. Never a code, key or credential.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing_id: Option<String>,
    /// Only the directory can provision access. This device cannot change scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory_managed: Option<bool>,
    /// A saved team's personal room explicitly confirmed for this device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_room: Option<String>,
    pub name: String,
    pub role: Role,
    pub platform: Option<String>,
    pub created_at: i64,
    pub last_seen_at: Option<i64>,
    pub revoked_at: Option<i64>,
    /// Sockets open right now.
    pub live: usize,
    /// The workspaces it may see; absent when it sees every one (always so for the owner role).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspaces: Option<Vec<String>>,
    /// Paired before workspaces could be chosen: it sees every one until the owner chooses.
    pub before_choosing: bool,
    /// The device's own agent limits by workspace, applied together with any custom role.
    /// A workspace omitted here has no separate device limit. Always empty for the owner role.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agents: BTreeMap<String, BTreeMap<String, AgentLevel>>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct PairStart {
    /// What to call the device once it joins; it may suggest its own.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default = "member")]
    pub role: Role,
    /// How long the code works: 1 to 15 minutes, 5 by default.
    #[serde(default)]
    pub minutes: Option<i64>,
    /// The workspaces the person may see. Without them (and without `every`), the one the owner is in.
    #[serde(default)]
    pub workspaces: Vec<String>,
    /// Every workspace, also those made later.
    #[serde(default)]
    pub every: bool,
    /// For a saved team, enforce that person's two workspaces and refuse overlapping invitations.
    #[serde(default)]
    pub team_id: Option<String>,
    /// A confirmed member device, only when adding another device for that member.
    #[serde(default)]
    pub additional_device_for: Option<String>,
    /// Only for a Chrome panel code. The revision shown on the local host.
    #[serde(default)]
    pub chrome_grant: Option<String>,
    /// The address used by the owner, for links behind an approved HTTPS host.
    #[serde(default)]
    pub origin: Option<String>,
}
fn member() -> Role {
    Role::Member
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Pairing {
    pub id: String,
    /// Shown to the owner once; type it on the device or scan the QR code.
    pub code: String,
    pub role: Role,
    /// The workspaces the device will see; absent for every one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspaces: Option<Vec<String>>,
    pub expires_at: i64,
    /// Opens the pairing page with the code filled in.
    pub url: Option<String>,
    /// The `url` as an SVG QR code.
    pub qr_svg: Option<String>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Rename {
    pub id: String,
    pub name: String,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct SetRole {
    pub id: String,
    pub role: Role,
    /// Which workspaces it sees from now on. Needed when a device that sees every workspace as the
    /// owner's, or as paired before anyone could choose, becomes a member or a viewer.
    #[serde(default)]
    pub workspaces: Option<Vec<String>>,
    /// Every workspace, also those made later.
    #[serde(default)]
    pub every: bool,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Revoke {
    pub id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Revoked {
    pub ok: bool,
    /// Sockets that were closed.
    pub closed: usize,
}

/// Public attribution only. Never expose another person's access list or login information.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WorkspacePerson {
    /// Another currently linked device of the caller in this workspace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linked: Option<bool>,
    pub device_id: String,
    pub name: String,
    pub role: Role,
}
fn load(r: &chausar_kernel::rusqlite::Row) -> chausar_kernel::rusqlite::Result<Device> {
    let role: String = r.get("role")?;
    let seen = crate::teammates::seen(r.get::<_, Option<String>>("workspaces")?.as_deref());
    let owner = role == "owner";
    Ok(Device {
        history_ref: None,
        pairing_id: None,
        directory_managed: r.get::<_, Option<String>>("scim_user")?.map(|_| true),
        team_room: r.get("team_room")?,
        id: r.get("id")?,
        name: r.get("name")?,
        role: serde_json::from_value(Value::String(role)).unwrap_or(Role::Viewer),
        platform: r.get("platform")?,
        created_at: r.get("created_at")?,
        last_seen_at: r.get("last_seen_at")?,
        revoked_at: r.get("revoked_at")?,
        live: 0,
        workspaces: if owner { None } else { seen.workspaces },
        before_choosing: !owner && seen.before_choosing,
        agents: match r.get::<_, Option<String>>("agent_access")? {
            Some(raw) if !owner => agent_access::shown(&raw),
            _ => BTreeMap::new(),
        },
    })
}
fn role_str(r: Role) -> String {
    serde_json::to_value(r).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}
fn owner_only(c: &Ctx) -> Result<()> {
    match c.actor {
        Actor::Owner | Actor::System { .. } => Ok(()),
        _ => Err(Error::new(Code::Denied, "Only the owner can manage devices.")),
    }
}

pub fn qr_svg(text: &str) -> Option<String> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    Some(code.render::<qrcode::render::svg::Color>().min_dimensions(240, 240).quiet_zone(true).build())
}

fn workspace_people(
    db: &chausar_kernel::rusqlite::Connection,
    ws: &str,
    actor: &Actor,
) -> Result<Vec<WorkspacePerson>> {
    let linked = match actor {
        Actor::Person { device_id, role: Role::Member } => {
            let mut same = task_people::reader(db, ws, device_id)?.devices;
            same.retain(|id| id != device_id);
            same
        }
        _ => vec![],
    };
    let mut q = db.prepare("SELECT * FROM devices WHERE revoked_at IS NULL ORDER BY name,id")?;
    let rows = q.query_map([], load)?.collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter(|d| {
            d.role != Role::Owner && d.workspaces.as_ref().is_none_or(|ids| ids.iter().any(|id| id == ws))
        })
        .map(|d| WorkspacePerson {
            linked: linked.contains(&d.id).then_some(true),
            device_id: d.id,
            name: d.name,
            role: d.role,
        })
        .collect::<Vec<_>>())
}

pub fn register(s: &mut Setup, sessions: Arc<Sessions>, reach: Arc<Reach>) {
    s.provide(Arc::new(chausar_kernel::kernel::OwnerDevices(|db, id| {
        // The continuous grant changes on promotion, even if a device was
        // downgraded and restored between two calls. A rename needs a new review.
        Ok(db
            .query_row(
                "SELECT name,task_keys FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL",
                [id],
                |row| {
                    let name: String = row.get(0)?;
                    let keys: String = row.get(1)?;
                    let grant = hash(&format!("view\0{id}\0{keys}\0{name}"));
                    Ok(chausar_kernel::kernel::OwnerDevice { name, grant })
                },
            )
            .optional()?)
    })));
    s.member_write(crate::teammates::member_can_write);
    agent_access::register(s, sessions.clone());
    custom_roles::register(s, sessions.clone());
    history::register(s);
    team_admin::register(s, sessions.clone());
    scim::register(s, sessions.clone());
    chrome::register(s, sessions.clone());
    leave_server::register(s, sessions.clone());
    sign_out::register(s, sessions.clone());
    model_keys::register(s, sessions.clone(), reach.clone());
    crate::client_requests::register(s);
    teams::register(s);
    integration_policy::register(s);
    team_access::register(s);
    team_removal::register(s, sessions.clone());
    owner_access::register(s, sessions.clone());
    audience::register(s);
    chat_colours::register(s);
    direct::register(s);
    s.provide(Arc::new(chausar_kernel::kernel::ChatReaders(task_people::reader)));
    s.provide(Arc::new(chausar_kernel::kernel::TaskPeople(task_people::list)));
    let o = &mut s.ops;
    o.add(
        Op::read("people.list", "List people in this workspace").ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| workspace_people(db, &ws, &c.actor))
        },
    );
    let r2 = reach.clone();
    o.add(
        Op::new(Effect::Admin, "devices.pair_start", "Pair a new device")
            .describe("Make a one-time code and QR code that lets a phone, browser or computer join this Chausar.")
            .ui_only(),
        move |c: Ctx, i: PairStart| {
            let reach = r2.clone();
            async move {
                owner_only(&c)?;
                let minutes = i.minutes.unwrap_or(5).clamp(1, 15);
                let code = new_code();
                let id = new_id("pair");
                let expires_at = c.k.now() + minutes * MINUTE;
                let choice = match (i.every, i.workspaces.is_empty()) {
                    (false, true) => crate::teammates::default_choice(&c)?,
                    _ => crate::teammates::Choice { workspaces: i.workspaces.clone(), every: i.every },
                };
                let seen = c.write(|tx| {
                    chrome::check_code(&c, tx, &i)?;
                    let room = i.team_id.as_deref().map(|id|teams::check_invite(tx, id, &i)).transpose()?;
                    if room.is_none() && i.additional_device_for.is_some() {
                        return Err(Error::invalid("Choose a member of this team."));
                    }
                    let seen = crate::teammates::stored(tx, i.role, &choice)?;
                    if i.role!=Role::Owner {team_access::protect(tx,&seen,room.as_deref())?;}
                    tx.execute(
                        "INSERT INTO pairings(id,code_hash,name,role,expires_at,created_at,workspaces,team_room,team_source,chrome_grant) VALUES(?,?,?,?,?,?,?,?,?,?)",
                        params![id, hash(&code), i.name, role_str(i.role), expires_at, tx.now, seen,room,i.additional_device_for,i.chrome_grant],
                    )?;
                    teams::changed(tx, "invited", &id)?;
                    Ok(seen)
                })?;
                let workspaces = crate::teammates::seen(Some(&seen)).workspaces;
                let url = if i.chrome_grant.is_some() {
                    None
                } else {
                    reach.pairing_origin(i.origin.as_deref()).map(|u| format!("{u}/pair#code={code}"))
                };
                let qr_svg = url.as_deref().and_then(qr_svg);
                Ok(Pairing { id, code, role: i.role, workspaces, expires_at, url, qr_svg })
            }
        },
    );
    o.add(
        Op::new(Effect::Admin, "devices.pair_cancel", "Cancel a pairing code").ui_only(),
        |c: Ctx, i: Revoke| async move {
            owner_only(&c)?;
            c.write(|tx| {
                if tx.execute(
                    "UPDATE pairings SET expires_at=? WHERE id=? AND used_at IS NULL AND expires_at>?",
                    params![tx.now, i.id, tx.now],
                )? > 0
                {
                    teams::changed(tx, "cancelled", &i.id)?;
                } else if tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM pairings p JOIN devices d ON d.id=p.device_id
                     WHERE p.id=? AND p.used_at IS NOT NULL AND d.revoked_at IS NULL)",
                    [&i.id],
                    |r| r.get::<_, bool>(0),
                )? {
                    return Err(Error::conflict("A device already joined with this code.")
                        .recovery("Check Phones and computers and remove the device if needed."));
                }
                Ok(())
            })?;
            Ok::<Done, Error>(DONE)
        },
    );
    let s2 = sessions.clone();
    o.add(Op::read("devices.list", "List paired devices").ui_only(), move |c: Ctx, _: Empty| {
        let sessions = s2.clone();
        async move {
            owner_only(&c)?;
            let mut list = c.read(|db| {
                let mut q = db.prepare(
                    "SELECT d.*, p.id AS pairing_id FROM devices AS d
                     LEFT JOIN pairings AS p ON p.device_id=d.id AND p.used_at IS NOT NULL
                     ORDER BY d.revoked_at IS NOT NULL, d.created_at DESC, d.id",
                )?;
                Ok(q.query_map([], |r| Ok(Device { pairing_id: r.get("pairing_id")?, ..load(r)? }))?
                    .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?)
            })?;
            for d in &mut list {
                d.live = sessions.count(&d.id);
                d.history_ref = Some(history::reference(&d.id));
            }
            Ok(list)
        }
    });
    let rename_sessions = sessions.clone();
    o.add(Op::new(Effect::Admin, "devices.rename", "Rename a device").ui_only(), move |c: Ctx, i: Rename| {
        let sessions = rename_sessions.clone();
        async move {
            owner_only(&c)?;
            let name = i.name.trim();
            if name.is_empty() || name.len() > 80 {
                return Err(Error::invalid("Give the device a name of up to 80 characters."));
            }
            let ended = c.write(|tx| {
                let old: String = tx
                    .query_row("SELECT name FROM devices WHERE id=?", [&i.id], |r| r.get(0))
                    .optional()?
                    .ok_or_else(|| Error::not_found("device", &i.id))?;
                if old == name {
                    return Ok(false);
                }
                let ended = team_admin::end(tx, &i.id)?;
                tx.execute("UPDATE devices SET name=? WHERE id=?", params![name, i.id])?;
                Ok(ended)
            })?;
            if ended {
                sessions.drop_device(&i.id);
            }
            Ok(DONE)
        }
    });
    let s3 = sessions.clone();
    o.add(
        Op::new(Effect::Admin, "devices.set_role", "Change what a device may do").ui_only(),
        move |c: Ctx, i: SetRole| {
            let sessions = s3.clone();
            async move {
                owner_only(&c)?;
                let choice = (i.every || i.workspaces.is_some()).then(|| crate::teammates::Choice {
                    workspaces: i.workspaces.clone().unwrap_or_default(),
                    every: i.every,
                });
                let n = c.write(|tx| {
                    scim::require_unmanaged(tx, &i.id)?;
                    let prior = history::current(tx, &i.id)?;
                    if let Some(w) = crate::teammates::on_role_change(tx, &i.id, i.role, choice.as_ref())? {
                        team_access::change(tx, &i.id, i.role, &w)?;
                        tx.execute("UPDATE devices SET workspaces=? WHERE id=?", params![w, i.id])?;
                    }
                    let n = tx.execute(
                        "UPDATE devices SET role=? WHERE id=? AND revoked_at IS NULL",
                        params![role_str(i.role), i.id],
                    )?;
                    if n > 0 {
                        tx.emit(chausar_kernel::NewEvent {
                            workspace_id: None,
                            topic: "devices".into(),
                            kind: "updated".into(),
                            entity_id: i.id.clone(),
                            data: json!({ "role": i.role }),
                        })?;
                        history::record(history::changed(tx, &c, &i.id, prior));
                        if i.role != Role::Owner {
                            crate::account::disconnect(tx, &i.id)?;
                        }
                        if i.role != Role::Member {
                            invites::cancel_sponsored(tx, &i.id)?;
                            task_people::reset(tx, &i.id)?;
                        }
                    }
                    Ok(n)
                })?;
                if n == 0 {
                    return Err(Error::not_found("device", &i.id));
                }
                // Reconnect under the new role.
                sessions.drop_device(&i.id);
                Ok(DONE)
            }
        },
    );
    let s5 = sessions.clone();
    o.add(
        Op::new(Effect::Admin, "devices.set_workspaces", "Change which workspaces a device sees")
            .describe("Name the workspaces a paired person may see, or every workspace. Their open connections end.")
            .ui_only(),
        move |c: Ctx, i: crate::teammates::SetWorkspaces| {
            let sessions = s5.clone();
            async move {
                owner_only(&c)?;
                if !crate::teammates::set(&c, &i)? {
                    return Err(Error::not_found("device", &i.id));
                }
                // Reconnect seeing only what was chosen.
                sessions.drop_device(&i.id);
                Ok(DONE)
            }
        },
    );
    let s4 = sessions.clone();
    o.add(
        Op::new(Effect::Admin, "devices.revoke", "Disconnect a device")
            .describe(
                "Stop a device from reaching this Chausar, immediately, including connections already open.",
            )
            .ui_only(),
        move |c: Ctx, i: Revoke| {
            let sessions = s4.clone();
            async move {
                owner_only(&c)?;
                c.write(|tx| {
                    let n = tx.execute(
                        "UPDATE devices SET revoked_at=? WHERE id=? AND revoked_at IS NULL",
                        params![tx.now, i.id],
                    )?;
                    if n > 0 {
                        history::record(history::removed(tx, &i.id, c.authenticated_device(), "removed"));
                        crate::account::disconnect(tx, &i.id)?;
                        tx.emit(chausar_kernel::NewEvent {
                            workspace_id: None,
                            topic: "devices".into(),
                            kind: "revoked".into(),
                            entity_id: i.id.clone(),
                            data: json!({}),
                        })?;
                    }
                    Ok(())
                })?;
                Ok(Revoked { ok: true, closed: sessions.drop_device(&i.id) })
            }
        },
    );
}

#[derive(Debug, Deserialize)]
pub struct PairRequest {
    pub code: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub revision: Option<String>,
    /// Panels using this protocol check host access before reading a tab.
    #[serde(default)]
    pub panel_protocol: Option<u8>,
}

/// `POST /api/pair`: the one unauthenticated door, so it is rate limited per address and overall.
pub async fn pair(
    State((app, limit)): State<(App, Arc<RateLimit>)>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
    Json(req): Json<PairRequest>,
) -> std::result::Result<Json<Value>, ApiError> {
    limit.check(peer.ip())?;
    let k = &app.k;
    let found = k.db().write_as("pairing", |tx| {
        let Some(invites::Offer { id: pid, name, role, workspaces, team_room, review, chrome }) =
            invites::lookup(tx, &req.code, tx.now)?
        else {
            return Ok(None);
        };
        if req.revision.as_deref().is_some_and(|v| Some(v) != review["revision"].as_str()) {
            return Ok(None);
        }
        // The origin and code must agree in both directions. Never take the
        // device's authority from a platform name supplied by the client.
        if chrome != crate::guard::panel(&headers) {
            return Ok(None);
        }
        // The phone companion accepts only member invitations. A code
        // intended for an owner or viewer must remain unconsumed.
        if req.platform.as_deref() == Some("mobile-member") && (role != "member" || req.revision.is_none()) {
            return Ok(None);
        }
        let platform = if chrome {
            if req.panel_protocol != Some(1) || role != "member"
                || !matches!(serde_json::from_str::<Vec<String>>(&workspaces), Ok(ids) if ids.len() == 1)
            {
                return Ok(None);
            }
            Some(chrome::PLATFORM.to_owned())
        } else {
            if req.platform.as_deref() == Some(chrome::PLATFORM) || req.panel_protocol.is_some() {
                return Ok(None);
            }
            req.platform.as_deref().map(|p| p.chars().take(40).collect::<String>())
        };
        let token = new_token();
        let id = new_id("dev");
        let name = name
            .or(req.name.clone())
            .map(|n| n.chars().take(80).collect::<String>())
            .unwrap_or_else(|| "New device".into());
        tx.execute(
            "INSERT INTO devices(id,name,role,platform,token_hash,created_at,last_seen_at,last_ip,
                                 workspaces,team_room,scim_user)
             VALUES(?,?,?,?,?,?,?,?,?,?,(SELECT scim_user FROM pairings WHERE id=?))",
            params![id, name, role, platform, hash(&token), tx.now, tx.now, peer.ip().to_string(),
                    workspaces, team_room, pid],
        )?;
        tx.execute("UPDATE pairings SET used_at=?, device_id=? WHERE id=?", params![tx.now, id, pid])?;
        task_people::additional(tx, &pid, &id)?;
        history::record(history::joined(tx, &id));
        tx.emit(chausar_kernel::NewEvent {
            workspace_id: None,
            topic: "devices".into(),
            kind: "paired".into(),
            entity_id: id.clone(),
            data: json!({ "name": name, "role": role, "platform": platform }),
        })?;
        Ok(Some(json!({ "token": token, "device_id": id, "name": name, "role": role, "version": chausar_kernel::VERSION })))
    })?;
    match found {
        Some(v) => {
            limit.success(peer.ip());
            Ok(Json(json!({ "ok": v })))
        }
        None => {
            limit.failure(peer.ip());
            Err(invites::invalid())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codes_are_readable_and_normalised() {
        for _ in 0..50 {
            let c = new_code();
            assert_eq!(c.len(), 9);
            assert!(!c.contains(['0', 'O', '1', 'I', 'L', 'U']));
            assert_eq!(normalise_code(&c.to_lowercase().replace('-', " ")), c);
        }
        assert!(new_token().starts_with("cd_"));
        assert_ne!(new_token(), new_token());
    }
}
