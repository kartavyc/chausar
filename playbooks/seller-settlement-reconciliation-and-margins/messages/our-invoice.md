---
id: our-invoice
title: Our invoice to a seller
channel: email
audience: client
purpose: The covering note for the desk's monthly invoice, listing every line and every recovery the share was worked out from. It goes once you have issued the invoice and approved the note.
subject: "Invoice {{ invoice.fields.number }} from {{ params.business_name }} for {{ month(bill.period) }}"
approval: always
variables: [fields, params, bill, invoice, payments, metrics]
---
Hello {{ fields.contact_name? }},

Invoice {{ invoice.fields.number }} is dated {{ date(invoice.fields.issue_date) }}, covers {{ month(bill.period) }}, and is due on {{ date(invoice.fields.due_date) }}.

{{#each invoice.fields.lines}}- {{ item.description }}: {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
Before GST: {{ money(invoice.fields.taxable) }}
{{#if invoice.fields.tax > 0}}GST, charged as {{#if invoice.fields.tax_treatment == 'igst'}}IGST{{else}}CGST and SGST{{/if}}: {{ money(invoice.fields.tax) }}
{{/if}}Total to pay: {{ money(invoice.fields.total) }}
{{#if len(payments) > 0}}
The share on the invoice comes from {{ money(metrics.recovered_in_period) }} that came back to you in the month on findings we listed:

{{#each payments}}- {{ date(item.fields.recovered_on) }}: {{ money(item.fields.recovered_amount) }} on {{ item.fields.headline }}, reference {{ item.fields.recovery_reference? }}
{{/each}}
Only money recorded with a reference is counted. If one of these should not be, tell us and we will correct the invoice.
{{/if}}
The invoice itself is attached as a PDF.

Please pay to {{ params.payment_details }} and quote {{ invoice.fields.number }}.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
