---
id: our-invoice
title: Our invoice to a client
channel: email
audience: client
purpose: The covering note for the desk's monthly invoice, written from the issued invoice (its number, date and due date), listing each month whose report we sent. It cannot be written before the invoice is issued, it goes with the invoice's PDF attached, and it goes once you have approved it.
subject: "{{ params.business_name }}: invoice {{ invoice.fields.number }} for {{ month(bill.period) }}"
approval: always
variables: [fields, params, bill, invoice, counted]
---
Hello {{ fields.contact_name? }},

Attached as a PDF is our invoice {{ invoice.fields.number }} for {{ month(bill.period) }}, dated {{ date(invoice.fields.issue_date) }}, to be paid by {{ date(invoice.fields.due_date) }}.

What it charges:
{{#each invoice.fields.lines}}- {{ money(item.unit_minor * item.qty / 100) }} for {{ item.description }}
{{/each}}
{{#if invoice.fields.tax > 0}}The amount before tax is {{ money(invoice.fields.taxable) }}; {{#if invoice.fields.tax_treatment == 'igst'}}IGST{{else}}CGST and SGST{{/if}} adds {{ money(invoice.fields.tax) }}, making {{ money(invoice.fields.total) }}.
{{else}}{{ money(invoice.fields.total) }} in all, with no GST added.
{{/if}}{{#if len(counted) > 0}}
The reports we sent you in {{ month(bill.period) }}, counted from our own records:

{{#each counted}}- {{ month(item.fields.month) }}, report of {{ date(item.fields.reported_on) }}
{{/each}}{{/if}}
To pay: {{ params.payment_details }}. Please quote {{ invoice.fields.number }} when you do.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
