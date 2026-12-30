//! Local owner profile, active sessions and fixed-scope machine access.
use super::{DESKTOP_REVISION, codes, disconnect};
use crate::devices::{Sessions, hash, history};

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    getrandom::fill(&mut out).expect("system random");
    out
}
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, DONE, Done, Effect, Empty, Error, HOUR, Kernel, Ms, NewEvent, Op, Result, Role, Setup,
    base, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

const PROFILE_KEY: &str = "account:profile";

const MACHINE_TOKENS_KEY: &str = "account:machine-tokens";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AccountProfile {
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub avatar_color: String,
    pub updated_at: Ms,
}

impl Default for AccountProfile {
    fn default() -> Self {
        Self { display_name: "Owner".into(), avatar_url: None, avatar_color: "#2563eb".into(), updated_at: 0 }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateProfileInput {
    pub expected_updated_at: Ms,
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub avatar_color: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ActiveSession {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub platform: String,
    pub role: String,
    pub email: Option<String>,
    pub created_at: Ms,
    pub last_seen_at: Option<Ms>,
    pub expires_at: Option<Ms>,
    pub revocable: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevokeSessionInput {
    pub session_id: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AccountLiveState {
    pub revision: String,
    pub latest_event_seq: i64,
    pub profile: AccountProfile,
    pub active_sessions: usize,
    pub billing_connected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MachineTokenMeta {
    name: String,
    workspace_id: String,
    role: String,
    created_at: Ms,
    expires_at: Ms,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueMachineTokenInput {
    pub name: String,
    pub workspace_id: String,
    pub role: String,
    #[serde(default)]
    pub ttl_hours: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct IssuedMachineToken {
    pub id: String,
    pub name: String,
    pub workspace_id: String,
    pub role: String,
    pub token: String,
    pub expires_at: Ms,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MachineTokenInfo {
    pub id: String,
    pub name: String,
    pub workspace_id: String,
    pub role: String,
    pub created_at: Ms,
    pub expires_at: Ms,
    pub expired: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevokeMachineTokenInput {
    pub id: String,
}

fn put_account_setting(tx: &chausar_kernel::Tx, key: &str, value: &serde_json::Value) -> Result<()> {
    tx.execute(
        "INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
        params![key, value.to_string(), tx.now],
    )?;
    Ok(())
}

fn host_owner_only(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() || c.approval().is_some() || c.is_optional_fetch() {
        return Err(Error::new(
            Code::Denied,
            "Only the owner on this computer can change this account setting.",
        ));
    }
    Ok(())
}

fn valid_color(raw: &str) -> Result<String> {
    let s = raw.trim();
    if s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(s.to_ascii_lowercase())
    } else {
        Err(Error::invalid("Choose a 6-digit hex colour such as #2563eb."))
    }
}

fn valid_avatar_url(raw: Option<&str>) -> Result<Option<String>> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let u = chausar_net::Url::parse(s)
        .map_err(|_| Error::invalid("Enter a public HTTPS image address without a query or fragment."))?;
    if u.scheme() != "https"
        || u.domain().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
        || u.query().is_some()
        || s.len() > 2048
    {
        return Err(Error::invalid("Enter a public HTTPS image address without a query or fragment."));
    }
    Ok(Some(u.to_string()))
}

// The issued grant stays bound to one role and one room even if a general
// device-management path later changes a row. A restore removes the binding.
pub(crate) fn machine_expiry(db: &chausar_kernel::rusqlite::Connection, id: &str) -> Result<Option<Ms>> {
    if !id.starts_with("mt_") {
        return Ok(None);
    }
    let meta: BTreeMap<String, MachineTokenMeta> =
        base::setting(db, MACHINE_TOKENS_KEY)?.map(serde_json::from_value).transpose()?.unwrap_or_default();
    let Some(grant) = meta.get(id) else { return Ok(None) };
    let scope = serde_json::to_string(&[&grant.workspace_id])?;
    let valid:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND platform='machine' AND role=? AND workspaces=? AND revoked_at IS NULL AND EXISTS(SELECT 1 FROM workspaces WHERE id=? AND state='active'))",
        params![id,grant.role,scope,grant.workspace_id],|r|r.get(0))?;
    Ok((valid && crate::devices::team_access::permitted(db, &scope, None)?).then_some(grant.expires_at))
}

/// Called directly by `DeviceGate::admit` for `cm_*` machine tokens.
/// Verifies SHA-256 hash in `devices`, active non-revoked status, and non-expired TTL in `account:machine-tokens`.
pub(crate) fn admit_machine_token(k: &Kernel, token: &str) -> Option<crate::Admitted> {
    if token.len() != 67 || !token.starts_with("cm_") {
        return None;
    }
    let h = hash(token);
    let now = k.now();
    let found: Option<(String, String)> = k
        .db()
        .read(|db| {
            let row: Option<(String, String)> = db
                .query_row(
                    "SELECT id, role FROM devices WHERE token_hash=? AND platform='machine' AND revoked_at IS NULL",
                    [&h],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((id, role)) = row else {
                return Ok(None);
            };
            if machine_expiry(db,&id)?.is_some_and(|at| at>now) {
                Ok(Some((id, role)))
            } else {
                Ok(None)
            }
        })
        .ok()
        .flatten();
    let (id, role_str) = found?;
    let role = match role_str.as_str() {
        "member" => Role::Member,
        "viewer" => Role::Viewer,
        _ => return None,
    };
    let _ = k.db().write(|tx| {
        tx.execute("UPDATE devices SET last_seen_at=? WHERE id=?", params![now, &id])?;
        Ok(())
    });
    Some(crate::Admitted { actor: Actor::Person { device_id: id.clone(), role }, device: Some(id) })
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.ops.add(
        Op::read("account.profile", "Show account profile and avatar").ui_only(),
        |c: Ctx, _: Empty| async move {
            if !matches!(c.actor, Actor::Owner) {
                return Err(Error::new(Code::Denied, "Only the owner can view the account profile."));
            }
            c.read(|db| {
                Ok::<AccountProfile, Error>(
                    base::setting(db, PROFILE_KEY)?
                        .and_then(|v| serde_json::from_value(v).ok())
                        .unwrap_or_default(),
                )
            })
        },
    );

    s.ops.add(
        Op::new(Effect::Admin, "account.update_profile", "Update account display name and avatar")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: UpdateProfileInput| async move {
            host_owner_only(&c)?;
            let name = i.display_name.trim();
            if name.is_empty() || name.len() > 80 || name.chars().any(char::is_control) {
                return Err(Error::invalid("Enter a display name of up to 80 characters."));
            }
            let avatar_url = valid_avatar_url(i.avatar_url.as_deref())?;
            let avatar_color = match i.avatar_color.as_deref() {
                Some(col) => valid_color(col)?,
                None => "#2563eb".into(),
            };
            c.write(|tx| {
                let old: AccountProfile = base::setting(tx, PROFILE_KEY)?
                    .map(serde_json::from_value)
                    .transpose()?
                    .unwrap_or_default();
                if old.updated_at != i.expected_updated_at {
                    return Err(Error::conflict("This profile changed. Review it again."));
                }
                let profile = AccountProfile {
                    display_name: name.into(),
                    avatar_url,
                    avatar_color,
                    updated_at: tx.now.max(old.updated_at.saturating_add(1)),
                };
                put_account_setting(tx, PROFILE_KEY, &serde_json::to_value(&profile)?)?;
                tx.emit(NewEvent {
                    workspace_id: None,
                    topic: "account".into(),
                    kind: "profile_updated".into(),
                    entity_id: "account".into(),
                    data: json!({"updated_at": tx.now}),
                })?;
                Ok::<AccountProfile, Error>(profile)
            })
        },
    );

    s.ops.add(
        Op::read("account.sessions", "List active sessions across desktop, web and phone")
            .ui_only()
            .owner_only(),
        |c: Ctx, _: Empty| async move {
            host_owner_only(&c)?;
            let now = c.k.now();
            c.read(|db| {
                let mut out = Vec::new();
                // Host email session (if signed in)
                if let Some((email, started, expires)) = db
                    .query_row(
                        "SELECT a.email, s.started_at, s.expires_at FROM account_sessions s
                         JOIN email_accounts a ON a.id=s.account_id
                         WHERE s.device='host' AND s.expires_at>?",
                        [now],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Ms>(1)?, r.get::<_, Ms>(2)?)),
                    )
                    .optional()?
                {
                    out.push(ActiveSession {
                        id: "host".into(),
                        kind: "email_session".into(),
                        name: "This computer".into(),
                        platform: "desktop".into(),
                        role: "owner".into(),
                        email: Some(email),
                        created_at: started,
                        last_seen_at: Some(now),
                        expires_at: Some(expires),
                        revocable: true,
                    });
                }
                let meta: BTreeMap<String, MachineTokenMeta> = base::setting(db, MACHINE_TOKENS_KEY)?
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let mut stmt = db.prepare(
                    "SELECT d.id, d.name, d.platform, d.role, d.created_at, d.last_seen_at, a.email, s.expires_at
                     FROM devices d
                     LEFT JOIN account_sessions s ON s.device=d.id AND s.expires_at>?1
                     LEFT JOIN email_accounts a ON a.id=s.account_id
                     WHERE d.revoked_at IS NULL ORDER BY d.created_at DESC",
                )?;
                let rows = stmt
                    .query_map([now], |r| {
                        let id: String = r.get(0)?;
                        let platform: String = r.get::<_, Option<String>>(2)?.unwrap_or_else(|| "web".into());
                        let sess_exp: Option<Ms> = r.get(7)?;
                        let token_exp = meta.get(&id).map(|m| m.expires_at);
                        let kind = if id.starts_with("mt_") { "machine_token" } else { "device" };
                        Ok(ActiveSession {
                            id,
                            kind: kind.into(),
                            name: r.get(1)?,
                            platform,
                            role: r.get(3)?,
                            email: r.get(6)?,
                            created_at: r.get(4)?,
                            last_seen_at: r.get(5)?,
                            expires_at: sess_exp.or(token_exp),
                            revocable: true,
                        })
                    })?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                out.extend(rows.into_iter().filter(|s|s.kind!="machine_token" || s.expires_at.is_some_and(|at|at>now)));
                Ok::<Vec<ActiveSession>, Error>(out)
            })
        },
    );

    let sess_revoke = sessions.clone();
    s.ops.add(
        Op::new(Effect::Admin, "account.revoke_session", "Revoke an active desktop, web or phone session")
            .describe("Revokes pending codes, deletes account_sessions, revokes paired device or machine token, emits account revocation event and immediately closes live sockets.")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: RevokeSessionInput| {
            let sess = sess_revoke.clone();
            async move {
                host_owner_only(&c)?;
                let target = i.session_id.trim().to_string();
                if target.is_empty() {
                    return Err(Error::invalid("Choose a session to revoke."));
                }
                let drop_id = c.write(|tx| {
                    // Strict revocation order:
                    // 1. Close pending one-time sign-in codes for this device.
                    codes::close(tx, Some(&target))?;
                    // 2. Delete account_sessions binding (and bump desktop revision if host).
                    disconnect(tx, &target)?;
                    if target == "host" {
                        return Ok::<Option<String>, Error>(None);
                    }
                    // 3. Revoke paired device / machine token row and remove machine token expiry metadata.
                    let updated = tx.execute(
                        "UPDATE devices SET revoked_at=?1 WHERE id=?2 AND revoked_at IS NULL",
                        params![tx.now, &target],
                    )?;
                    if updated == 0 {
                        return Err(Error::not_found("session", &target));
                    }
                    let mut meta: BTreeMap<String, MachineTokenMeta> = base::setting(tx, MACHINE_TOKENS_KEY)?
                        .and_then(|v| serde_json::from_value(v).ok())
                        .unwrap_or_default();
                    if meta.remove(&target).is_some() {
                        put_account_setting(tx, MACHINE_TOKENS_KEY, &serde_json::to_value(&meta)?)?;
                    }
                    history::record(history::removed(tx, &target, c.protected_device(), "removed"));
                    tx.emit(NewEvent {
                        workspace_id: None,
                        topic: "account".into(),
                        kind: "session_revoked".into(),
                        entity_id: target.clone(),
                        data: json!({"revoked_at": tx.now}),
                    })?;
                    Ok(Some(target))
                })?;
                // 4. Immediately close live WebSockets and in-flight HTTP calls.
                if let Some(id) = drop_id {
                    sess.drop_device(&id);
                }
                Ok::<Done, Error>(DONE)
            }
        },
    );

    s.ops.add(
        Op::read("account.live_state", "Check live account revision, sessions and entitlements")
            .ui_only()
            .owner_only(),
        |c: Ctx, _: Empty| async move {
            host_owner_only(&c)?;
            let active_sessions=c.call("account.sessions",json!({})).await?.as_array().map_or(0,Vec::len);
            c.read(|db| {
                let latest_event_seq: i64 = db
                    .query_row(
                        "SELECT COALESCE(MAX(seq), 0) FROM events WHERE topic IN ('account','account_sessions','devices','billing')",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                let desktop_rev = base::setting(db, DESKTOP_REVISION)?
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| "initial".into());
                let profile: AccountProfile = base::setting(db, PROFILE_KEY)?
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let billing_connected = c.k.vault().versioned_in(db, "billing:connection")?.is_some();
                Ok::<AccountLiveState, Error>(AccountLiveState {
                    revision: format!("{desktop_rev}:{latest_event_seq}"),
                    latest_event_seq,
                    profile,
                    active_sessions,
                    billing_connected,

                })
            })
        },
    );

    s.ops.add(
        Op::new(Effect::Admin, "account.issue_machine_token", "Issue a scoped machine access token").shows(|_|vec![])
            .describe("Creates a least-privilege workspace-scoped machine token (member or viewer only) stored exclusively as a SHA-256 hash and enforced by the live HTTP and WebSocket gate.")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: IssueMachineTokenInput| async move {
            host_owner_only(&c)?;
            let name = i.name.trim();
            if name.is_empty() || name.len() > 80 || name.chars().any(char::is_control) {
                return Err(Error::invalid("Enter a machine token name of up to 80 characters."));
            }
            if !matches!(i.role.as_str(), "member" | "viewer") {
                return Err(Error::invalid("Machine tokens may use only the member or viewer role."));
            }
            let ttl_hours = i.ttl_hours.unwrap_or(24);
            if !(1..=24*365).contains(&ttl_hours) {return Err(Error::invalid("Choose a lifetime from one hour to one year."));}
            c.write(|tx| {
                let ws_exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=? AND state='active')",
                    [&i.workspace_id],
                    |r| r.get(0),
                )?;
                if !ws_exists {
                    return Err(Error::not_found("workspace", &i.workspace_id));
                }
                let id = new_id("mt");
                let token = format!("cm_{}", hex::encode(random_bytes::<32>()));
                let token_hash = hash(&token);
                let expires_at = tx.now + (ttl_hours as i64) * HOUR;
                let workspaces = serde_json::to_string(&[&i.workspace_id])?;
                crate::devices::team_access::protect(tx,&workspaces,None)?;
                tx.execute(
                    "INSERT INTO devices(id,name,platform,token_hash,role,workspaces,created_at)
                     VALUES(?1,?2,'machine',?3,?4,?5,?6)",
                    params![&id, name, &token_hash, &i.role, &workspaces, tx.now],
                )?;
                let mut meta: BTreeMap<String, MachineTokenMeta> = base::setting(tx, MACHINE_TOKENS_KEY)?
                    .map(serde_json::from_value).transpose()?.unwrap_or_default();
                meta.insert(
                    id.clone(),
                    MachineTokenMeta {
                        name: name.into(),
                        workspace_id: i.workspace_id.clone(),
                        role: i.role.clone(),
                        created_at: tx.now,
                        expires_at,
                    },
                );
                put_account_setting(tx, MACHINE_TOKENS_KEY, &serde_json::to_value(&meta)?)?;
                tx.emit(NewEvent {
                    workspace_id: None,
                    topic: "account".into(),
                    kind: "machine_token_issued".into(),
                    entity_id: id.clone(),
                    data: json!({"role": &i.role, "expires_at": expires_at}),
                })?;
                Ok::<IssuedMachineToken, Error>(IssuedMachineToken {
                    id,
                    name: name.into(),
                    workspace_id: i.workspace_id,
                    role: i.role,
                    token,
                    expires_at,
                })
            })
        },
    );

    s.ops.add(
        Op::read("account.machine_tokens", "List scoped machine access tokens").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            host_owner_only(&c)?;
            let now = c.k.now();
            c.read(|db| {
                let meta: BTreeMap<String, MachineTokenMeta> = base::setting(db, MACHINE_TOKENS_KEY)?
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let mut out = Vec::new();
                for (id, m) in meta {
                    let active: bool = db
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND revoked_at IS NULL)",
                            [&id],
                            |r| r.get(0),
                        )
                        .unwrap_or(false);
                    if active {
                        out.push(MachineTokenInfo {
                            id,
                            name: m.name,
                            workspace_id: m.workspace_id,
                            role: m.role,
                            created_at: m.created_at,
                            expires_at: m.expires_at,
                            expired: m.expires_at <= now,
                        });
                    }
                }
                Ok::<Vec<MachineTokenInfo>, Error>(out)
            })
        },
    );

