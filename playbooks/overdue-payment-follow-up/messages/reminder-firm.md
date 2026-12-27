---
id: reminder-firm
title: Reminder 2, asking for a date
channel: email
audience: client_customer
purpose: A short, direct second note asking for a payment date.
subject: "Payment date for invoice {{ fields.number }}"
approval: always
variables: [fields, client, outreach]
---
{{#if client.tone == 'formal'}}Dear{{else}}Hello{{/if}} {{ fields.debtor_contact? }},

We wrote on {{ date(outreach.last_sent_on) }} about invoice {{ fields.number }} from {{ client.business_name }}, which was due on {{ fields.due_on }}. {{ money(fields.outstanding) }} is still owed on it.

Could you let us know the date you plan to pay? If something about the invoice or the work needs to be put right first, please tell us what it is so it can be sorted out.

{{#if client.tone == 'warm'}}Warm regards{{else}}Regards{{/if}},
{{ client.sender_name }}
{{ client.business_name }}
