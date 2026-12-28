# Marketplace catalogue listing upload verification

The round B `merged27c` CLI returned `pass` for `playbook check --home "$CHAUSAR_HOME" --json --strict playbooks/marketplace-catalogue-listing-upload`. It ran against isolated temporary Chausar and Codex homes with `CHAUSAR_KEY=file` and `CHAUSAR_LIVE_CODEX_HOME` unset. All records and operator decisions were fictional. The only email went to the scenario's stand-in mailbox.

| Scenario | Passed assertions | Evidence |
| --- | ---: | --- |
| Silt | 55 | Imports the private manifest and recognizes its identical replay. Preflight clears a batch with two children and one standalone offer, including one update. Review pins the file hash and survives repeats without a second approval. The first report keeps pending, rejected and missing rows open. A later view identifies one active match and an exact price mismatch. Replayed, older, foreign and duplicate-row evidence does not advance the ledger. A missing row retains its marketplace ID, and a later conflicting ID stays a mismatch. A subsequent suppression reopens the active offer after handoff. Repeated billing produces one INR 4,250 draft. |
| Basting | 9 | The desk declines the unauthorized inquiry and sends nothing. The candidate holds a wrong-brand pending exemption, missing attributes, an unconfirmed HSN/GST pairing, an expired stock decision, price above MRP and insufficient image evidence. |
| Kite | 18 | An overlapping account batch blocks review. After retirement of the overlap, the wrong update ID, shared GTIN with leading zero padding, case-insensitive duplicate SKU and repeated variant combination still block the file. The owner withholds approval on the corrected candidate. A later approval clears the corrected candidate with a seller-verified exemption. Changed bytes invalidate the upload recheck and the original clearance stays available for audit. |

The final report recorded zero errors, warnings and blocked checks. The rendered intake, upload packet, result registers for processing, live evidence and suppression, invoice cover, and first reply were read. The [upload review](../../../../playbooks/marketplace-catalogue-listing-upload/samples/pilot-upload-review.md) and [mixed-result ledger](../../../../playbooks/marketplace-catalogue-listing-upload/samples/pilot-ledger.md) are copied from rendered workflow output.

## Stand-in correspondence

| Detail | Check output |
| --- | --- |
| Fictional recipient | kavya@threadmill-catalogue.example |
| Sender | con_catalogue |
| Scenario time | 16 December 2026 at 15:40 |
| Subject | Catalogue pilot for Threadmill Sample Cooperative |
| Prepared | Silt step 4, Find marketplace sellers who asked for a reply |
| Released | Silt step 6, explicit scenario approval of the waiting reply |

> Hello Kavya Rao,
>
> Thanks for asking Weft and Parcel Catalogue Desk about reviewing your marketplace catalogue.
>
> Which marketplace and product category would you like to start with? If there is already an upload problem, tell us the SKU and the wording the portal gave you. You can leave out account details and any customer information.
>
> We can review a small batch against your product master and the current category template. You'll see what needs fixing and which file your nominated uploader can review. After you share the platform ticket and listing evidence, we'll show where each SKU ended up.
>
> If you would prefer to end the conversation here, reply stop.
>
> Weft and Parcel Catalogue Desk

## Manual boundaries

The checks use normalized fictional files and stand-in seller evidence. The seller supplies and validates the current marketplace workbook, chooses authorized product declarations and tax inputs, and operates the portal. The desk compares the manifest with the workbook, captures the seller's written decision and verifies the recorded evidence. The desk owner delivers the register privately and issues the prepared invoice through Money. Portal permissions, authenticated template behaviour, file acceptance and public listing state require the seller's own checks.
