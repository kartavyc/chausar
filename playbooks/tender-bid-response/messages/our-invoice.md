---
id: our-invoice
title: Our invoice to a client
channel: email
audience: client
purpose: The covering note for the desk's invoice for one bid pack, written from the issued invoice (its number, date and due date) and listing every line. It cannot be written before the invoice is issued, it carries the invoice's PDF, and it goes once you have approved it.
subject: "{{ params.business_name }}: invoice {{ invoice.fields.number }} for your bid pack"
approval: always
variables: [fields, params, bill, invoice, client]
---
Hello {{ client.fields.contact_name? }},

The attached PDF is invoice {{ invoice.fields.number }}, for the pack we prepared for {{ fields.label }}. Its date is {{ date(invoice.fields.issue_date) }} and it falls due on {{ date(invoice.fields.due_date) }}.

What the invoice charges:
{{#each invoice.fields.lines}}- {{ item.description }}: {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
{{#if invoice.fields.tax > 0}}The amount before tax is {{ money(invoice.fields.taxable) }}, and the GST on it, charged as {{#if invoice.fields.tax_treatment == 'igst'}}IGST{{else}}CGST and SGST{{/if}}, is {{ money(invoice.fields.tax) }}.
{{else}}This invoice has no GST on it.
{{/if}}Please pay {{ money(invoice.fields.total) }} in all.

It is for the pack only. It does not depend on whether the bid is accepted.

Pay using {{ params.payment_details }}, and write {{ invoice.fields.number }} in the reference so that your payment can be matched.

If a line looks wrong to you, reply and we will go through it together.

Thank you,
{{ params.owner_name }}
{{ params.business_name }}
