---
id: our-invoice
title: Our invoice to a client
channel: email
audience: client
purpose: The covering note for the desk's monthly invoice, written from the issued invoice (its number, date and due date), listing every line and each month whose invoices were counted. It cannot be written before the invoice is issued, it goes with the invoice's PDF attached, and it goes once you have approved it.
subject: "Invoice {{ invoice.fields.number }} from {{ params.business_name }} for {{ month(bill.period) }}"
approval: always
variables: [fields, params, bill, invoice, counted]
---
Hello {{ fields.contact_name? }},

Our invoice {{ invoice.fields.number }} for {{ month(bill.period) }} is attached as a PDF. It is dated {{ date(invoice.fields.issue_date) }} and payable by {{ date(invoice.fields.due_date) }}.

What it charges:
{{#each invoice.fields.lines}}- {{ money(item.unit_minor * item.qty / 100) }} for {{ item.description }}
{{/each}}
{{#if invoice.fields.tax > 0}}Taxable amount {{ money(invoice.fields.taxable) }}, with {{#if invoice.fields.tax_treatment == 'igst'}}IGST{{else}}CGST and SGST{{/if}} of {{ money(invoice.fields.tax) }}, so {{ money(invoice.fields.total) }} in all.
{{else}}{{ money(invoice.fields.total) }} in all, with no GST added.
{{/if}}{{#if len(counted) > 0}}
The supplier invoices charged for are counted in code from your own registers, in the months whose report we sent you in {{ month(bill.period) }}:

{{#each counted}}- {{ month(item.fields.month) }}: {{ item.fields.invoices_count }} invoices in your register, report of {{ date(item.fields.reported_on) }}
{{/each}}
An invoice with several tax rates counts once. If a count looks wrong to you, say so and we will count again from your register.
{{/if}}
Payment details: {{ params.payment_details }}. Please mention {{ invoice.fields.number }} with the payment.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
