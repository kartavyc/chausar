---
id: invoice-handoff
title: Issued website repair invoice note
channel: document
audience: client
purpose: Identify the issued invoice the owner shares privately with the customer.
subject: "Website repair invoice {{ invoice.fields.number }}"
approval: always
variables: [fields, invoice, params]
---
Hello,

The invoice for {{ fields.label }} is {{ invoice.fields.number }}, issued {{ date(invoice.fields.issue_date) }} and due {{ date(invoice.fields.due_date) }}. The total on the issued document is {{ money(invoice.fields.total) }}.

I will share the issued invoice from Money through the private route we agreed for the handoff. If an item differs from your accepted quote or handoff, please send me the invoice number and the item so I can check it.

{{ params.desk_name }}
