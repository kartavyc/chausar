---
id: our-invoice
title: Our invoice to a client
channel: email
audience: client
purpose: The covering note for the desk's monthly invoice, written from the issued invoice (its number, date and due date), listing every line and every payment the share was worked out from. It cannot be written before the invoice is issued, it goes with the invoice's PDF attached, and it goes once you have approved it.
subject: "Invoice {{ invoice.fields.number }} from {{ params.business_name }} for {{ month(bill.period) }}"
approval: always
variables: [fields, params, bill, invoice, payments, metrics]
---
Hello {{ fields.contact_name? }},

Here is invoice {{ invoice.fields.number }}, dated {{ date(invoice.fields.issue_date) }}, for {{ month(bill.period) }}. It is due on {{ date(invoice.fields.due_date) }}.

{{#each invoice.fields.lines}}- {{ item.description }}, {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
Amount{{#if invoice.fields.tax > 0}} before GST{{/if}}: {{ money(invoice.fields.taxable) }}
{{#if invoice.fields.tax > 0}}GST, charged as {{#if invoice.fields.tax_treatment == 'igst'}}IGST{{else}}CGST and SGST{{/if}}: {{ money(invoice.fields.tax) }}
{{else}}No GST is added to this invoice.
{{/if}}Total to pay: {{ money(invoice.fields.total) }}
{{#if len(payments) > 0}}
The share is worked out from {{ money(metrics.collected_after_reminders) }} your customers paid in the month on invoices after our first reminder about them was sent:

{{#each payments}}- {{ date(item.fields.received_on) }}: {{ money(item.fields.amount) }}, reference {{ item.fields.reference? }}
{{/each}}
Payments made before our first reminder, and anything already paid when your list reached us, are not counted. If any of these should not be, please tell us and we will correct the invoice.
{{/if}}
The invoice itself is attached to this email as a PDF.

Please pay to: {{ params.payment_details }}, quoting {{ invoice.fields.number }}.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
