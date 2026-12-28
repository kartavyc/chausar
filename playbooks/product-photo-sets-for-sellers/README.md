# Product photo sets for sellers

Use one **Variant photo set** per seller account, marketplace, sellable SKU and accepted order. The set runs from intake to visual review, seller approval and confirmed private handoff. Add the billing organisation before desk review so the payer stays part of the reviewed record version.

## First set in the desk

1. Record a photo enquiry only after a seller requests a reply. **Find requested photo set introductions** reads up to five pending enquiries and queues a first note in Outreach after the owner checks the invitation. Outreach requires approval before sending. To onboard directly, create the seller record, use **Assess**, confirm the nominated reviewer and catalog revision, then use **Engage**.
2. Create a variant set in **Intake**. Record the target marketplace, account and category, sellable child SKU, exact variant and included pieces, authorized catalogue master, private order reference and unique lower-case `set_key`. Record the accepted pre-tax set fee. Write any separate studio or courier work in the accepted order. Resolve duplicate active records before work proceeds.
3. Have the seller provide a labelled physical sample or authorized full-resolution originals. Preserve the original capture reference, rights scope and each frame's provenance. Confirm the listing policy with the seller in their own portal. Enter a source reference and `documented` rights status only after checking the written permissions and applicable releases. If permission is withdrawn, record `withdrawn` promptly and stop handling affected exports.
4. Save the agreed technical `profile` and ordered `shot_list` on the set. The profile takes `min_width`, `min_height` and `max_bytes` as positive integers, `formats` as `jpg` and/or `png`, `main_background` as `white`, `plain` or `any`, and `main_overlay_allowed` as a boolean. The shot list takes two to twelve `{slot, brief}` entries. Begin with `main`, then use distinct lower-case slots such as `back`, `detail`, `scale` or `pack`. Use the seller's verified numbers and visual constraints. Work outside this profile needs an explicitly different scope.
5. Stage every output in private workspace Files under `photo-sets/<set_key>/v1/`. Include exactly the listed image exports and `manifest.json`. Keep raw captures, the contract, colour references, QA reports and any client correspondence separately in private, restricted storage.

## Manifest and visual evidence

Copy these fields exactly from the set record into the manifest: `sku`, `variant`, `marketplace`, `account_ref`, `category`, `master_ref`, `order_ref`, `source_mode`, `source_ref`, `rights_ref`, `profile_ref`. Add numeric `revision`, the `qa_ref` to your signed QA record, and a `shots` array in the approved order. For every shot provide:

| Entries | How to fill them |
| --- | --- |
| `slot`, `file`, `format` | Exact slot and filename `<SKU>_<slot>.<format>`, with the agreed `jpg` or `png` extension. |
| `source_sku`, `source_variant`, `source_frame`, `rights_evidence` | Copy the source identity and point to the original frame and its documented usage permission. |
| `width`, `height`, `sha256` | Read the output pixel dimensions in an offline image inspector. Copy the fingerprint produced from the export bytes, for example with `shasum -a 256 <file>` or the file details in Chausar. |
| `edit` | Use `as_captured`, `crop_exposure` or `background_cleanup`, and record the actual operations in the QA evidence. |
| `background`, `overlay`, `claim_ref` | Report the observed background and a boolean for overlays. Any permitted overlay must carry a seller evidence reference supporting the factual claim. |

Use short references composed of letters, digits, `.`, `_`, `:`, `/` and `-` for evidence that the workflow validates. The workflow checks the recorded technical measurements and matches the stored sizes, file types, versions and fingerprints. The owner separately checks that the actual image decodes, opens at those dimensions and shows the documented product. Compare the originals or labelled sample with the exports at full view and full size, and use an appropriate reference for colour and scale. Review branding and contents, and inspect cutout edges, reflective surfaces and closures. Product generation, changing visible product details and hiding relevant defects are outside the service.

## Review and handoff

Run **Review and hand off a variant photo set** with the selected set record ID and package revision number.

| Action | Additional inputs and result |
| --- | --- |
| `review` | Run preflight and confirm the original-to-export and rights review at the owner question. Once the set enters **Reviewing**, share the output of **Render the precise set of files for review** and those exact preview exports privately with the authorized seller. |
| `correct` | Provide the currently reviewed revision and manifest fingerprint, a private correction evidence reference, the affected slot and a short reason. Use it while **Reviewing** or **Approved**. This opens **Correction** and supersedes any prior approval. |
| `approve` | Provide the revision, quoted manifest fingerprint and the seller's recorded approval reference. Check the actual decision from the named seller through the agreed private channel. Confirm the owner question to enter **Approved**. |
| `release` | Supply the approved revision and manifest fingerprint. Only act on the run that reached **Use only the approved file list for private transfer**. Retrieve the stated file revisions and compare their fingerprints immediately before the private transfer. |
| `deliver` | Provide the approved revision, quoted fingerprint and attributable transfer receipt. Verify the recipient, exact revisions and completed receipt. After confirmation the set enters **Delivered** and the workflow renders its private ledger. |

A correction uses the next revision folder and a fresh QA reference. Add `resolves` to its manifest with `reference` from the correction record, `slot` and a short `note`. Replace the named slot with corrected bytes and copy the other slots unchanged. Keep the preceding folder available for audit. A change to catalogue identity, authorized scope, category profile or the agreed shots needs a newly scoped set. A later marketplace rejection stays tied to the actual delivered set and its seller-provided rejection evidence.

The owner arranges capture, physical sample handling, editing, real pixel inspection, collection of permission and seller decisions, and private file transfer. The workflow validates local records and prepares documents. It cannot authenticate permissions or receipts, do a visual inspection, run the seller portal or control outgoing bytes on a manual channel. The file and record rechecks run after each owner decision, but the final transfer is a separate manual action. If a run stops between saving the evidence and moving the stage, inspect the failed step and the set history. When `progress.phase` differs from the stage, the owner can complete the pending guarded move only after checking the staged evidence and confirming that the current record version is one below `progress.at_version`. Use `playbooks.move` with the event from the failed move step. If the evidence or version changed, retire the set and reopen the work under a fresh scope. If the seller already received the files, recover the receipt from the same transfer before closing the record.

## Billing and quality review

Use **Draft the delivered photo set fee** after the handoff month ends. Chausar's once-per-record automatic billing rule uses the last closed month. If the order needs an earlier bill, handle it in Money and reconcile the manual invoice before running the automated draft. The workflow compares the previewed fee and billed party with the approved scope before drafting. Review the accepted order and tax treatment before issuing. Test quotes and estimates are illustrative. Replace estimated edit, review and correction minutes with timed pilots, and budget any actual studio or return transport separately.

The **Variant photo desk** shows sets awaiting review, held for correction, awaiting a receipt and delivered. Use the intake and correction queues to trace recurring light, colour, sample tracking or source-rights problems back to the next shot brief.
