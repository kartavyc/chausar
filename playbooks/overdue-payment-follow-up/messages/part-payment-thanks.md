---
id: part-payment-thanks
title: Thanks for a part payment
channel: email
audience: client_customer
purpose: Sent after a part payment is recorded, before any further reminder. It thanks the customer and quotes what is left.
subject: "Thank you: payment towards invoice {{ fields.number }}"
approval: always
variables: [fields, client]
---
{{#if client.tone == 'formal'}}Dear{{else}}Hello{{/if}} {{ fields.debtor_contact? }},

Thank you for your payment towards invoice {{ fields.number }} from {{ client.business_name }}. With it, {{ money(coalesce(fields.paid_before, 0) + coalesce(fields.paid_total, 0)) }} of {{ money(fields.amount) }} has been paid, and {{ money(fields.outstanding) }} is still owed.

If the rest is on its way, a reply with the date you expect to pay it would help us keep our records right.

{{#if client.tone == 'warm'}}Warm regards{{else}}Regards{{/if}},
{{ client.sender_name }}
{{ client.business_name }}
