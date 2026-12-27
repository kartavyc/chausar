---
id: brand-invoice-note
title: "Our invoice to a brand"
channel: email
audience: client
purpose: "The covering note for the desk's invoice for one campaign. It is written from the issued invoice (its number, date and due date), cannot be written before the invoice is issued, goes with the invoice as a PDF, and goes once you have approved it."
subject: "Invoice {{ invoice.fields.number }} from {{ params.business_name }} for {{ fields.name }}"
approval: always
variables: [fields, params, brand, bill, invoice, metrics]
---
Hello {{ brand.contact_name? }},

Here is invoice {{ invoice.fields.number }}, dated {{ date(invoice.fields.issue_date) }}, for {{ fields.name }}. It is due on {{ date(invoice.fields.due_date) }}.

{{#each invoice.fields.lines}}- {{ item.description }}: {{ item.qty }} at {{ money(item.unit_minor / 100) }} comes to {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
The fee{{#if invoice.fields.tax > 0}}, before GST,{{/if}} comes to {{ money(invoice.fields.taxable) }}.
{{#if invoice.fields.tax > 0}}GST on it is {{ money(invoice.fields.tax) }}.
{{else}}No GST is charged on it.
{{/if}}The total you are asked to pay is {{ money(invoice.fields.total) }}.

{{ coalesce(metrics.creators_completed, 0) }} creators are counted, because every post in their agreement was checked live. The final report lists each post and who completed what, so the count can be checked line by line. Creator fees are not on this invoice. They are agreed with each creator and settled from the advance you paid us.

The invoice itself is attached to this email as a PDF.

Please pay to: {{ params.payment_details }}, quoting {{ invoice.fields.number }}.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
