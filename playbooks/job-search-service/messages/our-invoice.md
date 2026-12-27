---
id: our-invoice
title: Our invoice
channel: email
audience: client
purpose: The note that goes with the invoice, written from the issued invoice, with its PDF attached.
subject: "Invoice {{ invoice.fields.number }} from {{ params.business_name }}"
approval: always
variables: [fields, params, invoice]
---
Hello {{ fields.name }},

Here is invoice {{ invoice.fields.number }} of {{ date(invoice.fields.issue_date) }}, for the fee you agreed to on {{ date(fields.fee_agreed_on) }}.

{{#if invoice.fields.tax > 0}}Before GST: {{ money(invoice.fields.taxable) }}
GST: {{ money(invoice.fields.tax) }}
{{/if}}To pay: {{ money(invoice.fields.total) }}, by {{ date(invoice.fields.due_date) }}.

Please pay to: {{ params.payment_details }}. Quote {{ invoice.fields.number }}.

Pay only to these details. If you get a message from anybody with other details, do not pay, and call me.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
