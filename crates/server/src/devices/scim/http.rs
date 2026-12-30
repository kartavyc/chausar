//! Narrow SCIM Users adapter. Authenticate inside the transaction so an old
//! token cannot win a race with rotation. Never log request bodies or filters.
use super::{DirectoryEvent, DirectoryMember, Sessions, hash, history, key, revoke, teams};
use crate::{guard::DirectHost, tls};
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{ConnectInfo, Path, Query, Request, State},
    http::{Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chausar_kernel::{
    Code, Error, Kernel, Result, Tx, new_id,
    rusqlite::{OptionalExtension, Row, params},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

const USER: &str = "urn:ietf:params:scim:schemas:core:2.0:User";
const GROUP: &str = "urn:ietf:params:scim:schemas:core:2.0:Group";
const LIST: &str = "urn:ietf:params:scim:api:messages:2.0:ListResponse";
const ERROR: &str = "urn:ietf:params:scim:api:messages:2.0:Error";

pub(crate) fn routes(k: Kernel) -> Router {
    Router::new()
        .route("/scim/v2/Users", get(users).post(users))
        .route("/scim/v2/Users/{id}", get(users).patch(users).put(users).delete(users))
        .route("/scim/v2/Groups", get(groups).post(groups))
        .route("/scim/v2/Groups/{id}", get(groups).patch(groups).put(groups).delete(groups))
        .with_state(k)
}

fn reply(status: StatusCode, body: Value) -> Response {
    let mut response = if status == StatusCode::NO_CONTENT {
        status.into_response()
    } else {
        (status, Json(body)).into_response()
    };
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    headers.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("application/scim+json"));
    if status == StatusCode::UNAUTHORIZED {
        headers.insert(header::WWW_AUTHENTICATE, header::HeaderValue::from_static("Bearer"));
    }
    response
}

fn failure(status: StatusCode) -> Response {
    let mut body = json!({"schemas":[ERROR],"status":status.as_str()});
    if status == StatusCode::CONFLICT {
        body["scimType"] = json!("uniqueness");
    }
    reply(status, body)
}

async fn users(State(k): State<Kernel>, Path(path): Path<HashMap<String, String>>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    if (parts.extensions.get::<DirectHost>().is_none()
        && parts.extensions.get::<ConnectInfo<tls::Peer>>().is_none())
        || parts.headers.contains_key("x-chausar-relay")
    {
        return failure(StatusCode::FORBIDDEN);
    }
    let credentials = parts.headers.get_all(header::AUTHORIZATION);
    let mut headers = credentials.iter();
    let Some(token) = headers.next().and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "))
    else {
        return failure(StatusCode::UNAUTHORIZED);
    };
    let Some((directory, secret)) = token.split_once('.') else { return failure(StatusCode::UNAUTHORIZED) };
    if headers.next().is_some()
        || !directory.strip_prefix("scim_").is_some_and(|s| hex_key(s, 32))
        || !hex_key(secret, 64)
    {
        return failure(StatusCode::UNAUTHORIZED);
    }
    let Ok(bytes) = to_bytes(body, 64 * 1024).await else { return failure(StatusCode::PAYLOAD_TOO_LARGE) };
    let Some(sessions) = k.ext::<Sessions>() else { return failure(StatusCode::SERVICE_UNAVAILABLE) };
    let result = k.db().write_as(directory, |tx| {
        let verifier = k.vault().get_in(tx, &key(directory))?;
        if !verifier.is_some_and(|s| s.expose() == hash(token)) {
            return Err(Error::new(Code::AuthRequired, "Invalid directory token."));
        }
        let name: String = tx
            .query_row("SELECT name FROM scim_directories WHERE id=?", [directory], |r| r.get(0))
            .optional()?
            .ok_or_else(|| Error::new(Code::AuthRequired, "Invalid directory token."))?;
        let client = Client { directory, name };
        let id = path.get("id").map(String::as_str);
        let parse = || serde_json::from_slice::<Value>(&bytes).map_err(|_| bad());
        match (parts.method.as_str(), id) {
            ("GET" | "HEAD", None) => {
                let Query(q) = Query::<Page>::try_from_uri(&parts.uri).map_err(|_| bad())?;
                Ok((client.list(tx, q)?, vec![]))
            }
            ("POST", None) => Ok((client.create(tx, parse()?)?, vec![])),
            (_, Some(user)) => client.item(tx, user, &parts.method, &bytes),
            _ => Err(bad()),
        }
    });
    match result {
        Ok((response, ids)) => {
            for id in ids {
                sessions.drop_device(&id);
            }
            response
        }
        Err(e) => failure(match e.code {
            Code::AuthRequired => StatusCode::UNAUTHORIZED,
            Code::InvalidInput => StatusCode::BAD_REQUEST,
            Code::NotFound => StatusCode::NOT_FOUND,
            Code::Conflict => StatusCode::CONFLICT,
            Code::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        }),
    }
}

fn hex_key(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn bad() -> Error {
    Error::invalid("Check the directory request.")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Page {
    filter: Option<String>,
    count: Option<u32>,
    start_index: Option<u32>,
}

fn checked(s: &str) -> Result<&str> {
    if s.is_empty() || s.len() > 256 || s.trim() != s || s.chars().any(char::is_control) {
        return Err(bad());
    }
    Ok(s)
}

fn filter(raw: &str) -> Result<String> {
    let mut words = raw.trim().splitn(3, ' ');
    if !words.next().is_some_and(|s| s.eq_ignore_ascii_case("userName"))
        || !words.next().is_some_and(|s| s.eq_ignore_ascii_case("eq"))
    {
        return Err(bad());
    }
    let name = serde_json::from_str::<String>(words.next().ok_or_else(bad)?).map_err(|_| bad())?;
    Ok(checked(&name)?.to_lowercase())
}

fn boolean(value: &Value) -> Result<bool> {
    match value {
        Value::Bool(v) => Ok(*v),
        Value::String(s) if s.eq_ignore_ascii_case("true") => Ok(true),
        Value::String(s) if s.eq_ignore_ascii_case("false") => Ok(false),
        _ => Err(bad()),
    }
}

fn patch(input: &Value) -> Result<bool> {
    let Some([op]) = input
        .get("Operations")
        .or_else(|| input.get("operations"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return Err(bad());
    };
    if !op["op"]
        .as_str()
        .is_some_and(|op| op.eq_ignore_ascii_case("replace") || op.eq_ignore_ascii_case("add"))
    {
        return Err(bad());
    }
    let value = &op["value"];
    match op.get("path") {
        Some(Value::String(path)) if path.eq_ignore_ascii_case("active") => boolean(value),
        None if value.as_object().is_some_and(|v| v.len() == 1) => boolean(&value["active"]),
        _ => Err(bad()),
    }
}

fn resource(r: &Row<'_>) -> chausar_kernel::rusqlite::Result<Value> {
    let id: String = r.get("id")?;
    let mut user = json!({"schemas":[USER],"id":id,"userName":r.get::<_,String>("username")?,
        "active":r.get::<_,String>("state")?=="active",
        "meta":{"resourceType":"User","location":format!("/scim/v2/Users/{id}")}});
    if let Some(external) = r.get::<_, Option<String>>("external_id")? {
        user["externalId"] = json!(external);
    }
    Ok(user)
}

struct Client<'a> {
    directory: &'a str,
    name: String,
}

impl Client<'_> {
    fn list(&self, tx: &Tx, page: Page) -> Result<Response> {
        let lookup = page.filter.as_deref().map(filter).transpose()?;
        let count = page.count.unwrap_or(100).min(100);
        let start = page.start_index.unwrap_or(1).max(1);
        let total: i64 = tx.query_row(
            "SELECT COUNT(*) FROM scim_users WHERE directory=?1 AND (?2 IS NULL OR lookup=?2)",
            params![self.directory, lookup],
            |r| r.get(0),
        )?;
        let users = tx
            .prepare(
                "SELECT * FROM scim_users WHERE directory=?1 AND (?2 IS NULL OR lookup=?2)
                 ORDER BY id LIMIT ?3 OFFSET ?4",
            )?
            .query_map(params![self.directory, lookup, count, start - 1], resource)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(reply(
            StatusCode::OK,
            json!({"schemas":[LIST],"Resources":users,"totalResults":total,
            "startIndex":start,"itemsPerPage":users.len()}),
        ))
    }

    fn get(&self, tx: &Tx, id: &str) -> Result<Value> {
        tx.query_row(
            "SELECT * FROM scim_users WHERE directory=? AND id=?",
            params![self.directory, id],
            resource,
        )
        .optional()?
        .ok_or_else(|| Error::new(Code::NotFound, "Directory member not found."))
    }

    fn audit(&self, tx: &Tx, id: &str, kind: &str) -> Result<()> {
        history::directory(tx, kind, &format!("{} · {id}", self.name));
        teams::changed(tx, "directory", self.directory)
    }

    fn create(&self, tx: &Tx, input: Value) -> Result<Response> {
        let name = checked(input["userName"].as_str().ok_or_else(bad)?)?;
        let external = input.get("externalId").map(|v| checked(v.as_str().ok_or_else(bad)?)).transpose()?;
        let active = input.get("active").map(boolean).transpose()?.unwrap_or(true);
        if tx.query_row("SELECT COUNT(*) FROM scim_users WHERE directory=?", [self.directory], |r| {
            r.get::<_, i64>(0)
        })? >= 1000
        {
            return Err(Error::new(Code::RateLimited, "This directory is full."));
        }
        let id = new_id("member");
        let state = if active { "active" } else { "inactive" };
        if tx.execute(
            "INSERT INTO scim_users(id,directory,username,lookup,external_id,state,revision,updated_at)
             VALUES(?,?,?,?,?,?,?,?) ON CONFLICT DO NOTHING",
            params![id, self.directory, name, name.to_lowercase(), external, state, new_id("grant"), tx.now],
        )? == 0
        {
            return Err(Error::conflict("That directory member already exists."));
        }
        self.audit(tx, &id, if active { "directory_active" } else { "directory_inactive" })?;
        let mut response = reply(StatusCode::CREATED, self.get(tx, &id)?);
        response
            .headers_mut()
            .insert(header::LOCATION, format!("/scim/v2/Users/{id}").parse().map_err(|_| bad())?);
        Ok(response)
    }

    fn item(&self, tx: &Tx, id: &str, method: &Method, bytes: &[u8]) -> Result<(Response, Vec<String>)> {
        let user = self.get(tx, id)?;
        if method == Method::GET || method == Method::HEAD {
            return Ok((reply(StatusCode::OK, user), vec![]));
        }
        if method == Method::DELETE {
            let ids = revoke(tx, self.directory, Some(id))?;
            tx.execute("DELETE FROM scim_users WHERE directory=? AND id=?", params![self.directory, id])?;
            self.audit(tx, id, "directory_deleted")?;
            return Ok((reply(StatusCode::NO_CONTENT, Value::Null), ids));
        }
        let body: Value = serde_json::from_slice(bytes).map_err(|_| bad())?;
        for attr in ["id", "externalId", "userName"] {
            if body.get(attr).is_some_and(|v| v != &user[attr]) {
                return Err(bad());
            }
        }
        let active = if method == Method::PATCH { patch(&body)? } else { boolean(&body["active"])? };
        let mut ids = Vec::new();
        if user["active"] != active {
            let event = if active { DirectoryEvent::Enable } else { DirectoryEvent::Disable };
            tx.advance::<DirectoryMember>(id, event, None)?;
            tx.execute(
                "UPDATE scim_users SET revision=? WHERE directory=? AND id=?",
                params![new_id("grant"), self.directory, id],
            )?;
            if !active {
                ids = revoke(tx, self.directory, Some(id))?;
            }
            self.audit(tx, id, if active { "directory_active" } else { "directory_inactive" })?;
        }
        Ok((reply(StatusCode::OK, self.get(tx, id)?), ids))
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct StoredGroup {
    id: String,
    display_name: String,
    external_id: Option<String>,
    members: Vec<String>,
}

fn groups_setting_key(directory: &str) -> String {
    format!("account:scim_groups:{directory}")
}

fn load_groups(tx: &Tx, directory: &str) -> Result<Vec<StoredGroup>> {
    Ok(chausar_kernel::base::setting(tx, &groups_setting_key(directory))?
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default())
}

fn save_groups(tx: &Tx, directory: &str, groups: &[StoredGroup]) -> Result<()> {
    if groups.len() > 256 || groups.iter().map(|g| g.members.len()).sum::<usize>() > 8192 {
        return Err(bad());
    }
    chausar_kernel::base::set_setting(tx, &groups_setting_key(directory), &serde_json::to_value(groups)?)
}

fn group_json(g: &StoredGroup) -> Value {
    let members: Vec<Value> =
        g.members.iter().map(|m| json!({"value": m, "$ref": format!("/scim/v2/Users/{m}")})).collect();
    let mut out = json!({
        "schemas": [GROUP],
        "id": g.id,
        "displayName": g.display_name,
        "members": members,
        "meta": {"resourceType": "Group", "location": format!("/scim/v2/Groups/{}", g.id)},
    });
    if let Some(ext) = &g.external_id {
        out["externalId"] = json!(ext);
    }
    out
}

fn parse_group_members(tx: &Tx, directory: &str, arr: &Value) -> Result<Vec<String>> {
    let items = arr.as_array().ok_or_else(bad)?;
    let mut out = Vec::new();
    for item in items {
        let member_id = checked(item["value"].as_str().ok_or_else(bad)?)?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM scim_users WHERE directory=? AND id=?)",
            params![directory, member_id],
            |r| r.get(0),
        )?;
        if !exists {
            return Err(Error::new(Code::NotFound, "Directory member not found."));
        }
        if !out.iter().any(|x| x == member_id) {
            out.push(member_id.to_string());
        }
    }
    Ok(out)
}

fn revoke_orphaned_members(
    client: &Client<'_>,
    tx: &Tx,
    removed: &[String],
    remaining_groups: &[StoredGroup],
) -> Result<Vec<String>> {
    let mut revoked_devices = Vec::new();
    for member_id in removed {
        let still_in_group = remaining_groups.iter().any(|g| g.members.iter().any(|m| m == member_id));
        if still_in_group {
            continue;
        }
        let active: Option<bool> = tx
            .query_row(
                "SELECT state='active' FROM scim_users WHERE directory=? AND id=?",
                params![client.directory, member_id],
                |r| r.get(0),
            )
            .optional()?;
        if active == Some(true) {
            tx.advance::<DirectoryMember>(member_id, DirectoryEvent::Disable, None)?;
            tx.execute(
                "UPDATE scim_users SET revision=? WHERE directory=? AND id=?",
                params![new_id("grant"), client.directory, member_id],
            )?;
            revoked_devices.extend(revoke(tx, client.directory, Some(member_id))?);
            client.audit(tx, member_id, "directory_inactive")?;
        }
    }
    Ok(revoked_devices)
}

async fn groups(
    State(k): State<Kernel>,
    Path(path): Path<HashMap<String, String>>,
    req: Request,
) -> Response {
    let (parts, body) = req.into_parts();
    if (parts.extensions.get::<DirectHost>().is_none()
        && parts.extensions.get::<ConnectInfo<tls::Peer>>().is_none())
        || parts.headers.contains_key("x-chausar-relay")
    {
        return failure(StatusCode::FORBIDDEN);
    }
    let credentials = parts.headers.get_all(header::AUTHORIZATION);
    let mut headers = credentials.iter();
    let Some(token) = headers.next().and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "))
    else {
        return failure(StatusCode::UNAUTHORIZED);
    };
    let Some((directory, secret)) = token.split_once('.') else { return failure(StatusCode::UNAUTHORIZED) };
    if headers.next().is_some()
        || !directory.strip_prefix("scim_").is_some_and(|s| hex_key(s, 32))
        || !hex_key(secret, 64)
    {
        return failure(StatusCode::UNAUTHORIZED);
    }
    let Ok(bytes) = to_bytes(body, 64 * 1024).await else { return failure(StatusCode::PAYLOAD_TOO_LARGE) };
    let Some(sessions) = k.ext::<Sessions>() else { return failure(StatusCode::SERVICE_UNAVAILABLE) };
    let result = k.db().write_as(directory, |tx| {
        let verifier = k.vault().get_in(tx, &key(directory))?;
        if !verifier.is_some_and(|s| s.expose() == hash(token)) {
            return Err(Error::new(Code::AuthRequired, "Invalid directory token."));
        }
        let name: String = tx
            .query_row("SELECT name FROM scim_directories WHERE id=?", [directory], |r| r.get(0))
            .optional()?
            .ok_or_else(|| Error::new(Code::AuthRequired, "Invalid directory token."))?;
        let client = Client { directory, name };
        let id = path.get("id").map(String::as_str);
        let parse = || serde_json::from_slice::<Value>(&bytes).map_err(|_| bad());
        let mut all = load_groups(tx, directory)?;
        match (parts.method.as_str(), id) {
            ("GET" | "HEAD", None) => {
                let resources: Vec<Value> = all.iter().map(group_json).collect();
                let count = resources.len();
                Ok((
                    reply(
                        StatusCode::OK,
                        json!({"schemas":[LIST],"Resources":resources,"totalResults":count,"startIndex":1,"itemsPerPage":count}),
                    ),
                    vec![],
                ))
            }
            ("POST", None) => {
                let input = parse()?;
                let display_name = checked(input["displayName"].as_str().ok_or_else(bad)?)?.to_string();
                let external_id = input
                    .get("externalId")
                    .map(|v| checked(v.as_str().ok_or_else(bad)?).map(str::to_string))
                    .transpose()?;
                if all.iter().any(|g| g.display_name.eq_ignore_ascii_case(&display_name)) {
                    return Err(Error::conflict("That directory group already exists."));
                }
                let members = match input.get("members") {
                    Some(v) => parse_group_members(tx, directory, v)?,
                    None => vec![],
                };
                let g = StoredGroup { id: new_id("group"), display_name, external_id, members };
                let loc = format!("/scim/v2/Groups/{}", g.id);
                let out = group_json(&g);
                all.push(g);
                save_groups(tx, directory, &all)?;
                client.audit(tx, &loc, "directory_group_added")?;
                let mut resp = reply(StatusCode::CREATED, out);
                resp.headers_mut().insert(header::LOCATION, loc.parse().map_err(|_| bad())?);
                Ok((resp, vec![]))
            }
            ("GET" | "HEAD", Some(gid)) => {
                let g = all
                    .iter()
                    .find(|g| g.id == gid)
                    .ok_or_else(|| Error::new(Code::NotFound, "Directory group not found."))?;
                Ok((reply(StatusCode::OK, group_json(g)), vec![]))
            }
            ("DELETE", Some(gid)) => {
                let idx = all
                    .iter()
                    .position(|g| g.id == gid)
                    .ok_or_else(|| Error::new(Code::NotFound, "Directory group not found."))?;
                let removed = all.remove(idx);
                save_groups(tx, directory, &all)?;
                let ids = revoke_orphaned_members(&client, tx, &removed.members, &all)?;
                client.audit(tx, gid, "directory_group_deleted")?;
                Ok((reply(StatusCode::NO_CONTENT, Value::Null), ids))
            }
            ("PUT" | "PATCH", Some(gid)) => {
                let idx = all
                    .iter()
                    .position(|g| g.id == gid)
                    .ok_or_else(|| Error::new(Code::NotFound, "Directory group not found."))?;
                let input = parse()?;
                let prev_members = all[idx].members.clone();
                if parts.method == Method::PUT {
                    all[idx].display_name = checked(input["displayName"].as_str().ok_or_else(bad)?)?.to_string();
                    all[idx].members = match input.get("members") {
                        Some(v) => parse_group_members(tx, directory, v)?,
                        None => vec![],
                    };
                } else {
                    let ops = input
                        .get("Operations")
                        .or_else(|| input.get("operations"))
                        .and_then(Value::as_array)
                        .ok_or_else(bad)?;
                    if ops.is_empty() || ops.len()>100 { return Err(bad()); }
                    for op in ops {
                        let kind = op["op"].as_str().ok_or_else(bad)?.to_ascii_lowercase();
                        let path_attr = op.get("path").and_then(Value::as_str).unwrap_or("");
                        if path_attr.eq_ignore_ascii_case("members") || path_attr.is_empty() {
                            match kind.as_str() {
                                "replace" => {
                                    let val = op.get("value").ok_or_else(bad)?;
                                    let arr = if path_attr.is_empty() {
                                        val.get("members").ok_or_else(bad)?
                                    } else {
                                        val
                                    };
                                    all[idx].members = parse_group_members(tx, directory, arr)?;
                                }
                                "add" => {
                                    let val = op.get("value").ok_or_else(bad)?;
                                    for m in parse_group_members(tx, directory, val)? {
                                        if !all[idx].members.contains(&m) {
                                            all[idx].members.push(m);
                                        }
                                    }
                                }
                                "remove" => {
                                    let val = op.get("value").ok_or_else(bad)?;
                                    let drop_ids = parse_group_members(tx, directory, val)?;
                                    all[idx].members.retain(|m| !drop_ids.contains(m));
                                }
                                _ => return Err(bad()),
                            }
                        } else if path_attr.eq_ignore_ascii_case("displayName") && kind == "replace" {
                            all[idx].display_name =
                                checked(op["value"].as_str().ok_or_else(bad)?)?.to_string();
                        } else {
                            return Err(bad());
                        }
                    }
                }
                if all.iter().any(|g| g.id!=gid && g.display_name.eq_ignore_ascii_case(&all[idx].display_name)) {
                    return Err(Error::conflict("That directory group already exists."));
                }
                let removed: Vec<String> = prev_members
                    .into_iter()
                    .filter(|m| !all[idx].members.contains(m))
                    .collect();
                let out = group_json(&all[idx]);
                save_groups(tx, directory, &all)?;
                let ids = revoke_orphaned_members(&client, tx, &removed, &all)?;
                client.audit(tx, gid, "directory_group_updated")?;
                Ok((reply(StatusCode::OK, out), ids))
            }
            _ => Err(bad()),
        }
    });
    match result {
        Ok((response, ids)) => {
            for id in ids {
                sessions.drop_device(&id);
            }
            response
        }
        Err(e) => failure(match e.code {
            Code::AuthRequired => StatusCode::UNAUTHORIZED,
            Code::InvalidInput => StatusCode::BAD_REQUEST,
            Code::NotFound => StatusCode::NOT_FOUND,
            Code::Conflict => StatusCode::CONFLICT,
            Code::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        }),
    }
}
