---
id: upload-review
title: Upload file and offer review
channel: document
audience: client
purpose: Compare the prepared file, exact seller scope and intended offer changes before upload.
subject: "Review {{ fields.batch_name }}"
approval: always
variables: [fields, rows, sha256, file_version, window]
---
# Marketplace batch review

| Scope | Reviewed value |
| --- | --- |
| Marketplace and account | {{ fields.marketplace }} / {{ fields.account_ref }} |
| Category | {{ fields.category }} |
| Product master | {{ fields.master_ref }} |
| Current category template | {{ fields.template_ref }} |
| Seller listing baseline | {{ fields.baseline_ref }} |
| Candidate in private Files | {{ fields.upload_path }} (revision {{ file_version }}) |
| SHA-256 fingerprint | {{ sha256 }} |
| Review valid through (UTC) | {{ window }} |

## Offers for review

{{#each rows}}
### {{ item.sku }} · {{ item.action }}

- Title and brand: {{ item.title }} / {{ item.brand }}
- Existing listing ID: {{#if item.listing_id}}{{ item.listing_id }}{{else}}None assigned for this creation{{/if}}
- GTIN or exemption reference: {{ item.identifier }}
- Variant: {{ item.variant }}
- Category attributes: {{ item.attributes }}
- HSN and seller-confirmed GST (basis points): {{ item.hsn }} / {{ item.gst_bps }}
- Selling price and MRP (INR paise): {{ item.price_minor }} / {{ item.mrp_minor }}
- Stock: {{ item.stock }}
- Image references: {{ item.images }}
- Product, rights, media and price/stock evidence: {{ item.evidence }}
{{/each}}

Compare every offer and any parent control row to the portal workbook. Read representative rows for content quality and review every restricted or exceptional SKU individually. Return the exact revision for another review if any values, file bytes, template or target account change.

The named seller-side operator can submit the reviewed revision through the current category template after the desk records approval. Keep the original upload ticket. If processing is unclear, consult the ticket before considering any new upload.
