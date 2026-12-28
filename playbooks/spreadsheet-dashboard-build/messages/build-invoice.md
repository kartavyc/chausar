---
id: build-invoice
title: Workbook build invoice note
channel: email
audience: client
purpose: Accompany the one-time build invoice after the client accepts the handover.
subject: Dashboard build invoice for {{ fields.business_name }}
approval: always
variables: [fields, params]
---
Hello {{ fields.contact }},

The attached invoice covers the agreed spreadsheet dashboard build for {{ fields.business_name }}. Your handover acceptance is recorded as {{ fields.acceptance_ref }}.

Please use the invoice number when paying and refer to the amount and due date on the issued invoice. If any line differs from the scope we agreed, send me the line so I can check it.

{{ params.desk_name }}
