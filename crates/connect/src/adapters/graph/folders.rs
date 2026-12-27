//! Find real Outlook folders and read their independent delta streams.

use super::{get, me, mime, *};
use serde::Serialize;
use std::collections::{HashSet, VecDeque};
use url::Url;

const NON_ARRIVAL: &[&str] = &["sentitems", "drafts", "deleteditems", "junkemail", "outbox"];
const MAX_FOLDER_PAGES: usize = 100;
pub(super) const IMMUTABLE: &str = r#"IdType="ImmutableId""#;

#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Folder {
    pub id: String,
    pub name: String,
    pub path: Vec<String>,
}

fn invalid_response() -> Error {
    Error::unavailable("Outlook did not return a usable folder response. Try again shortly.")
}

fn identifier(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 1024
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_+=/".contains(&b))
        })
        .ok_or_else(invalid_response)
}

pub(super) fn endpoint(c: &Conn, tail: &[&str]) -> Result<Url> {
    let mut url = Url::parse(&c.base()).map_err(|_| invalid_response())?;
    if url.query().is_some() || url.fragment().is_some() {
        return Err(invalid_response());
    }
    url.path_segments_mut().map_err(|_| invalid_response())?.pop_if_empty().extend(tail);
    Ok(url)
}

pub(super) fn same_origin(endpoint: &Url, link: &str) -> Result<Url> {
    let url = Url::parse(link).map_err(|_| invalid_response())?;
    if url.origin() != endpoint.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_none_or(str::is_empty)
    {
        return Err(invalid_response());
    }
    Ok(url)
}

