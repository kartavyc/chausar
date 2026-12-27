---
id: our-invoice
title: Our invoice
channel: email
audience: client
purpose: Cover note for an invoice.
subject: "Invoice {{ invoice.number }}"
approval: always
variables: [fields, params, invoice]
---
Hello,

Invoice {{ invoice.number }} is attached.

Regards,
{{ params.business_name }}
