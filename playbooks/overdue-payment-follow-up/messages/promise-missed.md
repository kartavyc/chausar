---
id: promise-missed
title: After a missed promise
channel: email
audience: client_customer
purpose: Sent the day after a promised payment date passes with money still owed. It asks for a new date and never says the customer did not reply.
subject: "Invoice {{ fields.number }}: a new payment date"
approval: always
variables: [fields, client]
---
{{#if client.tone == 'formal'}}Dear{{else}}Hello{{/if}} {{ fields.debtor_contact? }},

Thank you for letting us know that invoice {{ fields.number }} from {{ client.business_name }} would be paid by {{ fields.promise_date }}. The payment has not reached us yet, and {{ money(fields.outstanding) }} is still owed.

If it has been paid, please reply with the payment reference so we can match it. If the date has moved, could you tell us the new one?

{{#if client.tone == 'warm'}}Warm regards{{else}}Regards{{/if}},
{{ client.sender_name }}
{{ client.business_name }}
