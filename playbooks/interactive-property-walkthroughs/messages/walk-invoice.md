---
id: walk-invoice
title: Our invoice for a walkthrough
channel: email
audience: client
purpose: The covering note for a half of a walkthrough's price, written from the issued invoice and carrying its PDF.
subject: "{{ params.business_name }}: invoice {{ invoice.fields.number }}, walkthrough of {{ fields.ref }}"
approval: always
variables: [fields, params, bill, invoice, client]
---
Hello {{ client.contact_name? }},

Invoice {{ invoice.fields.number }} of {{ date(invoice.fields.issue_date) }} is attached, for the walkthrough of {{ fields.configuration? }} in {{ fields.locality }}. Please pay it by {{ date(invoice.fields.due_date) }}.

{{#each invoice.fields.lines}}- {{ item.description }}: {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
{{#if invoice.fields.tax > 0}}GST: {{ money(invoice.fields.tax) }}
{{else}}No GST is charged on it.
{{/if}}In all: {{ money(invoice.fields.total) }}, to {{ params.payment_details }}, quoting {{ invoice.fields.number }}.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
