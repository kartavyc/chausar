---
id: our-invoice
title: Our invoice to a practice
channel: email
audience: client
purpose: The covering note for the desk's monthly invoice, written from the issued invoice (its number, date and due date) and listing every line. It cannot be written before the invoice is issued, it carries the invoice's PDF, and it goes once you have approved it.
subject: "{{ params.business_name }}: invoice {{ invoice.fields.number }}, reminders in {{ month(bill.period) }}"
approval: always
variables: [fields, params, bill, invoice]
---
Hello {{ fields.contact_name? }},

Here is invoice {{ invoice.fields.number }} for reminding your clients in {{ month(bill.period) }}, dated {{ date(invoice.fields.issue_date) }}. It is due on {{ date(invoice.fields.due_date) }}.

What it covers:
{{#each invoice.fields.lines}}- {{ money(item.unit_minor * item.qty / 100) }} for {{ item.description }}
{{/each}}
{{#if invoice.fields.tax > 0}}Before GST: {{ money(invoice.fields.taxable) }}
GST ({{#if invoice.fields.tax_treatment == 'igst'}}IGST{{else}}CGST and SGST{{/if}}): {{ money(invoice.fields.tax) }}
{{else}}There is no GST on this invoice.
{{/if}}To pay: {{ money(invoice.fields.total) }}

You will find the invoice attached as a PDF.

You can pay to {{ params.payment_details }}. Please write {{ invoice.fields.number }} as the reference.

With thanks,
{{ params.owner_name }}
{{ params.business_name }}
