---
id: reminder-formal
title: Reminder 3, formal
channel: email
audience: client_customer
purpose: A formal third note to the customer's accounts team. For Udyam-registered clients it says once, in neutral words, that the agreed payment period has passed.
subject: "Invoice {{ fields.number }}: {{ money(fields.outstanding) }} outstanding"
approval: always
variables: [fields, client]
---
Dear {{ fields.debtor_contact? }},

Invoice {{ fields.number }} from {{ client.business_name }} fell due on {{ fields.due_on }} and is now {{ fields.days_overdue }} days past that date. {{ money(fields.outstanding) }} remains outstanding.{{#if client.udyam_registered}} {{ client.business_name }} is registered as a micro or small enterprise, and the payment period agreed for this invoice has passed.{{/if}}

Please arrange payment, or let us know by return when it will be made, and send the payment reference so we can match it. If anything about the invoice is in question, please tell us now.

Yours sincerely,
{{ client.sender_name }}
{{ client.business_name }}
