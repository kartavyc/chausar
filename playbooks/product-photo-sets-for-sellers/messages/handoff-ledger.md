---
id: handoff-ledger
title: Delivered product photo set ledger
channel: document
audience: client
purpose: Confirm the exact private transfer after the owner records its receipt.
subject: Delivered {{ fields.sku }} photos, revision {{ fields.progress.basis.revision }}
approval: always
variables: [fields]
---
# Product photo handoff for {{ fields.set_name }}

- Listing destination: {{ fields.marketplace }} / {{ fields.account_ref }} / {{ fields.category }}
- SKU and variant: {{ fields.sku }} / {{ fields.variant }}
- Package revision: {{ fields.progress.basis.revision }}
- Manifest fingerprint: `{{ fields.progress.basis.manifest.sha256 }}`
- Seller acceptance reference: {{ fields.progress.approval.reference }}
- Private transfer receipt: {{ fields.progress.delivery.reference }}

{{#each fields.progress.basis.shots}}
- {{ item.slot }} · `{{ item.name }}` · file version {{ item.version }} · SHA-256 `{{ item.sha256 }}`
{{/each}}

Keep this with the package you received. Use the files for the documented listing scope. If the marketplace rejects a file, send the exact filename and rejection message with the listing reference so we can check the category profile and the revision that was used.
