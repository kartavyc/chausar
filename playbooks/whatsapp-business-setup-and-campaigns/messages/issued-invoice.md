---
id: issued-invoice
title: Verified setup invoice note
channel: document
audience: client
purpose: Accompany the setup invoice after the desk owner issues it.
subject: "Setup invoice {{ invoice.fields.number }} for {{ fields.shop_name }}"
approval: always
variables: [fields, invoice]
---
Hello {{ fields.contact_name }},

Here is invoice {{ invoice.fields.number }} for the verified storefront setup for {{ fields.shop_name }}. The invoice was issued on {{ date(invoice.fields.issue_date) }} and is due on {{ date(invoice.fields.due_date) }}. The total due is {{ money(invoice.fields.total) }}.
{{#if invoice.fields.tax > 0}}The total includes {{ money(invoice.fields.tax) }} in tax.
{{/if}}
Please use the invoice number as the payment reference. If a charge differs from our agreement, send the invoice number and the line you want me to review.
