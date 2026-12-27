---
id: dispute-to-client
title: A customer disputes an invoice
channel: email
audience: client
purpose: Tells the client, the day it arrives, that a customer disputes an invoice, in the customer's own words, and that reminders have stopped.
subject: "{{ fields.debtor_name }} disputes invoice {{ fields.number }}"
approval: always
variables: [fields, client, params]
---
Hello {{ client.contact_name? }},

{{ fields.debtor_name }} has replied about invoice {{ fields.number }} ({{ fields.amount }}, due {{ fields.due_on }}) and disputes it. In short, as we read it: {{ fields.dispute_note }}

Their reply is in your mailbox, in the thread about this invoice, in their own words.

We have stopped reminders on this invoice. Once you have spoken to them, please tell us whether it is settled and reminders should go on, or whether you would rather leave it.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
