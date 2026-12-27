---
id: our-invoice
title: Newsletter edition invoice
channel: email
audience: client
purpose: Cover the issued invoice PDF for one completed edition.
subject: "Invoice {{ invoice.fields.number }} for {{ fields.label }}"
approval: always
variables: [fields, invoice, programme, params]
---
Hello {{ programme.contact_name }},

Attached is invoice {{ invoice.fields.number }} for {{ fields.label }}, issued on {{ date(invoice.fields.issue_date) }} and due on {{ date(invoice.fields.due_date) }}.

{{#each invoice.fields.lines}}- {{ item.description }}: {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
{{#if invoice.fields.tax > 0}}Subtotal before tax {{ money(invoice.fields.taxable) }}. GST {{ money(invoice.fields.tax) }}.
{{else}}No GST is added.
{{/if}}The total due is {{ money(invoice.fields.total) }}. Please quote the invoice number when paying. {{ params.payment_instructions }}

If the issue or charge looks wrong, reply to this email and I'll check it against your agreement and the campaign receipt.

{{ params.owner_name }}
{{ params.desk_name }}
