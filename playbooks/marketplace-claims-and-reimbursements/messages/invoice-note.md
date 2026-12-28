---
id: invoice-note
title: Cover note for the issued claims review invoice
channel: letter
audience: client
purpose: Accompany the issued invoice for the review accepted by the seller.
subject: "Review invoice for {{ fields.label }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact }},

The attached issued invoice covers the accepted claim review and settlement handover for {{ fields.label }}. Its number, date, payment deadline, line item and tax treatment are on the invoice.

If the scope or amount looks different from your written acceptance, please send the invoice number and the acceptance reference to {{ params.desk_name }}.
