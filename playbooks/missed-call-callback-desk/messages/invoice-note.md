---
id: invoice-note
title: Cover note for the issued callback pilot invoice
channel: letter
audience: client
purpose: Accompany the actual issued invoice for a client-accepted pilot.
subject: "Invoice for {{ fields.label }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.contact }},

The attached issued invoice covers the accepted handover for {{ fields.label }}. Please refer to the attachment for the invoice number, issue date, due date, agreed fee and tax treatment.

If the charge differs from the accepted scope, please send {{ params.desk_name }} the invoice number and the handover revision so we can compare the records.
