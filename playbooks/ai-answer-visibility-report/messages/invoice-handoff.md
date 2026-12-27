---
id: invoice-handoff
title: Cover note for the issued invoice
channel: document
audience: client
purpose: Identify the actual issued invoice for the delivered wave.
subject: "Invoice {{ invoice.fields.number }} for {{ fields.label }}"
approval: always
variables: [fields, invoice, params]
---
The issued invoice for {{ fields.label }} is {{ invoice.fields.number }}, dated {{ date(invoice.fields.issue_date) }} and due on {{ date(invoice.fields.due_date) }}. The amount due is {{ money(invoice.fields.total) }}. Please use the payment details you agreed with us and include the invoice number in your payment reference.

If the scope or amount differs from the quote you accepted, please send us the invoice number and the line you would like reviewed.

{{ params.desk_name }}
