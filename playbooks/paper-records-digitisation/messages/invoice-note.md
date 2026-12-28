---
id: invoice-note
title: Owner review before issuing the pilot invoice
channel: in_app
audience: owner
purpose: Review the actual Money draft or existing invoice against the accepted quote and handover evidence.
subject: "Review the invoice for {{ fields.batch_label }}"
approval: always
variables: [fields, invoice]
---
Money shows this invoice as {{ invoice.state }}. Compare the bill-to customer, line description, due date and tax treatment with the accepted quote. Confirm that the named records custodian acknowledged the exact package revision before using Money to issue the draft.
