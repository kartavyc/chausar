---
id: invoice-note
title: Cover note for the issued register invoice
channel: letter
audience: client
purpose: Accompany the issued invoice for the accepted register.
subject: "Invoice for {{ fields.portfolio }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact_name }},

The attached issued invoice covers the accepted register and agreed monitoring term for {{ fields.portfolio }}. The invoice contains its number, issue date, due date, line items and tax treatment. Quote the invoice number and the scope acceptance reference if you have a question.

{{ params.desk_name }}
