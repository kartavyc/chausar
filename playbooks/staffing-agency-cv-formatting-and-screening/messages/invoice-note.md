---
id: invoice-note
title: Agency billing handover note
channel: document
audience: client
purpose: Explain which accepted batch this fixed fee covers.
subject: "Billing handover for batch {{ fields.batch_code }}"
approval: always
variables: [fields, params]
---
Hello {{ fields.agency }} team,

This note identifies batch {{ fields.batch_code }} for reconciliation with the agency's accepted scope. The signed batch agreement sets the fee and Money holds the issued invoice with its number, total and payment date. Keep candidate information in the separate restricted handover register.

If the accepted scope and invoice differ, please raise the batch code with {{ params.desk_name }} so we can review the difference before collection.
