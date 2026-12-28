---
id: pack-offer
title: Scope and price for one property pack
channel: email
audience: client
purpose: Quote a requested residential listing pack.
subject: "One residential listing pack for {{ fields.office_name }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name }},

For one residential resale or rental, we can prepare English portal and share-card copy, an ordered set of references and captions for your cleared photos, and briefs for one-page and four-page brochures. When you have a cleared, dimensioned source plan, we also include a redraw brief for an illustrative plan. The private fact sheet shows where the details came from.

The service fee for one accepted listing is {{ money(params.pack_fee) }}.{{#if params.tax_treatment != 'none'}} GST of {{ params.tax_rate }} percent is added to it.{{else}} No GST is added.{{/if}} One consolidated correction is included before acceptance. Payment is due {{ params.payment_days }} days after invoice issue.

This scope covers the words and production brief. Your team handles final exports, proofing and portal posting. Once you confirm who will approve the pack and where it will be used, we can agree a review date based on the files and clearances available.

Regards,
{{ params.desk_name }}
