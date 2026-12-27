---
id: our-invoice
title: Our invoice to a broker
channel: email
audience: client
purpose: The covering note for the desk's invoice, the build or a month of care, written from the issued invoice (its number, date and due date) and listing every line. It carries the invoice's PDF and goes once you have approved it.
subject: "{{ params.business_name }}: invoice {{ invoice.fields.number }} for {{ fields.firm }}"
approval: always
variables: [fields, params, bill, invoice]
---
Hello {{ fields.contact_name? }},

Here is invoice {{ invoice.fields.number }}, dated {{ date(invoice.fields.issue_date) }}, for your website. It is due on {{ date(invoice.fields.due_date) }}.

The lines on it:
{{#each invoice.fields.lines}}- {{ item.description }}: {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
{{#if invoice.fields.tax > 0}}Before GST: {{ money(invoice.fields.taxable) }}
GST ({{#if invoice.fields.tax_treatment == 'igst'}}IGST{{else}}CGST and SGST{{/if}}): {{ money(invoice.fields.tax) }}
{{else}}This invoice carries no GST.
{{/if}}Total to pay: {{ money(invoice.fields.total) }}

The invoice is attached as a PDF. Please pay to {{ params.payment_details }} and quote {{ invoice.fields.number }}.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
