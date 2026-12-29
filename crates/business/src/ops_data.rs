//! Import, export and privacy operations.

use crate::csvio::{self, Exported, ImportInput, ImportResult};
use crate::privacy::{self, Subject};
use crate::query::Query;
use chausar_kernel::Forgotten;
use chausar_kernel::{Ctx, Effect, Op, Setup};
use serde_json::Value;

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::write("objects.import", "Import records from CSV").facts_in(crate::says::of("objects.import"))
            .describe("Maps columns to fields (guessed from headers unless given). With preview nothing is saved: you see the mapping, sample rows and problems. Bad rows are skipped and listed.")
            .ready(|c, v| async move {
                let i: ImportInput = chausar_kernel::op::parse(v)?;
                if !i.preview {
                    crate::crm::check_create(&c, &i.type_)?;
                }
                Ok(())
            }),
        |c: Ctx, i: ImportInput| async move {
            if !i.preview {
                crate::crm::check_create(&c, &i.type_)?;
            }
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            let out: ImportResult = c.write(|tx| {
                let t = crate::types::get(tx, &ws, &i.type_)?;
                let out = csvio::import(tx, &ws, i)?;
                for id in &out.created {
                    let o = crate::objects::get(tx, &ws, id, false, false, now)?;
                    crate::ops_objects::crm_guard::imported(&c, tx, &ws, &t, &o.fields)?;
                    crate::writers::check(&c.actor, &t, &o.fields, true)?;
                }
                Ok(out)
            })?;
            Ok(out)
        },
    );
    o.add(
        Op::read("objects.export", "Export records as CSV")
            .facts_in(crate::says::of("objects.export"))
            .describe("Exports the rows of any query, up to 50,000."),
        |c: Ctx, q: Query| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            let out: Exported = c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let hidden = crate::crm::access::hidden(
                    &c,
                    &snapshot,
                    &ws,
                    &q.type_,
                    &["objects.get", "objects.query", "objects.export"],
                )?;
                csvio::export_visible(&snapshot, &ws, q, now, &hidden)
            })?;
            Ok(out)
        },
    );
    o.add(
        Op::read("privacy.export", "Everything about one person")
            .facts_in(crate::says::of("privacy.export"))
            .owners_yes("It puts everything kept about one person in one place.")
            .describe("Everything Chausar holds about a person in this workspace, found as privacy.forget finds them (email, phone or record id): their records with full history, linked records, messages with them, what is left out on purpose and why, and the parts not looked at yet."),
        |c: Ctx, i: Subject| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            let out: Value = c.read(|db| {
                let start = privacy::who(db, &ws, &i.subject)?;
                let found = c.k.recognise(db, &start)?;
                privacy::check_visible_subject(db, &found)?;
                Ok(privacy::file(&i.subject, now, c.k.held(db, &found)?))
            })?;
            Ok(out)
        },
    );
    o.add(
        Op::read("privacy.forget_preview", "See what forgetting a person removes")
            .facts_in(crate::says::of("privacy.forget_preview"))
            .describe("Everything that would be recognised as this person and removed by privacy.forget, across every module: records, addresses, chat accounts and published copies. Show it to the owner before they confirm."),
        |c: Ctx, i: Subject| async move {
            let ws = c.workspace()?.to_string();
            let out: privacy::ForgetPreview = c.read(|db| {
                let start = privacy::who(db, &ws, &i.subject)?;
                let found = c.k.recognise(db, &start)?;
                if c.bound() {
                    let mut merged = db.prepare_cached(
                        "SELECT 1 FROM objects WHERE workspace_id=? AND id=? AND merged_into IS NOT NULL",
                    )?;
                    for id in found.ids() {
                        if merged.exists([ws.as_str(), id])? {
                            return Err(chausar_kernel::Error::not_found("person", &i.subject));
                        }
                    }
                }
                privacy::preview(db, found)
            })?;
            Ok(out)
        },
    );
    o.add(
        Op::new(Effect::Delete, "privacy.forget", "Forget a person")
            .facts_in(crate::says::of("privacy.forget"))
            .shows_or(crate::yes::forget)
            .describe("Removes a person from every module at once: their records, history, search, links, snapshots and what events, approvals and receipts said about them. Issued invoices and credit notes keep the original billing details saved at issue. Standalone receipts keep the payer's name. They stay on the do-not-contact list as a one-way fingerprint. Earlier backups still hold them until they roll off."),
        |c: Ctx, i: Subject| async move {
            let ws = c.workspace()?.to_string();
            let who = c.read(|db| privacy::who(db, &ws, &i.subject))?;
            // In the transaction that clears: exactly what the owner's yes was tied to.
            let agreed = c.agreed()?;
            let k = c.k.clone();
            let out: Forgotten = c.k.forget_held(&c.actor.to_string(), &who, |tx, f| {
                let now = crate::yes::forgotten(&k, tx, f)?;
                chausar_kernel::shown::hold_to_all(agreed.as_ref(), "Forgotten for good", &now)
            })?;
            Ok(out)
        },
    );
}
