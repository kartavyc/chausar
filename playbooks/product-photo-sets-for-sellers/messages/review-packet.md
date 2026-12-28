---
id: review-packet
title: Exact product photo review packet
channel: document
audience: client
purpose: Give the seller the identity, order and exact fingerprints to review with the exports.
subject: Review {{ fields.sku }} photo set, revision {{ basis.revision }}
approval: always
variables: [fields, basis]
---
# Photo set review for {{ fields.set_name }}

| Item | Review record |
| --- | --- |
| Destination | {{ fields.marketplace }} / {{ fields.account_ref }} / {{ fields.category }} |
| Sellable SKU | {{ fields.sku }} |
| Variant and contents | {{ fields.variant }} |
| Catalogue revision | {{ fields.master_ref }} |
| Order and image profile | {{ fields.order_ref }} / {{ fields.profile_ref }} |
| Package revision | {{ basis.revision }} |
| Manifest fingerprint | `{{ basis.manifest.sha256 }}` |

Review these files in listing order with the originals or labelled sample to hand. Compare colour, shape, finish, branding, size and included pieces, especially if a second variant looks similar.

{{#each basis.shots}}
- **{{ item.slot }}** · {{ item.brief }} · `{{ item.name }}` ({{ item.width }} × {{ item.height }} px, file version {{ item.version }})
  SHA-256 `{{ item.sha256 }}`
{{/each}}

Reply through our agreed review channel quoting the SKU, package revision and manifest fingerprint. If a photo needs a change, name its slot and what differs from the actual item. If these are the files you want, please explicitly approve this exact revision for private handoff. We will bring any changed set back for review.
