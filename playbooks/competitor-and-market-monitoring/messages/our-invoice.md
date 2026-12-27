---
id: our-invoice
title: Our invoice to a client
channel: email
audience: client
purpose: The covering note for the desk's monthly invoice, written from the issued invoice (its number, date and due date) and listing every line. It cannot be written before the invoice is issued, it carries the invoice's PDF, and it goes once you have approved it.
subject: "{{ params.business_name }}: invoice {{ invoice.fields.number }}, competitor brief for {{ month(bill.period) }}"
approval: always
variables: [fields, params, bill, invoice]
---
Hello {{ fields.contact_name? }},

Our invoice {{ invoice.fields.number }} is attached as a PDF. It is for the monthly brief on the rivals of {{ fields.business_name }}, covering {{ month(bill.period) }}. Its date is {{ date(invoice.fields.issue_date) }} and the payment falls due on {{ date(invoice.fields.due_date) }}.

Line by line:
{{#each invoice.fields.lines}}- {{ item.description }}: {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
{{#if invoice.fields.tax > 0}}Before tax the amount is {{ money(invoice.fields.taxable) }}. The GST on it ({{#if invoice.fields.tax_treatment == 'igst'}}IGST{{else}}CGST and SGST{{/if}}) is {{ money(invoice.fields.tax) }}.
{{else}}No GST has been added.
{{/if}}The total to pay is {{ money(invoice.fields.total) }}.

To pay, use {{ params.payment_details }}, and put {{ invoice.fields.number }} in the reference so the payment can be matched to this invoice.

If any line seems off to you, reply and we will go through it with you.

Thank you,
{{ params.owner_name }}
{{ params.business_name }}
