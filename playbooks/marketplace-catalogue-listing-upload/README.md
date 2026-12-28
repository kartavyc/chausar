# Marketplace catalogue listing upload

Review an Indian marketplace seller's proposed catalogue file and reconcile the resulting offers by exact seller SKU. Install the playbook in the desk workspace and set the fixed pilot fee, billing treatment and optional mailbox. Enable the inquiry routine only for seller-initiated replies. An owner approves the actual reply separately from its preparation.

## Prepare and approve an upload

1. Scope one seller, marketplace, account and category. Record the seller's accepted scope and fee, designated uploader, product master, current category template and dated seller listing baseline. For an additional account or category, open a separate batch. Finish or retire an overlapping batch for the same marketplace account before clearing another.
2. The seller supplies the official template and prepares the candidate workbook with the desk. They confirm brand and image usage, category eligibility, product declarations, tax mapping, price and inventory. Save the candidate in private **Files** and record its workspace-relative path on the draft batch. Take the SHA-256 from the file metadata, for example with `chausar call files.get '{"path":"catalogue/pilot.xlsx"}'` against the desk's local engine.
3. Save the normalized manifest described below as JSON in private **Files**. Run **Load a seller catalogue manifest** with the batch ID and manifest path. Run **Review a marketplace upload file** without an approval reference to get the ready packet or the specific blocking findings. Use **Revise** to return a held batch to draft, then reload the corrected manifest.
4. Compare the rendered packet with the actual workbook, including title and claims, control rows, current platform field mappings and image files or URLs. Read representative wording, plus every exceptional or restricted offer. Give the seller both the packet and candidate. Run the review again with the seller's written decision for those bytes, account and category. Confirm the owner's review question. Rerun it on the cleared record immediately before handover and check for the verified result. If the file, template, authority or reviewed data changed, stop and review a fresh batch.
5. The seller confirms the account, current template, baseline and stock before applying the exact fingerprinted candidate in their own portal. Keep the submission ticket, competing identifier details and error report. If the portal times out or might have accepted the upload, have the seller inspect the existing ticket and the current offers before deciding what to do.

## Reconcile and close the work

After the seller shares the ticket and dated report, collect the seller listing status and customer-view evidence for the exact SKU in that account. Save a normalized observation in private **Files**, then run **Reconcile a marketplace upload** and inspect the rendered ledger before confirming. Missing results remain unverified. Replaying an accepted observation leaves the ledger alone. An older capture, a different ticket, or duplicate or foreign rows cannot replace it. An offer omitted from a later observation retains its previously mapped listing ID. A subsequent suppression returns the offer to the open queue.

Share the reviewed ledger privately. Agree a specific next action and responsible person for every open SKU and put the seller's delivery reference and billable organisation on the batch. Use **Record the catalogue results handoff** to confirm delivery. Run **Draft the catalogue batch fee** once the handoff month closes. Review the accepted scope, fee, tax and draft in Money before issuing.

The dashboard counts sellable SKU rows per approved batch and shows the latest accepted observations. It is a view of work reviewed by the desk. The seller sets the submission timing and supplies any fresh platform evidence. The playbook supports one ticket per batch, complete variant families with at least two children, one file of up to 40 offers, and an extract of up to 400 relevant baseline entries. Separate corrections or resubmissions go through a fresh review. Keep superseded results and input files in the seller's evidence archive.

## Normalized manifest

Use text for all identifiers, including HSN and GTIN, to preserve leading zeros. Use integer paise for INR values and basis points for GST. Enter dates as `YYYY-MM-DD` in UTC. All values in the example are fictional. The full three-offer test mapping lives in [the Silt fixture](fixtures/silt.yaml).

