---
id: escalation-summary
title: Summary for the client's adviser
channel: email
audience: client
purpose: Everything about one invoice the client has decided to take further, for them to give their adviser. It states facts only.
subject: "Invoice {{ fields.number }}: summary for your adviser"
approval: always
variables: [fields, client, params, outreach, payments]
---
Hello {{ client.contact_name? }},

As you asked, here is what we hold about invoice {{ fields.number }}.

- Customer: {{ fields.debtor_name }}
- Invoice date: {{ fields.issued_on? }}
- Due date: {{ fields.due_on }}
- Amount: {{ fields.amount }}
- Purchase order or contract: {{ fields.po_reference? }}
- Delivery proof on file: {{#if fields.delivery_proof}}yes{{else}}no{{/if}}
- Reminders sent: {{ outreach.sent }}, the first on {{ date(outreach.first_sent_on) }} and the last on {{ date(outreach.last_sent_on) }}
- Still owed: {{ money(fields.outstanding) }}

Payments recorded:
{{#each payments}}- {{ date(item.fields.received_on) }}: {{ money(item.fields.amount) }}, reference {{ item.fields.reference? }}
{{/each}}{{#if len(payments) == 0}}- None.
{{/if}}
The full text of every reminder and reply is in your mailbox, in the thread with {{ fields.debtor_name }}.
{{#if client.udyam_registered}}
As a registered micro or small enterprise, you may be able to refer a delayed payment to the Micro and Small Enterprises Facilitation Council under the MSMED Act, 2006, through the government's MSME Samadhaan portal, samadhaan.msme.gov.in. Your adviser can tell you whether that suits this invoice and how to apply.
{{/if}}
We will send no more reminders about this invoice.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
