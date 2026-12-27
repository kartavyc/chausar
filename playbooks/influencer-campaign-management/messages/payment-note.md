---
id: payment-note
title: "A payment has been made"
channel: email
audience: prospect
purpose: "Tells the creator a payment has been made, with its date and bank reference, once the owner has recorded it, so no creator has to ask."
subject: "Payment for {{ campaign.name }}"
approval: always
variables: [fields, params, campaign, creator, payments]
---
Hello {{ creator.name? }},

{{#each payments}}We have paid {{ money(item.fields.amount) }} for {{ campaign.name }}, the {{ item.fields.kind }} part of your fee, on {{ date(item.fields.paid_on) }}. The bank reference is {{ item.fields.reference }}.
{{/each}}
If it has not reached you, or the amount looks wrong, reply to this thread and we will look at it the same day.

Regards,
{{ params.owner_name }}
{{ params.business_name }}

If you would rather not hear from us, reply "stop".
