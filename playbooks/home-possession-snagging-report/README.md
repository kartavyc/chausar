# Home possession snagging report

Keep one room-by-room evidence register per flat. Review each dated visit, prepare a private client report, and verify a signed receipt for that exact revision. A reinspection marks what was fixed, what reappeared and what could not be rechecked. The register describes observed conditions and holds uncertain or safety-critical items for a qualified person.

## Set up and take the first case

1. Preview and install this playbook with the desk name, owner-chosen fee and accountant-confirmed tax answers. Connect a mailbox and activate the introduction routine only if you want it to queue replies. The service report, evidence index, receipts and invoice are private handoffs the owner controls.
2. Add a walkthrough introduction for someone who asked for a reply. Use the same request key for repeat introductions about the same buyer and flat. The routine queues one reply after consent review. If you are working offline, enter the possession engagement directly.
3. Open the flat engagement. Record the possession letter date and private locator, authorized access, named collector and any utility limits. Confirm the room plan and private evidence agreement with the buyer. Select a Customer record with the agreed billing name and address. Advance through Scope and Commission.
4. Create a single Snag register linked to the case and the same Customer. Paste the visit ledger into **Current dated walkthrough evidence JSON**. Run **Prepare the room-by-room report** with the register ID. Review the report against each photo pair and the evidence index.
5. Find the approved Markdown report and CSV index in **Files** under `Possession/<register-id>/<revision>/`. Screen the index separately before sharing any private file locators or photographer details. Share the approved report privately with the authorized buyer or representative and obtain their signed receipt for that revision. Any builder share needs separately recorded permission specifying the recipient and what may be shared. The cover note is available as a draft.
6. Run **Verify and record the signed handover** with the register ID and receipt JSON. Compare the retained signed document and authority to the workflow's receipt details before confirming. The buyer's receipt acknowledges delivery and exceptions. The buyer decides separately about accepting the keys, agreeing to repairs or appointing a professional.
7. If the buyer returns, move the signed register with `start_reinspection` and enter a later visit ledger. Use the same room, location, component and defect code with the last signed issue ID. Give the builder's update to the collector as context. The collector supplies fresh photos for a new status. A third report requires a dated extra-visit agreement. For an unsigned revision needing correction, use `return_for_correction` and prepare the corrected pack. Keep prior signed copies.

## What to enter

The commissioned **Fixed room inventory JSON** contains ordered rows such as `[{"id":"living","label":"Living room"}]`. Keep the plan stable across signed reports. Use lower-case keys with digits or hyphens where needed.

The **Current dated walkthrough evidence JSON** is an object with `visit_day`, `rooms`, `issues` and `photos`. See the synthetic fixtures for complete examples.

| Part | Fields |
| --- | --- |
| Visit | `visit_day` as the UTC date. For a third report include the accepted `extra_visit_ref`. A reinspection uses a later date. |
| Room | `id`, `status` (`seen`, `limited`, `unseen`), `overview` as the wide photo ID if observed, and `limit` when partially or wholly unobserved. Supply one row per planned room, including rooms with no snags. |
| Photo | `id`, `room`, `view` (`wide` or `close`), `by` for the photographer, `ref` as the private relative original locator, `sha256` as the lowercase digest of the original bytes, and `at` as the UTC capture time in `YYYY-MM-DDTHH:MM:SSZ` format. |
| Issue | `room`, precise `location`, `component` and `defect` as stable codes, `category` and `risk`, factual `note`, `result` (`present` or `fixed`), and separate `wide` and `close` photo IDs. For an existing issue include its signed `issue_id`. The workflow assigns new IDs. |
| Qualified resolution | For a held issue being recorded as fixed, include `qualified_review` with `reviewer`, `role`, private `ref`, dated `on` and `decision: "resolved"`. Verify what those records support before confirming the report. |

The category choices are `finishes`, `joinery`, `plumbing`, `glazing`, `electrical`, `structure`, `fire`, `gas`, `guarding` and `unknown`. Use `risk: "uncertain"` whenever the collector is unsure and `risk: "safety"` for a concern that needs a qualified safety assessment. Electrical, structure, fire, gas, guarding and unknown categories always route to qualified review. Do not combine unrelated defects just because they are near each other. The workflow blocks competing rows with the same location, component and defect and flags reused photo references or digests. The owner resolves differently worded duplicates.

The receipt JSON takes `revision`, `signer`, `role` (`buyer` or `authorized_representative`), `signed_on`, private `signed_ref`, the signed copy's `signed_sha256`, and `exceptions`. Include `authority_ref` for a representative. Copy every listed exception ID, including `room:<id>` and unresolved or unverified snag IDs, from the approved pack. The owner approval shows a separate referral list with the collector's private notes and evidence for each held item. See the receipt examples in the end-to-end scenario.

The built-in billing rule drafts the agreed baseline fee once after the signed baseline handover month has closed. Open **Bill the acknowledged baseline report** to review it. Verify the draft against the written quote and approve issue in Money. Handle any separately agreed extra visits as a distinct manual billing decision.

## Owner work and current limits

A person arranges site access, conducts or commissions the walkthrough, checks the actual photos against the supplied provenance, protects originals, sends consented shares, verifies signatures and professional authority, and tracks any builder response. The workflow validates the supplied photo manifest and checks the hashes of the saved report and index at handover. It does not inspect originals, establish a signer's identity or sign documents. It writes a Markdown report and an evidence CSV. Use the approved text if you need to prepare a PDF manually and have the signed receipt identify the approved revision.

One register supports 24 rooms, 60 distinct issues, 150 photo rows per visit and three report rounds on the same inventory. Longer engagements need a separately agreed scope. For consent withdrawal, withhold further communication and agree evidence custody with the buyer. The playbook grants no automatic access to photos, site records or signature services.
