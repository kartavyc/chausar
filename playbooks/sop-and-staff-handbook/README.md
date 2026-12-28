# SOP and staff handbook desk

This playbook helps an owner commission, review and hand over one editable staff edition per site. The edition has separate sections for observed routines and signed policy wording. The workspace retains the checked source ledger, staff walkthrough evidence, file revision and handover receipts.

## Set up the desk

Preview the folder and confirm the installation fingerprint, scope and sample outputs before activating it. Enter the quoted pack fee and the terms your accountant confirmed. Connect the desk's own email account only if using the permissioned inquiry routine. Handbook and staff evidence stays in a workspace accessible only to the assigned reviewers. Keep the actual staff code mapping and original signatures in the client's controlled system.

Log inbound messages and explicitly permissioned introductions as Handbook inquiries with one stable project key. Review the original request and the reply address when the routine asks. For a withdrawn request, clear the permission reference before moving it to Withdrawn. Use the resulting Staff handbook edition record to agree scope. For a separately commissioned edition, assign a unique project and edition code. Set the edition fee flag only on the original priced record and link the billed customer. Corrective reissues use a new edition code with the fee flag false.

## Prepare and review an edition

1. Move the scoped edition to Collecting. Record the dated scope reference, site, reading language, client policy approver, custodian, private route code, agreed procedure IDs and pseudonymous staff roster. Use the exact site label across the scope and ledger.
2. Check each original in private with its owner. A ledger entry carries an ID, kind, site, source revision, locator, verifier code, verification date and current status. Use an observation with its procedure ID for an SOP. For policy, enter the client approver code, policy approval reference, topic and exact approved staff-facing wording from the source. A qualified sign-off carries the exact policy source IDs and revisions it covers. See the [fictional edition fixture](fixtures/clocktower-edition.yaml) for the field shapes.
3. Enter each procedure's role code, trigger, ordered steps, completion check and exception. Have a different roster member rehearse the checklist with a witness. Record the date and proof code with the tested title, role, reading language, wording and observation revision. Repeat the walkthrough after changing any instruction.
4. Run `prepare-edition` with the record ID as `edition_id`. Open the private render output for review with the client. If a policy is missing, the run records the first gap on the edition. Ask the client policy owner to resolve that gap, then rerun the check.
5. Record the client's approval reference for the exact rendered words. Run `prepare-edition` again, compare its full text with that approval and choose **Seal this exact private copy**. It writes the editable Markdown file under `Staff handbooks/<project>/<edition>.md` and records the workspace file ID, path, version and SHA-256. The path is created only once. The approval snapshot retains the scoped evidence and the exact reviewed file identity.
6. If a file was created before a run was interrupted, rerun the edition review. The workflow can reuse an existing version-one file only when it matches the approved text. A conflicting archive or changed approval requires a successor edition. Keep the earlier records and tell the custodian which copy was superseded.

The default pack covers conduct, working hours, attendance, leave, pay administration, grievances, disciplinary process, safety reporting and data and devices. Working hours, leave, pay, grievances, discipline and safety each require specialist evidence for that exact policy revision. The checked fixture has two ordinary shift procedures and one short approved extract per topic. One release supports up to 20 procedures and 80 staff codes. The output uses single-line redacted wording per policy topic. Agree a separate scope for a larger engagement and arrange qualified review for applicable requirements.

## Hand over the correct copy

Run `record-edition-evidence` with `action: preview` and `edition_id`. Use the returned path, version and checksum to compare the download with the reviewed archive. Share that exact file privately with the named custodian through the route approved in scope. Keep a dated confirmation from the recipient.

Run the same workflow with `action: deliver` and a `proof` object containing `edition`, `sha256`, `route`, `recipient`, `ref` and `on` (date as `YYYY-MM-DD`). Compare the private proof with the edition before choosing **Record verified evidence**. A changed ledger, scope, approval or archive holds the handover.

After the custodian briefs the staff, use `action: acknowledge` with `proof: {edition, sha256, receipts}`. Each receipt has `staff`, `edition`, `ref` and `on`. Verify the source of each acknowledgement with the custodian. The record stays Delivered until the whole scoped roster is matched. Replaying the same verified proof leaves the tally unchanged. A receipt for a different edition, a mismatched staff code or reused evidence holds the batch. The weekly routine lists up to twenty editions that still need reconciliation. Compare a due record directly with the custodian before contacting anyone.

Chausar checks entered references and matches recorded approvals to the file. The service owner still verifies original sources, witnesses or reviews staff testing, verifies identities, reviews applicable policy with the client's adviser, handles private distribution and records acknowledgements. The sample output is Markdown. Any Word, PDF, printed or translated edition needs its own review and version check before handover.

## Money and review

After the handover month closes, run the playbook's billing action for the commissioned edition. Check the one-time draft against the written quote and private receipt, then decide whether to issue it in Money. At the first-month review, ask which instructions staff could find and follow, where review or acknowledgement stalled, and whether a new site or route needs a separately scoped edition. The dashboard tracks reviewed SOPs, evidence gaps, awaiting delivery and acknowledgement progress.

The [reviewed fictional edition](samples/clocktower-edition.md) is the workspace Markdown from the normal scenario. The check runs with fictional data and controlled test mail.
