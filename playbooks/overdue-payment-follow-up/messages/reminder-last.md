---
id: reminder-last
title: Reminder 4, the last from us
channel: email
audience: client_customer
purpose: The last reminder in the ladder. It says plainly that this is the last one and that the client will decide the next step.
subject: "Invoice {{ fields.number }}: our last reminder"
approval: always
variables: [fields, client, outreach]
---
Dear {{ fields.debtor_contact? }},

This is our last reminder about invoice {{ fields.number }} from {{ client.business_name }}, due on {{ date(fields.due_on) }}. {{ money(fields.outstanding) }} is still owed. We have written {{ outreach.sent }} times before, most recently on {{ date(outreach.last_sent_on) }}.

We will send no more reminders. Any further step about this invoice will come from {{ client.business_name }} itself. If anything about this invoice is in question, or the payment has already been made, please reply with the details so the records can be put right.

Yours sincerely,
{{ client.sender_name }}
{{ client.business_name }}
