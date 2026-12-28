---
id: buyer-quote
title: Itemised quote from the shop
channel: email
audience: client_customer
purpose: Give the existing enquirer one fully priced version and its acceptance conditions.
subject: "Quote {{ fields.edition_ref }} | {{ job.job_ref }}"
approval: always
variables: [fields, job, pricing, shop]
---
Hello {{ job.buyer_name }},

Here is {{ shop.shop_name }}'s quote {{ fields.edition_ref }} for {{ job.job_ref }}.

{{#if fields.edition_no > 1}}Use this edition in place of earlier quotes if you decide to order. Change in this edition: {{ fields.changed }}

{{/if}}Included work and assumptions
{{ fields.scope }}

Exclusions
{{ fields.exclusions }}

Itemised price in INR
{{ pricing.lines }}
Subtotal before GST: {{ pricing.subtotal }}
GST at {{ pricing.tax_rate }}%: {{ pricing.tax }}
Total including GST: {{ pricing.total }}

Valid through {{ fields.valid_through }}, India time. Ask us to review the price again after that date or if the quantity, finish or site conditions change.

Payment terms
{{ fields.terms }}

Please reply with {{ fields.edition_ref }} to confirm receipt or to tell us what needs changing. We will confirm any order and its work schedule separately.

{{ shop.shop_name }}