/// A selected folder's delta and list links only continue that folder's operation.
pub(super) fn continuation(endpoint: &Url, link: &str) -> Result<Url> {
    let url = same_origin(endpoint, link)?;
    let path = |url: &Url| {
        url.path_segments()
            .into_iter()
            .flatten()
            .map(|seg| {
                let query = format!("path={}", seg.replace('+', "%2B").replace('&', "%26"));
                url::form_urlencoded::parse(query.as_bytes())
                    .next()
                    .map(|(_, value)| value.into_owned())
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
    };
    if path(&url) != path(endpoint) {
        return Err(invalid_response());
    }
    Ok(url)
}

pub(crate) async fn check_account(c: &Conn) -> Result<()> {
    let actual = me(c).await?;
    let matches = c.row.account.as_ref().is_some_and(|saved| {
        !saved.id.is_empty()
            && actual.id == saved.id
            && actual
                .email
                .as_deref()
                .zip(saved.email.as_deref())
                .is_some_and(|(actual, saved)| !saved.is_empty() && actual.eq_ignore_ascii_case(saved))
    });
    if !matches {
        return Err(Error::conflict("Check the original Outlook account."));
    }
    Ok(())
}

pub(crate) async fn list(c: &Conn) -> Result<Vec<Folder>> {
    check_account(c).await?;
    let mut excluded = HashSet::new();
    let mut inbox = String::new();
    for name in ["inbox"].into_iter().chain(NON_ARRIVAL.iter().copied()) {
        let mut url = endpoint(c, &["me", "mailFolders", name])?;
        url.set_query(Some("$select=id"));
        let value = get(c, url.as_str()).await?;
        let id = identifier(&value["id"])?;
        if name == "inbox" {
            inbox = id.to_owned();
        } else {
            excluded.insert(id.to_owned());
        }
    }

    let root = endpoint(c, &["me", "mailFolders"])?;
    let mut pending = VecDeque::from([(root, Vec::<String>::new())]);
    let mut visited = HashSet::new();
    let mut result = vec![];
    let mut pages = 0;
    while let Some((endpoint, ancestor)) = pending.pop_front() {
        let mut page = endpoint.clone();
        page.set_query(Some("$select=id,displayName,childFolderCount,isHidden&includeHiddenFolders=false"));
        loop {
            pages += 1;
            if pages > MAX_FOLDER_PAGES {
                return Err(Error::invalid("Outlook has too many folders to list safely."));
            }
            let value = get(c, page.as_str()).await?;
            for folder in value["value"].as_array().ok_or_else(invalid_response)? {
                let id = identifier(&folder["id"])?;
                if !visited.insert(id.to_owned()) {
                    return Err(invalid_response());
                }
                if excluded.contains(id) || folder["isHidden"] != false {
                    continue;
                }
                let name = folder["displayName"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
                    .ok_or_else(invalid_response)?;
                let mut path = ancestor.clone();
                path.push(name.to_owned());
                if id != inbox {
                    result.push(Folder { id: id.to_owned(), name: name.to_owned(), path: path.clone() });
                }
                if folder["childFolderCount"].as_u64().ok_or_else(invalid_response)? > 0 {
                    pending.push_back((self::endpoint(c, &["me", "mailFolders", id, "childFolders"])?, path));
                }
            }
            match value["@odata.nextLink"].as_str() {
                Some(next) => page = continuation(&endpoint, next)?,
                None if value["@odata.nextLink"].is_null() => break,
                None => return Err(invalid_response()),
            }
        }
    }
    result.sort_by(|a, b| a.path.cmp(&b.path).then(a.id.cmp(&b.id)));
    Ok(result)
}

pub(crate) struct Page {
    pub link: String,
    pub more: bool,
    pub messages: Vec<Inbound>,
}

pub(crate) async fn poll(c: &Conn, id: &str, after: i64, link: Option<&str>) -> Result<Page> {
    check_account(c).await?;
    let root = endpoint(c, &["me", "mailFolders", id, "messages", "delta"])?;
    let url = if let Some(link) = link {
        continuation(&root, link)?
    } else {
        let mut url = root.clone();
        url.set_query(Some(
            "$select=id,conversationId,parentFolderId,receivedDateTime,isDraft&changeType=created",
        ));
        url
    };
    let v = delta(c, &url).await?;
    let next = v["@odata.nextLink"].as_str();
    let following = next.or(v["@odata.deltaLink"].as_str()).ok_or_else(invalid_response)?;
    let mut page =
        Page { link: continuation(&root, following)?.into(), more: next.is_some(), messages: vec![] };
    let addr = c.row.account.as_ref().and_then(|a| a.email.as_deref()).unwrap_or_default();
    for value in v["value"].as_array().ok_or_else(invalid_response)? {
        if value.get("@removed").is_some() {
            continue;
        }
        let message_id = identifier(&value["id"])?;
        if value["parentFolderId"].as_str() != Some(id) || value["isDraft"].as_bool().is_none() {
            return Err(invalid_response());
        }
        if value["isDraft"] == true {
            continue;
        }
        // Graph's delivery time survives a move, unlike the message's folder-local ID.
        let received = value["receivedDateTime"]
            .as_str()
            .and_then(crate::adapters::rfc3339)
            .ok_or_else(invalid_response)?;
        if received <= after || seen(c, message_id)? {
            continue;
        }
        let thread = value["conversationId"].as_str().map(str::to_owned);
        match mime(c, message_id, addr, thread, true).await {
            Ok(Some(mut item)) => {
                item.meta["folder_ids"] = json!([id]);
                page.messages.push(item);
            }
            Ok(None) => {}
            Err(e) if e.code == Code::NotFound => {} // Removed between delta and the MIME read.
            Err(e) => return Err(e),
        }
    }
    Ok(page)
}

pub(super) async fn delta(c: &Conn, url: &Url) -> Result<Value> {
    c.bearer_json(|token| c.http().get(url.clone()).bearer_auth(token.expose()).header("Prefer", IMMUTABLE))
        .await
}

pub(super) fn seen(c: &Conn, id: &str) -> Result<bool> {
    c.ctx.read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM inbox_seen WHERE workspace_id=? AND source=? AND external_id=?)",
            chausar_kernel::rusqlite::params![c.row.workspace_id, crate::inbox::ingest::source(&c.row), id],
            |r| r.get(0),
        )?)
    })
}
