---
id: our-invoice
title: "Our invoice to a business"
channel: email
audience: client
purpose: "The covering note for the desk's monthly invoice, naming the requests sent and the reply drafts prepared in the month it covers. It goes once you have issued the invoice and approved the note."
subject: "Invoice {{ invoice.fields.number }} from {{ params.business_name }} for {{ month(bill.period) }}"
approval: always
variables: [fields, params, bill, invoice, requests, drafts]
---
Hello {{ fields.contact_name? }},

Our invoice {{ invoice.fields.number }} for {{ month(bill.period) }} is below. We dated it {{ date(invoice.fields.issue_date) }} and ask that it be settled by {{ date(invoice.fields.due_date) }}.

{{#each invoice.fields.lines}}- {{ item.description }}, charged {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
Total before GST: {{ money(invoice.fields.taxable) }}
{{#if invoice.fields.tax > 0}}GST on it ({{#if invoice.fields.tax_treatment == 'igst'}}IGST{{else}}CGST and SGST{{/if}}): {{ money(invoice.fields.tax) }}
{{/if}}Total to settle: {{ money(invoice.fields.total) }}

This is what we did for you in {{ month(bill.period) }}:

- Review requests sent to your customers from your own mailbox: {{ requests.total }}
- Draft replies prepared for the reviews you sent us: {{ drafts.total }}

The fee is the same whatever the number of reviews, and nothing in it depends on stars.

The invoice also comes as a PDF, attached.

To settle it, pay to {{ params.payment_details }} and put {{ invoice.fields.number }} in the reference.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