```json
{
  "marketplace": "amazon",
  "account": "SILT-IND",
  "category": "KURTI-COTTON",
  "master": "SILT-MASTER-2",
  "template": "SILT-T17",
  "baseline_ref": "SILT-BASE-4",
  "file_sha256": "a3391fdb7fffc31fd53eb68980b9798b406e69e83013beb88c94c5e42d821682",
  "checked_on": "2026-12-16",
  "valid_through": "2026-12-22",
  "category_ref": "SILT-CAT-1",
  "tax_ref": "SILT-TAX-2",
  "label_ref": "SILT-PACK-2",
  "rules": {
    "title_limit": 110,
    "image_min": 1,
    "image_max": 4,
    "required_attributes": ["material"],
    "variant_axes": ["colour", "size"],
    "tax_pairs": {"6204": [500]}
  },
  "baseline": [{"sku": "SLT-01-L", "listing_id": "SLT-LIVE-42", "gtin": "8901234567883"}],
  "rows": [
    {
      "sku": "SLT-02",
      "action": "create",
      "title": "Silt Loom undyed cotton kurti",
      "brand": "Silt Loom",
      "gtin": "8901234567876",
      "attributes": {"material": "Cotton"},
      "hsn": "6204",
      "gst_bps": 500,
      "price_minor": 79900,
      "mrp_minor": 94900,
      "stock": 8,
      "stock_through": "2026-12-22",
      "images": ["SLT-02-FRONT", "SLT-02-LABEL"],
      "product_ref": "SLT-02-PACK",
      "rights_ref": "SILT-LOOM-RIGHTS-4",
      "media_check_ref": "SLT-02-MEDIA-2",
      "price_stock_ref": "SLT-02-PRICE-STOCK-3"
    }
  ]
}
```

The snippet illustrates the shape with one row. For a real file use the fingerprint of that exact file and include every sellable row. A create leaves out `listing_id`. An update supplies `listing_id` and matches its SKU and any known GTIN in the seller baseline. A child supplies `parent` and `options` with all the axes from the template. For example, `{"parent":"SLT-01","options":{"colour":"Teal","size":"M"}}`. Reserve the parent key for grouping. Keep complete families together.

For an eligible exempt offer omit `gtin` and add `exemption` with `ref`, `brand`, `account`, `marketplace`, `category`, `approved: true` and `valid_through`. These values reflect the seller's current portal approval. Take category and image constraints from the current category template and tax pairs from the seller's accountable person.

## Normalized seller observation

Use timestamps with an explicit UTC offset. The approval window and the seller-confirmed stock or exemption expiry apply to the original submission. Later evidence can be recorded against that submission. Use a distinct report reference for a new observation and include the relevant capture references. The accepted register records the normalized file path and revision as well.

```json
{
  "marketplace": "amazon",
  "account": "SILT-IND",
  "template": "SILT-T17",
  "file_sha256": "a3391fdb7fffc31fd53eb68980b9798b406e69e83013beb88c94c5e42d821682",
  "ticket": "SILT-UP-117",
  "submitted_at": "2026-12-17T02:10:00Z",
  "observed_at": "2026-12-17T03:00:00Z",
  "report_ref": "SILT-RESPONSE-2",
  "rows": [
    {
      "sku": "SLT-01-M",
      "status": "active",
      "listing_id": "SLT-NEW-41",
      "url": "https://seller-catalogue.example/offers/SLT-NEW-41",
      "evidence": "SILT-VIEW-41",
      "observed": {
        "title": "Silt Loom teal cotton kurti, M",
        "brand": "Silt Loom",
        "category": "KURTI-COTTON",
        "parent": "SLT-01",
        "options": {"colour": "Teal", "size": "M"},
        "price_minor": 79900,
        "stock": 8
      }
    },
    {
      "sku": "SLT-01-L",
      "status": "rejected",
      "listing_id": "SLT-LIVE-42",
      "evidence": "SILT-ERROR-42",
      "reason": "Category size chart needs the seller's approved attachment."
    }
  ]
}
```

Allowed reported statuses are `pending`, `rejected`, `suppressed` and `active`. Rejection and suppression need a reason and evidence. An active offer needs an ID, the dated status and storefront capture reference and the observed values. The optional storefront URL must be HTTPS. An omitted SKU is listed as unverified. Report paid promotions, cancelled uploads or portal support issues separately with the seller. The playbook performs no portal operations and leaves workbook creation and final byte-to-row comparison, marketplace evidence collection and tax or category decisions to the seller and desk owner.