    s.ops.add(
        Op::new(Effect::Admin, "account.revoke_machine_token", "Revoke a scoped machine access token")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: RevokeMachineTokenInput| {
            let sess = sessions.clone();
            async move {
                host_owner_only(&c)?;
                let id = i.id.trim().to_string();
                if !id.starts_with("mt_"){return Err(Error::not_found("machine token",&id));}
                c.write(|tx| {
                    let updated = tx.execute(
                        "UPDATE devices SET revoked_at=?1 WHERE id=?2 AND platform='machine' AND revoked_at IS NULL",
                        params![tx.now, &id],
                    )?;
                    if updated == 0 {
                        return Err(Error::not_found("machine token", &id));
                    }
                    disconnect(tx,&id)?;
                    let mut meta: BTreeMap<String, MachineTokenMeta> = base::setting(tx, MACHINE_TOKENS_KEY)?
                        .and_then(|v| serde_json::from_value(v).ok())
                        .unwrap_or_default();
                    meta.remove(&id);
                    put_account_setting(tx, MACHINE_TOKENS_KEY, &serde_json::to_value(&meta)?)?;
                    history::record(history::removed(tx, &id, c.protected_device(), "removed"));
                    tx.emit(NewEvent {
                        workspace_id: None,
                        topic: "account".into(),
                        kind: "machine_token_revoked".into(),
                        entity_id: id.clone(),
                        data: json!({"revoked_at": tx.now}),
                    })?;
                    Ok::<(), Error>(())
                })?;
                sess.drop_device(&id);
                Ok::<Done, Error>(DONE)
            }
        },
    );
}
