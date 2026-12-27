---
id: check-payment
title: A customer says they paid
channel: email
audience: client
purpose: Asks the client to check their bank when a customer says an invoice is paid and no payment is recorded. Reminders on that invoice wait.
subject: "{{ fields.debtor_name }} says invoice {{ fields.number }} is paid"
approval: always
variables: [fields, client, params]
---
Hello {{ client.contact_name? }},

{{ fields.debtor_name }} has written to say that invoice {{ fields.number }} ({{ fields.amount }}, due {{ fields.due_on }}) is paid{{#if not empty(fields.said_paid_reference)}}, with the reference {{ fields.said_paid_reference }}{{/if}}. We have no record of that payment yet, so we have paused reminders on this invoice.

Could you check your bank and reply with the date and amount if it arrived? We will record it, and if it covers the invoice, close it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
