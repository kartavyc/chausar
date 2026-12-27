---
id: decision-needed
title: Reminders used up
channel: email
audience: client
purpose: Tells the client that an invoice has had every reminder and nothing more will be sent, and asks what they want to do.
subject: "Invoice {{ fields.number }}: all reminders sent"
approval: always
variables: [fields, client, params, outreach]
---
Hello {{ client.contact_name? }},

Invoice {{ fields.number }} to {{ fields.debtor_name }} has had all {{ outreach.sent }} of its reminders, the last on {{ date(outreach.last_sent_on) }}. {{ money(fields.outstanding) }} is still owed, and we will send nothing more about it.

Would you like to take it further with your adviser, or leave it? If you want to take it further, we will send you a summary of the invoice, every reminder and every payment for them.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
