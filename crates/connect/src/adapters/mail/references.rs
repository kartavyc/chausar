//! Keep the filed message ID and original coordinates stable. A provider-backed receipt is
//! the evidence for using a different folder and UID in a later mailbox action.

use super::{
    organize::{Source, changed, number, source},
    *,
};
use crate::connection::Connection;
use chausar_kernel::{
    external::{self, ReceiptState},
    rusqlite::{Connection as Db, params},
};

#[derive(Deserialize, JsonSchema)]
pub(super) struct Location {
    message_id: String,
}

fn pending(id: String) -> Error {
    Error::conflict("This email's current mail folder could not be verified.")
        .recovery("Check the original mailbox and the receipt in Activity.")
        .data(json!({"receipt_id": id}))
}

fn assign(source: &mut Source, folder: &str, coordinates: &str) -> Result<()> {
    let (v, u) = coordinates.split_once(':').ok_or_else(changed)?;
    source.validity = number(v).ok_or_else(changed)?;
    source.uid = number(u).ok_or_else(changed)?;
    if !folders::valid_id(folder) || folder.eq_ignore_ascii_case("INBOX") {
        return Err(changed());
    }
    source.folder = Some(folder.to_owned());
    Ok(())
}

pub(super) fn resolve(db: &Db, ws: &str, row: &Connection, id: &str) -> Result<Source> {
    let mut current = source(db, ws, row, id)?;
    let mut since = db.query_row(
        "SELECT received_at FROM inbox_messages WHERE workspace_id=? AND id=?",
        params![ws, id],
        |r| r.get::<_, i64>(0),
    )?;
    let mut ordinal = 0_i64;
    if current.folder.is_none() {
        let mut moves = db.prepare(
            "SELECT r.id, r.created_at, r.rowid FROM receipts r WHERE r.workspace_id=? AND r.tool='mail.move'
             AND r.state IN ('sending','uncertain','confirmed')
             AND json_extract(r.request,'$.connection_id')=?
             AND EXISTS (SELECT 1 FROM json_each(r.request,'$.message_ids') WHERE value=?)",
        )?;
        let mut moves = moves.query(params![ws, row.id, id])?;
        if let Some(movement) = moves.next()? {
            let receipt = external::get(db, &movement.get::<_, String>(0)?)?;
            since = movement.get(1)?;
            ordinal = movement.get(2)?;
            if receipt.state != ReceiptState::Confirmed
                || !super::move_inbox::proves_original(db, row, &receipt.request).unwrap_or(false)
            {
                return Err(pending(receipt.id));
            }
            let look_up = || -> Option<(&str, &str)> {
                let proof = receipt.response.as_ref()?;
                let dest = proof["destination"].as_str()?;
                if receipt.request["destination"].as_str()? != dest {
                    return None;
                }
                let mut items =
                    proof["moved"].as_array()?.iter().filter(|item| item["message_id"].as_str() == Some(id));
                let coordinates = items.next()?["external_id"].as_str()?;
                items.next().is_none().then_some((dest, coordinates))
            };
            let (folder, coordinates) = look_up().ok_or_else(|| pending(receipt.id.clone()))?;
            if moves.next()?.is_some() {
                return Err(pending(receipt.id));
            }
            assign(&mut current, folder, coordinates)?;
        }
    }

    if current.folder.is_some() {
        let mut renames = db.prepare(
            "SELECT id FROM receipts WHERE workspace_id=? AND tool=?
             AND (created_at>? OR (created_at=? AND rowid>?)) AND state IN ('sending','uncertain','confirmed')
             AND json_extract(request,'$.connection_id')=? AND json_extract(request,'$.binding')=?
             AND json_extract(request,'$.source') IS NOT NULL ORDER BY created_at, rowid",
        )?;
        let binding = email::binding(row);
        let renames = renames.query_map(
            params![ws, super::folder_management::CHANGE, since, since, ordinal, row.id, binding],
            |r| r.get::<_, String>(0),
        )?;
        for renamed in renames {
            let receipt = external::get(db, &renamed?)?;
            if receipt.request["source"].as_str() != current.folder.as_deref() {
                continue;
            }
            if receipt.state == ReceiptState::Confirmed && receipt.request["change"]["kind"] == "delete" {
                // A new folder at the same path cannot inherit the old message's coordinates.
                return Err(changed());
            }
            let Some(proof) = receipt.response.as_ref().filter(|_| receipt.state == ReceiptState::Confirmed)
            else {
                return Err(pending(receipt.id));
            };
            if proof["source"].as_str() != current.folder.as_deref()
                || proof["source_uid_validity"].as_u64() != Some(current.validity.into())
                || proof["preserved"] != true
            {
                return Err(pending(receipt.id));
            }
            let dest = proof["destination"]
                .as_str()
                .filter(|d| receipt.request["destination"].as_str() == Some(d))
                .ok_or_else(|| pending(receipt.id.clone()))?;
            let coordinates = format!("{}:{}", current.validity, current.uid);
            assign(&mut current, dest, &coordinates)?;
        }
    }
    Ok(current)
}

pub(super) fn reference(row: &Connection, source: &Source) -> String {
    crate::content_hash(&json!([email::binding(row), source]))
}

pub(super) fn locate(c: &Conn, input: Location) -> Result<Value> {
    let row = organize::current_account(c)?;
    let ws = c.ctx.workspace()?;
    let source = c.ctx.read(|db| {
        let source = resolve(db, ws, &row, &input.message_id)?;
        let filed = crate::inbox::message(db, ws, &input.message_id)?;
        // A confirmed MOVE or RENAME has separate evidence. Otherwise never
        // offer coordinates that a more recent poll has already invalidated.
        if filed.meta["approval_mailbox"].is_string()
            && filed.meta["folder_ids"][0] == source.folder.as_deref().unwrap_or("INBOX")
            && !folders::current_arrival(db, &row, &filed)?
        {
            return Err(changed());
        }
        Ok(source)
    })?;
    Ok(json!({
        "connection_id": row.id, "message_id": source.item.id, "folder": source.folder,
        "external_id": format!("{}:{}", source.validity, source.uid), "reference": reference(&row, &source)
    }))
}
