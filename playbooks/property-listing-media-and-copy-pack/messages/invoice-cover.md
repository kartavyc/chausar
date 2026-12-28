---
id: invoice-cover
title: Cover note for the issued listing pack invoice
channel: email
audience: client
purpose: Provide a private cover note for the owner's issued invoice.
subject: "Invoice {{ invoice.number }} for {{ fields.listing_key }}"
approval: always
variables: [invoice, fields, broker, params]
---
Hello {{ broker.contact_name }},

The issued invoice {{ invoice.number }}, dated {{ invoice.on }}, is for the listing pack {{ fields.listing_key }}, edition {{ invoice.edition }}. The amount including any applicable tax is {{ money(invoice.total) }}, due {{ invoice.due }}.

Please refer to the PDF from Money for the line items, tax and payment instructions. If the listing reference or edition on your copy differs, reply before paying so we can reconcile it against your written acceptance.

Regards,
{{ params.desk_name }}
